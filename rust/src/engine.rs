// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The audio thread of SPROCKETS: it reads the inputs, applies GAIN, the EQ trims and SCRATCH, writes the record
//! head flow, runs the FILM from the RECORD head to the PLAY head, and cuts the capture into files.
//!
//! Why a separate file: the audio loop is the largest job of the crate. lib.rs starts `worker`.

use super::bwf::{bwf_header, Cmd};
use super::dsp::{Biquad, Scratch, Shape};
use super::timecode::{date_of, gmtoff, local_off, tc_label, wall, Follow, Pace, RECORD_FPS};
use super::{lock, state, FileInfo, Mode, Sprockets, CHUNK, DAY, FILM_CH, FILM_FLOW, FILM_RING_S, FLOW, GAP_DB, MAX_CATCH, OVERLAP, R, RATE, TRACKS};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};
use wbs_mxl::{engine, MxlFlow};
use wbs_rackio::{Reader, RING_S};

// ── the engine ───────────────────────────────────────────────────────────────────────────────────────────────────────

/// The input of one track: its flow, its reader and the read position.
#[derive(Default)]
struct In {
    src: String,
    r: Option<Reader>,
    cursor: usize,
}

impl In {
    /// Gives `n` samples of channel `ch` (0: the mono sum): as many as the flow has, and silence for the rest.
    /// `peaks` gets the peak of each channel (the meters of the input).
    fn take(&mut self, n: usize, ch: usize, peaks: &mut Vec<f64>) -> Vec<f64> {
        let mut out = vec![0.0; n];
        let Some(r) = &self.r else { peaks.clear(); return out };
        peaks.resize(r.channels().min(wbs_rackio::MAX_CHANNELS), 0.0);
        let Some(head) = r.head() else {
            self.r = None;
            return out;
        };
        let len = r.len().max(1);
        let mut a = (head + len - self.cursor) % len;
        if a > MAX_CATCH {
            self.cursor = (head + len - MAX_CATCH) % len;
            a = MAX_CATCH;
        }
        let a = a.min(n);
        if a == 0 {
            return out;
        }
        let c = r.read(self.cursor, a);
        self.cursor = (self.cursor + a) % len;
        for (p, v) in peaks.iter_mut().zip(&c) {
            *p = v.iter().take(a).fold(0.0f64, |m, x| m.max((*x as f64).abs()));
        }
        // A short read goes at the end: the newest samples are now.
        let off = n - a;
        if ch == 0 {
            let k = 1.0 / c.len().max(1) as f64;
            for v in &c {
                for (i, x) in v.iter().take(a).enumerate() {
                    out[off + i] += *x as f64 * k;
                }
            }
        } else if let Some(v) = c.get(ch - 1) {
            for (i, x) in v.iter().take(a).enumerate() {
                out[off + i] = *x as f64;
            }
        }
        out
    }
}

/// A file that is being written: its id, the tracks it holds (by index), when it ends (the tail of an overlap), and its row in `files`.
struct Rec {
    id: u64,
    tracks: Vec<usize>,
    end: Option<u64>,
    path: String,
    buf: Vec<u8>,
}

/// Opens a file at sample `t` for the `tracks` and adds its row to `files`. Why: a capture starts or a cut occurs.
fn open_file(g: &mut Sprockets, tx: &Sender<Cmd>, id: u64, t: u64, tracks: Vec<usize>) -> Rec {
    let off = gmtoff((t / R) as i64);
    let sod = ((t as i64 + off * R as i64).rem_euclid(DAY as i64)) as u64;
    let tc = tc_label(sod, RECORD_FPS);
    // The name and the day folder use the clock of this machine. The timecode in the file is UTC.
    let loc = local_off((t / R) as i64);
    let date = date_of(t, loc);
    let lsod = ((t as i64 + loc * R as i64).rem_euclid(DAY as i64)) as u64;
    let names: Vec<String> = tracks.iter().map(|&i| {
        let tr = &g.tracks[i];
        let src = if tr.label.is_empty() { tr.flow.clone() } else { tr.label.clone() };
        format!("TRK{} {}{}", i + 1, src, if tr.ch == 0 { String::new() } else { format!(" ch{}", tr.ch) })
    }).collect();
    // The name is the local time of day. The bext and iXML of the file have TC UTC 100.
    let clock = format!("{:02}-{:02}-{:02}", lsod / R / 3600, (lsod / R / 60) % 60, (lsod / R) % 60);
    let mut path = PathBuf::from(&g.folder).join(&date).join(format!("{date} {clock}.wav"));
    let mut k = 2;
    while path.exists() || g.files.iter().any(|f| f.path == path.to_string_lossy()) {
        path = PathBuf::from(&g.folder).join(&date).join(format!("{date} {clock} ({k}).wav"));
        k += 1;
    }
    let (header, size_at) = bwf_header(&names, sod, &date, &tc, RECORD_FPS);
    let _ = tx.send(Cmd::Open { id, path: path.clone(), header, size_at });
    let p = path.to_string_lossy().into_owned();
    g.files.push_front(FileInfo { path: p.clone(), tc, tracks: tracks.len(), samples: 0, open: true });
    g.files.truncate(12);
    Rec { id, tracks, end: None, path: p, buf: Vec::new() }
}

/// Sends the last data of a file, closes it and marks its row closed.
fn close_file(g: &mut Sprockets, tx: &Sender<Cmd>, r: &mut Rec) {
    if !r.buf.is_empty() {
        let _ = tx.send(Cmd::Data { id: r.id, bytes: std::mem::take(&mut r.buf) });
    }
    let _ = tx.send(Cmd::Close { id: r.id });
    if let Some(f) = g.files.iter_mut().find(|f| f.path == r.path) {
        f.open = false;
    }
}

/// The audio loop: each 5 ms it processes the samples that the clock has made.
///
/// Why: one thread keeps the tracks, the film and the cuts in step with the MXL clock.
pub(super) fn worker(tx: Sender<Cmd>) {
    let out = {
        let e = engine();
        let f = Arc::new(MxlFlow::new(&e.shm_base_dir(), &e.domain_id(), FLOW, "SPROCKETS record head (M411 ×8)", RATE, TRACKS, RATE as usize * RING_S, 256, "rack"));
        wbs_mxl::register_flow(f.clone());
        f
    };
    let rec_flow = |n: usize| {
        let e = engine();
        let f = Arc::new(MxlFlow::new(&e.shm_base_dir(), &e.domain_id(), FLOW, &format!("SPROCKETS record head (M411 ×{n})"), RATE, n, RATE as usize * RING_S, 256, "rack"));
        wbs_mxl::register_flow(f.clone());
        f
    };
    let mut out = out;
    wbs_log::info("sprockets", &format!("SPROCKETS: M411 tracks; files cut every {} min, {} s overlap", CHUNK / R / 60, OVERLAP / R));
    let film_flow = |ch: usize| {
        let e = engine();
        let f = Arc::new(MxlFlow::new(&e.shm_base_dir(), &e.domain_id(), FILM_FLOW, &format!("SPROCKETS play head ({ch} tracks)"), RATE, ch, RATE as usize * RING_S, 256, "rack"));
        wbs_mxl::register_flow(f.clone());
        f
    };
    let mut film_ch = FILM_CH;
    let mut film_out = film_flow(film_ch);
    let film_len = FILM_RING_S * RATE as usize;
    let mut film: Vec<Vec<f32>> = vec![vec![0.0; film_len]; film_ch];
    let mut film_w = 0usize;
    let mut ins: Vec<In> = (0..TRACKS).map(|_| In::default()).collect();
    let mut filt: Vec<Scratch> = vec![Scratch::new(); TRACKS];
    let mut eq: Vec<[Biquad; 3]> = vec![[Biquad::default(); 3]; TRACKS];
    let epoch = Instant::now();
    let steady = || (epoch.elapsed().as_nanos() * R as u128 / 1_000_000_000) as u64;
    let mut t = wall();
    let mut pace = Pace::new(steady(), t);
    let mut tries = Instant::now() - Duration::from_secs(10);
    let mut asked = Instant::now() - Duration::from_secs(60);
    let mut off = gmtoff((t / R) as i64);
    let (mut cur, mut tail): (Option<Rec>, Option<Rec>) = (None, None);
    let mut next_id = 1u64;
    loop {
        std::thread::sleep(Duration::from_millis(5));
        // The receivers and the zone offset (each second, or after a change), and the NTP lock (each 10 s).
        {
            let mut g = lock(state());
            if g.dirty || tries.elapsed() >= Duration::from_secs(1) {
                g.dirty = false;
                tries = Instant::now();
                off = gmtoff((t / R) as i64);
                let mut errs = Vec::new();
                // As many amps as tracks.
                let nt = g.tracks.len();
                if ins.len() != nt {
                    ins.resize_with(nt, In::default);
                    filt.resize(nt, Scratch::new());
                    eq.resize(nt, [Biquad::default(); 3]);
                    out = rec_flow(nt);
                    wbs_log::info("sprockets", &format!("SPROCKETS: {nt} tracks, {} film", g.film.format()));
                }
                for (i, inp) in ins.iter_mut().enumerate() {
                    let want = g.tracks[i].flow.clone();
                    if inp.src != want {
                        *inp = In { src: want.clone(), ..In::default() };
                    }
                    if !want.is_empty() && inp.r.is_none() {
                        match Reader::open(&want) {
                            Some(r) => {
                                inp.cursor = r.head().unwrap_or(0);
                                if r.rate() != RATE {
                                    errs.push(format!("TRK {}: {} Hz (SPROCKETS runs at {RATE})", i + 1, r.rate()));
                                }
                                g.tracks[i].label = r.label();
                                inp.r = Some(r);
                            }
                            None => errs.push(format!("TRK {}: {want} not found", i + 1)),
                        }
                    }
                }
                // The input of the machine: its name.
                if !g.film.input.is_empty() && g.film.input_label.is_empty() {
                    if let Some(r) = Reader::open(&g.film.input) { g.film.input_label = r.label(); }
                }
                // Keep the errors of the writer. Replace the errors of the receivers.
                g.errors.retain(|e| !e.starts_with("TRK ") && !e.starts_with("FILM: "));
                g.errors.extend(errs);
            }
        }
        if asked.elapsed() >= Duration::from_secs(10) {
            asked = Instant::now();
            let st = wbs_plugin::services::ntp().status();
            let synced = st.get("synchronized").and_then(Value::as_bool).unwrap_or(false);
            let offset = st.pointer("/status/offset").or_else(|| st.get("offset")).and_then(Value::as_str).unwrap_or_default().to_string();
            let mut g = lock(state());
            g.synced = synced;
            g.ntp_offset = offset;
        }
        // The samples owed (at most one second), and the timecode they start at (#39: a stall is not a clock step).
        let Some((t0, n, follow)) = pace.pass(steady(), wall()) else { continue };
        t = t0;
        let n = n as usize;
        match follow {
            Follow::On => {}
            Follow::Late(s) => wbs_log::info("sprockets", &format!("late by {:.0} ms: timecode follows", s as f64 * 1000.0 / R as f64)),
            Follow::Slewed(s) => wbs_log::info("sprockets", &format!("clock drifted {:+.1} ms: timecode follows", s as f64 * 1000.0 / R as f64)),
            Follow::Stepped(s) => wbs_log::warn("sprockets", &format!("clock stepped {:+.1} ms: timecode follows", s as f64 * 1000.0 / R as f64)),
        }

        let mut g = lock(state());
        // The tracks: GAIN, the EQ trims, SCRATCH, then the output flow.
        let nt = g.tracks.len().min(ins.len());
        let mut tr: Vec<Vec<f64>> = Vec::with_capacity(nt);
        for i in 0..nt {
            let (ch, k, scratch) = (g.tracks[i].ch, 10f64.powf(g.tracks[i].gain_db / 20.0), g.tracks[i].scratch);
            eq[i][0].tune(Shape::Low, 100.0, 0.7, g.tracks[i].lo_db);
            eq[i][1].tune(Shape::High, 5000.0, 0.7, g.tracks[i].hi_db);
            let gap = g.tracks[i].gap_db;
            eq[i][2].tune(Shape::Peak, 20000.0 - 10000.0 * gap / GAP_DB, 2.0, gap);
            let mut peaks = std::mem::take(&mut g.tracks[i].inputs);
            let mut v = ins[i].take(n, ch, &mut peaks);
            g.tracks[i].inputs = peaks;
            let (mut pk, mut sq) = (0.0f64, 0.0f64);
            for x in v.iter_mut() {
                let [lo, hi, gap] = &mut eq[i];
                let e = gap.run(hi.run(lo.run(*x * k)));
                let y = filt[i].run(e);
                *x = if scratch { y } else { e };
                pk = pk.max(x.abs());
                sq += *x * *x;
            }
            g.tracks[i].peak = pk;
            g.tracks[i].rms = (sq / n as f64).sqrt();
            tr.push(v);
        }
        wbs_mxl::write_planar(&out, &tr);
        // The FILM: the RECORD head puts each channel on the film. The PLAY head reads it back after the offset.
        {
            let (spp, off) = (g.film.samples_per_perf(&g.fps), g.film.offset_perfs as f64);
            let delay = ((off * spp).round() as usize).min(film_len - MAX_CATCH.min(film_len / 2));
            // N tracks: the heads are as wide as the amps. A new width makes a new film (and a new PLAY flow).
            let want = nt.max(1);
            if want != film_ch {
                film_ch = want;
                film = vec![vec![0.0; film_len]; film_ch];
                film_out = film_flow(film_ch);
                wbs_log::info("sprockets", &format!("FILM: {film_ch}-track heads"));
            }
            g.film.tracks = film_ch;
            g.film.in_peak = tr.iter().map(|v| v.iter().fold(0.0f64, |m, x| m.max(x.abs()))).collect();
            let chans = &tr;
            let mut play = vec![vec![0.0f64; n]; film_ch];
            let mut opk = vec![0.0f64; film_ch];
            for i in 0..n {
                let w = (film_w + i) % film_len;
                let r = (w + film_len - delay) % film_len;
                for c in 0..film_ch {
                    film[c][w] = chans.get(c).map_or(0.0, |v| v[i]) as f32;
                    let v = film[c][r] as f64;
                    play[c][i] = v;
                    opk[c] = opk[c].max(v.abs());
                }
            }
            film_w = (film_w + n) % film_len;
            g.film.out_peak = opk;
            g.film.perfs_run += n as f64 / spp;
            wbs_mxl::write_planar(&film_out, &play);
        }

        // The capture, sample by sample: IN and OUT, the 10-minute cuts, a change of the armed tracks, the tail of the overlap.
        let armed = g.armed();
        for (i, s) in (t..t + n as u64).enumerate() {
            let sod = ((s as i64 + off * R as i64).rem_euclid(DAY as i64)) as u64;
            if g.mode == Mode::Wait && Some(sod) == g.tc_in {
                g.mode = Mode::Roll;
                wbs_log::info("sprockets", &format!("IN {}", tc_label(sod, &g.fps)));
            }
            if g.mode == Mode::Roll && Some(sod) == g.tc_out {
                g.mode = Mode::Off;
                wbs_log::info("sprockets", &format!("OUT {}", tc_label(sod, &g.fps)));
            }
            let roll = g.mode == Mode::Roll && !armed.is_empty();
            if !roll {
                if let Some(mut r) = cur.take() { close_file(&mut g, &tx, &mut r); }
            } else if cur.as_ref().is_none_or(|r| sod.is_multiple_of(CHUNK) || r.tracks != armed) {
                // Cut: the old file continues for one second. The new file starts here.
                if let Some(mut r) = tail.take() { close_file(&mut g, &tx, &mut r); }
                if let Some(mut r) = cur.take() {
                    r.end = Some(s + OVERLAP);
                    tail = Some(r);
                }
                cur = Some(open_file(&mut g, &tx, next_id, s, armed.clone()));
                next_id += 1;
            }
            if tail.as_ref().is_some_and(|r| r.end.is_some_and(|e| s >= e)) {
                let mut r = tail.take().unwrap();
                close_file(&mut g, &tx, &mut r);
            }
            for r in [cur.as_mut(), tail.as_mut()].into_iter().flatten() {
                for &k in &r.tracks {
                    let v = (tr[k][i].clamp(-1.0, 1.0) * 8_388_607.0).round() as i32;
                    r.buf.extend_from_slice(&v.to_le_bytes()[..3]);
                }
            }
        }
        for r in [cur.as_mut(), tail.as_mut()].into_iter().flatten() {
            let frames = (r.buf.len() / (3 * r.tracks.len().max(1))) as u64;
            if let Some(f) = g.files.iter_mut().find(|f| f.path == r.path) {
                f.samples += frames;
            }
            if !r.buf.is_empty() {
                let _ = tx.send(Cmd::Data { id: r.id, bytes: std::mem::take(&mut r.buf) });
            }
        }
        t += n as u64;
        g.now = t;
        g.sod = ((t as i64 + off * R as i64).rem_euclid(DAY as i64)) as u64;
    }
}

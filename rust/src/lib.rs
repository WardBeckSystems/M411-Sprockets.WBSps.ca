// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! SPROCKETS, the recorder and player of the XTM (crate `wbs-sprockets`, `/api/sprockets`).
//!
//! Why: the user asked for it (user, 2026-12-04: "sprockets … this is the name of the recorder and player"; it was
//! first called the LAYBACK rack; user, 2026-12-04: "a time code locked wave recorder … records 10 minute chunks that
//! are time coded … a multi track that is based on the film layback amplifier … M410 transcription amp … record to a
//! folder in the disk based on the ntp time … an overlap of 1 second exactly in the 10 min … an in and out … take the
//! markings: the ARM, the Enable capture, and the inputs selection, and the time code as displayed"). The transcription
//! amplifier in the archive is the M411 (1969, mono; the M411S has two). Its GAIN is adjustable. Its SCRATCH filter is
//! selectable (−6 dB at 6 kHz, −20 dB at 10 kHz: here a third-order Butterworth low-pass at 5 kHz).
//!
//! - M411 ×8 at the start: a track. Its input (an MXL flow, one channel of it or the mono sum), GAIN, the EQ trims,
//!   SCRATCH and ARM.
//! - TRANSPORT: the time of day as UTC timecode (the clock of this machine, kept by NTP; LOCK is lit while NTP is
//!   synchronized), ENABLE CAPTURE, IN and OUT (a capture starts at IN and stops at OUT; without them, it starts
//!   immediately and continues until it is switched off), and the frame rate.
//! - FILM: the RECORD head and the PLAY head (see [`Film`]).
//!
//! Capture: each armed track goes into one 24-bit 48 kHz Broadcast WAVE. The file always has the stamp TC UTC 100
//! from the MXL clock (bext TimeReference = samples since UTC midnight; iXML track names and timecode rate). The path
//! is `<folder>/YYYY-MM-DD/YYYY-MM-DD HH-MM-SS.wav` (name and day folder from the local clock of the machine). A file
//! is cut on each 10-minute mark of the day (00:00, 00:10 …) and continues one second past it: consecutive files
//! overlap by exactly 48 000 samples. To arm or disarm a track during a capture also cuts a file (same overlap).
//! The tracks after GAIN and SCRATCH are also the output of the rack: the MXL flow `wbs-sprockets` (the record head,
//! one channel for each track).
//!
//! ```text
//! GET  /api/sprockets   all: tracks, transport, timecode, NTP lock, files, meters, free disk
//! POST /api/sprockets   {track: {n: 1…, flow?, ch?: 0 (mono sum) | 1…, gain_db?: -20…20, lo_db?, hi_db?, gap_db?, scratch?, arm?}} ·
//!                       {tracks: 1…64} · {input: flow} · {film: {offset_perfs}} ·
//!                       {capture: bool} · {in: "HH:MM:SS:FF" | ""} · {out: …} · {fps: "24"|"25"|"29.97"|"30"|"100"} ·
//!                       {folder: path} ("" = the default; the last few are kept as `recent`)
//! ```
//!
//! The `folders` of the status: where the bin can go. The folder now, the default, the recent ones, and a WBS
//! Sprockets folder on each mounted drive (/media/<user>/*, /run/media/<user>/*, /mnt/*, /Volumes/*).
//! The settings are kept in sprockets.json beside the log.
//!
//! This file holds the state, the status, the POST changes and the start. The other jobs are in their own files:
//! timecode.rs (timecode and the clock), dsp.rs (SCRATCH and the EQ trims), bwf.rs (the Broadcast WAVE header and the
//! writer thread), engine.rs (the audio thread), folders.rs (where the bin goes), store.rs (sprockets.json) and
//! plugin.rs (the Tap host). The Tap host uses this crate through `plug`.

mod bwf;
mod dsp;
mod engine;
mod folders;
mod plugin;
mod store;
mod timecode;
pub use bwf::bwf_header;
pub use plugin::plug;
pub use timecode::{tc_label, tc_parse, RECORD_FPS};

use bwf::writer;
use engine::worker;
use folders::{default_folder, drive_folders, folder_choices, set_folder};
use serde_json::{json, Map, Value};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::channel;
use std::sync::{Mutex, OnceLock};
use store::{restore, save};
use wbs_rackio::lock;

/// The sample rate of the machine, in Hz.
pub const RATE: u32 = 48000;
/// RATE as u64, for sample counts.
const R: u64 = RATE as u64;
/// The number of tracks at the start. The machine has 1 … MAX_TRACKS, with an M411 for each.
///
/// Why: the user asked for it (user, 2026-12-04: "as the tracks grow the number of amps and tracks grow").
pub const TRACKS: usize = 8;
/// The maximum number of tracks.
pub const MAX_TRACKS: usize = 64;
/// The length of a file: ten minutes of the day …
pub const CHUNK: u64 = 600 * R;
/// … plus exactly one second into the next file. Why: the user asked for an overlap of exactly 1 second.
pub const OVERLAP: u64 = R;
/// One day, in samples.
const DAY: u64 = 86400 * R;
/// The most that a reader catches up in one pass (its ring holds RING_S seconds).
const MAX_CATCH: usize = RATE as usize * 2;
/// The timecode rates. 100 is the default (user, 2026-12-06: "a TC for UTC for the speed this runs at. Default 100").
pub const FPS: [&str; 5] = ["24", "25", "29.97", "30", "100"];
/// The MXL flow of the record head (the tracks after GAIN, the EQ and SCRATCH).
pub const FLOW: &str = "wbs-sprockets";
/// The range of the LO and HI EQ trims, ± dB.
pub const TRIM_DB: f64 = 6.0;
/// The maximum GAP EQ: 0 … +5.5 dB. Its peak goes down from 20 kHz to 10 kHz as the gain goes up.
pub const GAP_DB: f64 = 5.5;

/// One track: the settings and the meters of one M411.
#[derive(Clone)]
struct Track {
    flow: String,
    label: String,
    /// 0: the mono sum of all channels. n: channel n.
    ch: usize,
    gain_db: f64,
    /// The EQ trims, in dB (user, 2026-12-04: "the EQ functions as trim pots": LO EQ / HI EQ / GAP EQ).
    lo_db: f64,
    hi_db: f64,
    gap_db: f64,
    scratch: bool,
    arm: bool,
    peak: f64,
    rms: f64,
    /// The peak of each channel of the input in the last block (linear).
    inputs: Vec<f64>,
}

/// The capture mode.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Off,
    /// Waits for IN.
    Wait,
    Roll,
}

/// One row of the files list in the status (the newest 12 files).
struct FileInfo {
    path: String,
    tc: String,
    tracks: usize,
    samples: u64,
    open: bool,
}

/// The state of the whole machine. Why: one lock keeps the API and the audio thread in step.
struct Sprockets {
    tracks: Vec<Track>,
    mode: Mode,
    tc_in: Option<u64>,
    tc_out: Option<u64>,
    fps: String,
    folder: String,
    /// The folders used before, newest first (RECENT at most).
    recent: Vec<String>,
    /// The clock: samples since the Unix epoch, and samples since midnight.
    now: u64,
    sod: u64,
    synced: bool,
    ntp_offset: String,
    files: VecDeque<FileInfo>,
    errors: Vec<String>,
    dirty: bool,
    film: Film,
}

/// The FILM: magnetic film (full-coat, sepmag) that moves past a RECORD head and a PLAY head. What comes in at the
/// RECORD head goes onto the film. The PLAY head reads it back `offset_perfs` perforations later, out as
/// `wbs-sprockets-play`. The sprockets drive the film, so the offset is exact: a whole number of perforations (35 mm:
/// four to a frame, 18 in/s at 24 fps; 16 mm: one, 7.2 in/s).
///
/// Why: the user asked for it (user, 2026-12-04: "a record head playout that is a single MXL flow in and out for the
/// record buffer and the playback buffer head … so the user can move the sprocket to head offset to make sync").
struct Film {
    /// The one input flow of the machine, sent to the amps (channel n to track n). Empty when each amp picks its own.
    input: String,
    input_label: String,
    offset_perfs: u32,
    in_peak: Vec<f64>,
    out_peak: Vec<f64>,
    /// The perforations run since the start (the footage counter).
    perfs_run: f64,
    /// The tracks on the heads (the channels of the input).
    tracks: usize,
}

/// The MXL flow of the PLAY head.
pub const FILM_FLOW: &str = "wbs-sprockets-play";
/// The number of tracks on the heads with nothing on them. The heads have as many tracks as the flow of the RECORD
/// head has channels, 1 … 64 (user, 2026-12-04: "a N TRACK TAP HEAD").
pub const FILM_CH: usize = 8;
/// The length of the film loop, in seconds. The longest head offset is one second less: four seconds of film.
const FILM_RING_S: usize = 5;

impl Film {
    /// Gives the film frames a second: 24, or 25 when the timecode is 25.
    fn fps(fps: &str) -> f64 { if fps == "25" { 25.0 } else { 24.0 } }
    /// Gives the film stock that the tracks need: 16 mm for one, 35 mm up to six, 70 mm (5-perf) up to 24 on
    /// interleaved odd / even head stacks, WIDE above that.
    ///
    /// Why: the user asked for it (user, 2026-12-04: "WIDE BANDWIDTH SPROCKETS").
    fn format(&self) -> &'static str {
        match self.tracks { 0..=1 => "16", 2..=6 => "35", 7..=24 => "70", _ => "WIDE" }
    }
    /// Gives the perforations in one frame of the stock.
    fn perfs_per_frame(&self) -> f64 { match self.format() { "16" => 1.0, "35" => 4.0, _ => 5.0 } }
    /// Gives the film speed at 24 fps, in in/s.
    fn ips24(&self) -> f64 { match self.format() { "16" => 7.2, "35" => 18.0, _ => 22.5 } }
    /// Gives the frames in one foot of the stock. Why: the footage counter.
    fn frames_per_foot(&self) -> f64 { match self.format() { "16" => 40.0, "35" => 16.0, _ => 12.8 } }
    /// Gives the samples in one perforation at the timecode rate `fps`.
    fn samples_per_perf(&self, fps: &str) -> f64 { RATE as f64 / (Self::fps(fps) * self.perfs_per_frame()) }
    /// Gives the longest head offset, in perforations.
    fn max_perfs(&self, fps: &str) -> u32 { (((FILM_RING_S - 1) * RATE as usize) as f64 / self.samples_per_perf(fps)) as u32 }
    /// Gives the `film` part of the status.
    fn json(&self, fps: &str) -> Value {
        let ppf = self.perfs_per_frame() as u32;
        let fpf = self.frames_per_foot();
        let frames = self.perfs_run / self.perfs_per_frame();
        json!({
            "input": self.input, "input_label": self.input_label, "format": self.format(), "stacks": if self.tracks > 6 { 2 } else { 1 },
            "offset_perfs": self.offset_perfs, "max_perfs": self.max_perfs(fps),
            "offset_frames": format!("{}+{}", self.offset_perfs / ppf, self.offset_perfs % ppf),
            "offset_ms": (self.offset_perfs as f64 * self.samples_per_perf(fps) / RATE as f64 * 10000.0).round() / 10.0,
            "perfs_per_frame": ppf, "film_fps": Self::fps(fps),
            "ips": self.ips24() * Self::fps(fps) / 24.0,
            "feet": format!("{}+{:02}", (frames / fpf) as u64, (frames % fpf) as u64),
            "perfs_run": self.perfs_run,
            "in": self.in_peak.iter().map(|v| dbfs(*v)).collect::<Vec<_>>(),
            "out": self.out_peak.iter().map(|v| dbfs(*v)).collect::<Vec<_>>(),
            "out_flow": FILM_FLOW, "tracks": self.tracks,
        })
    }
}

/// Gives the one state of the machine.
fn state() -> &'static Mutex<Sprockets> {
    static S: OnceLock<Mutex<Sprockets>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(Sprockets::fresh()))
}

impl Sprockets {
    /// Gives the state at the start: TRACKS blank tracks, no capture, the default folder.
    fn fresh() -> Sprockets {
        let t = Track { flow: String::new(), label: String::new(), ch: 0, gain_db: 0.0, lo_db: 0.0, hi_db: 0.0, gap_db: 0.0, scratch: false, arm: false, peak: 0.0, rms: 0.0, inputs: Vec::new() };
        Sprockets {
            tracks: vec![t; TRACKS],
            mode: Mode::Off,
            tc_in: None,
            tc_out: None,
            fps: "100".into(),
            folder: default_folder(),
            recent: Vec::new(),
            now: 0,
            sod: 0,
            synced: false,
            ntp_offset: String::new(),
            files: VecDeque::new(),
            errors: Vec::new(),
            dirty: true,
            film: Film { input: String::new(), input_label: String::new(), offset_perfs: 24, in_peak: Vec::new(), out_peak: Vec::new(), perfs_run: 0.0, tracks: FILM_CH },
        }
    }
}

// ── status and changes ───────────────────────────────────────────────────────────────────────────────────────────────

/// Gives a linear peak in dBFS, to 0.1 dB (−120 for silence).
fn dbfs(v: f64) -> f64 {
    if v > 1e-6 { (20.0 * v.log10() * 10.0).round() / 10.0 } else { -120.0 }
}

/// Gives the free space where the files go, in bytes (None when it is not known).
fn free_bytes(folder: &str) -> Option<u64> {
    #[cfg(unix)]
    {
        let mut p = PathBuf::from(folder);
        while !p.exists() {
            p = p.parent()?.to_path_buf();
        }
        let c = std::ffi::CString::new(p.to_string_lossy().as_bytes()).ok()?;
        unsafe {
            let mut s: libc::statvfs = std::mem::zeroed();
            if libc::statvfs(c.as_ptr(), &mut s) == 0 {
                #[allow(clippy::unnecessary_cast)] // The widths of the statvfs fields are different on different targets.
                return Some(s.f_bavail as u64 * s.f_frsize as u64);
            }
        }
    }
    let _ = folder;
    None
}

impl Sprockets {
    /// Gives the indexes of the armed tracks.
    fn armed(&self) -> Vec<usize> {
        (0..self.tracks.len()).filter(|&i| self.tracks[i].arm).collect()
    }
    /// Gives the status of the machine (GET /api/sprockets).
    fn json(&self) -> Value {
        let armed = self.armed().len();
        let free = free_bytes(&self.folder);
        let per_s = (armed.max(1) * 3) as u64 * R;
        json!({
            "tracks": self.tracks.iter().enumerate().map(|(i, t)| json!({
                "n": i + 1, "flow": t.flow, "label": t.label, "ch": t.ch, "gain_db": t.gain_db, "lo_db": t.lo_db, "hi_db": t.hi_db, "gap_db": t.gap_db,
                "scratch": t.scratch, "arm": t.arm, "dbfs": dbfs(t.peak), "rms": dbfs(t.rms), "inputs": t.inputs.iter().map(|v| dbfs(*v)).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "capture": self.mode != Mode::Off,
            "state": match self.mode { Mode::Off => "off", Mode::Wait => "wait", Mode::Roll => "roll" },
            "in": self.tc_in.map(|s| tc_label(s, &self.fps)).unwrap_or_default(),
            "out": self.tc_out.map(|s| tc_label(s, &self.fps)).unwrap_or_default(),
            "fps": self.fps, "fps_choices": FPS,
            "tc": tc_label(self.sod, &self.fps),
            "sod": self.sod,
            "next_cut_s": ((CHUNK - self.sod % CHUNK) as f64 / R as f64 * 10.0).round() / 10.0,
            "chunk_s": CHUNK / R, "overlap_s": OVERLAP / R,
            "lock": self.synced, "ntp_offset": self.ntp_offset,
            "folder": self.folder,
            "folders": folder_choices(&self.folder, &self.recent, &drive_folders()),
            "free_bytes": free,
            "free_hours": free.map(|f| ((f / per_s) as f64 / 3600.0 * 10.0).round() / 10.0),
            "files": self.files.iter().map(|f| json!({"path": f.path, "tc": f.tc, "tracks": f.tracks, "seconds": (f.samples as f64 / R as f64).round(), "open": f.open})).collect::<Vec<_>>(),
            "flow": FLOW,
            "film": self.film.json(&self.fps),
            "error": self.errors.join("; "),
        })
    }
}

/// Gives the status of the machine (GET /api/sprockets). Why: the face polls it, and the plugin replies with it.
pub fn status() -> Value {
    lock(state()).json()
}

/// Gives the devices of SPROCKETS (GET /api/plugins): one M411 for each track, the recorder (the transport and the flow
/// of the record head) and the film (the flow of the play head).
///
/// Why: the Tap host lists the devices of each plugin. It is fast: it reads the state under its lock (no disk or drive scan).
pub fn devices() -> Vec<wbs_plugin::Device> {
    devices_of(&lock(state()))
}

/// Gives the devices of the state `g`. Why: the test uses it without the lock.
fn devices_of(g: &Sprockets) -> Vec<wbs_plugin::Device> {
    use wbs_plugin::Device;
    let mut v: Vec<Device> = g
        .tracks
        .iter()
        .enumerate()
        .map(|(i, t)| Device {
            id: format!("m411-{}", i + 1),
            label: format!("M411 TRACK {}", i + 1),
            kind: "track".into(),
            on: t.arm,
            reads: (!t.flow.is_empty()).then(|| t.flow.clone()).into_iter().collect(),
            endpoints: vec![format!("/api/sprockets#track{}", i + 1)],
            extra: json!({"ch": t.ch, "gain_db": t.gain_db, "scratch": t.scratch}),
            ..Default::default()
        })
        .collect();
    v.push(Device {
        id: "recorder".into(),
        label: "SPROCKETS".into(),
        kind: "recorder".into(),
        on: g.mode != Mode::Off,
        writes: vec![FLOW.into()],
        endpoints: vec!["/api/sprockets".into()],
        extra: json!({"state": match g.mode { Mode::Off => "off", Mode::Wait => "wait", Mode::Roll => "roll" }, "armed": g.armed().len(),
            "fps": g.fps, "folder": g.folder, "lock": g.synced}),
        ..Default::default()
    });
    v.push(Device {
        id: "film".into(),
        label: "SPROCKETS FILM".into(),
        kind: "film".into(),
        on: !g.film.input.is_empty(),
        writes: vec![FILM_FLOW.into()],
        reads: (!g.film.input.is_empty()).then(|| g.film.input.clone()).into_iter().collect(),
        endpoints: vec!["/api/sprockets#film".into()],
        extra: json!({"format": g.film.format(), "tracks": g.film.tracks, "offset_perfs": g.film.offset_perfs}),
    });
    v
}

/// Reads a number (or a numeric text) and clamps it to `lo` … `hi`.
fn num(v: &Value, lo: f64, hi: f64, what: &str) -> Result<f64, String> {
    let x = v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())).ok_or(format!("{what} is not a number"))?;
    Ok(x.clamp(lo, hi))
}

/// Applies one POST /api/sprockets. The reply is the whole status. Why: the face and the parameters change the machine here.
pub fn post(d: &Map<String, Value>) -> Result<Value, String> {
    let mut g = lock(state());
    if let Some(Value::Object(t)) = d.get("track") {
        let n = t.get("n").and_then(Value::as_u64).filter(|n| (1..=g.tracks.len() as u64).contains(n)).ok_or(format!("track n is 1 … {}", g.tracks.len()))? as usize;
        let tr = &mut g.tracks[n - 1];
        if let Some(v) = t.get("flow") {
            let v = v.as_str().unwrap_or_default().trim().to_string();
            if v == FLOW {
                return Err("a track cannot take the SPROCKETS' own output".into());
            }
            tr.flow = v;
            tr.label.clear();
        }
        if let Some(v) = t.get("ch") { tr.ch = num(v, 0.0, wbs_rackio::MAX_CHANNELS as f64, "ch")? as usize; }
        if let Some(v) = t.get("gain_db") { tr.gain_db = (num(v, -20.0, 20.0, "gain_db")? * 2.0).round() / 2.0; }
        for (k, slot) in [("lo_db", 0), ("hi_db", 1), ("gap_db", 2)] {
            if let Some(v) = t.get(k) {
                let lo = if slot == 2 { 0.0 } else { -TRIM_DB };
                let x = (num(v, lo, if slot == 2 { GAP_DB } else { TRIM_DB }, k)? * 2.0).round() / 2.0;
                match slot { 0 => tr.lo_db = x, 1 => tr.hi_db = x, _ => tr.gap_db = x }
            }
        }
        if let Some(v) = t.get("scratch") { tr.scratch = wbs_pyshim::truthy(v); }
        if let Some(v) = t.get("arm") { tr.arm = wbs_pyshim::truthy(v); }
        g.dirty = true;
    }
    // The number of tracks: one M411 for each, and the film as wide as they need.
    if let Some(v) = d.get("tracks") {
        let n = num(v, 1.0, MAX_TRACKS as f64, "tracks")? as usize;
        let blank = Track { flow: g.film.input.clone(), label: String::new(), ch: 0, gain_db: 0.0, lo_db: 0.0, hi_db: 0.0, gap_db: 0.0, scratch: false, arm: false, peak: 0.0, rms: 0.0, inputs: Vec::new() };
        let len = g.tracks.len();
        g.tracks.resize(n, blank);
        if !g.film.input.is_empty() { for i in len..n { g.tracks[i].ch = i + 1; } }
        g.film.tracks = n;
        g.dirty = true;
    }
    // The input of the machine: one flow, channel n to track n.
    if let Some(v) = d.get("input") {
        let v = v.as_str().unwrap_or_default().trim().to_string();
        if v == FLOW || v == FILM_FLOW {
            return Err("the SPROCKETS cannot record its own heads".into());
        }
        for (i, t) in g.tracks.iter_mut().enumerate() {
            t.flow = v.clone();
            t.ch = if v.is_empty() { 0 } else { i + 1 };
            t.label.clear();
        }
        g.film.input = v;
        g.film.input_label.clear();
        g.dirty = true;
    }
    if let Some(Value::Object(f)) = d.get("film") {
        if let Some(v) = f.get("offset_perfs") {
            let max = g.film.max_perfs(&g.fps) as f64;
            g.film.offset_perfs = num(v, 0.0, max, "offset_perfs")?.round() as u32;
        }
        g.dirty = true;
    }
    if let Some(v) = d.get("fps") {
        let v = v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string());
        if !FPS.contains(&v.as_str()) {
            return Err(format!("fps is one of {}", FPS.join(", ")));
        }
        g.fps = v;
    }
    for (k, which) in [("in", 0), ("out", 1)] {
        if let Some(v) = d.get(k) {
            let s = v.as_str().unwrap_or_default().trim();
            let t = if s.is_empty() { None } else { Some(tc_parse(s, &g.fps)?) };
            if which == 0 { g.tc_in = t } else { g.tc_out = t }
        }
    }
    if let Some(v) = d.get("folder") {
        let s = v.as_str().unwrap_or_default().trim().to_string();
        set_folder(&mut g, &s);
    }
    if let Some(v) = d.get("capture") {
        let on = wbs_pyshim::truthy(v);
        g.mode = match (on, g.tc_in) { (false, _) => Mode::Off, (true, Some(_)) => Mode::Wait, (true, None) => Mode::Roll };
        g.errors.clear();
        wbs_log::info("sprockets", if on { "ENABLE CAPTURE" } else { "capture off" });
    }
    drop(g);
    save();
    Ok(status())
}

/// Starts the machine: it restores the settings, then starts the writer thread and the audio thread.
///
/// Why: plugin.rs calls it 3 s after the plug, when the MXL engine is up.
pub fn start() {
    restore();
    let (tx, rx) = channel();
    std::thread::Builder::new().name("sprockets-writer".into()).spawn(move || writer(rx)).ok();
    std::thread::Builder::new().name("sprockets".into()).spawn(move || worker(tx)).ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_eight_m411s_the_recorder_and_the_film() {
        let d = devices_of(&Sprockets::fresh());
        let ids: Vec<String> = d.iter().map(|x| x.id.clone()).collect();
        let mut want: Vec<String> = (1..=TRACKS).map(|n| format!("m411-{n}")).collect();
        want.extend(["recorder".to_string(), "film".into()]);
        assert_eq!(ids, want);
        assert_eq!(d[TRACKS].writes, [FLOW]);
        assert_eq!(d[TRACKS + 1].writes, [FILM_FLOW]);
    }

    #[test]
    fn folder_choices_keep_now_default_recent_drives_once() {
        let d = default_folder();
        let c = folder_choices("/a", &["/b".into(), d.clone(), "/a".into()], &["/media/x/WBS Sprockets".into(), "/b".into()]);
        assert_eq!(c, vec!["/a".to_string(), d, "/b".into(), "/media/x/WBS Sprockets".into()]);
    }

    #[test]
    fn a_new_folder_puts_the_old_one_first_in_recent() {
        let mut g = Sprockets { folder: "/one".into(), recent: vec!["/two".into()], ..base() };
        set_folder(&mut g, "/two");
        assert_eq!(g.folder, "/two");
        assert_eq!(g.recent, vec!["/one".to_string()]);
        set_folder(&mut g, "");
        assert_eq!(g.folder, default_folder());
        assert_eq!(g.recent, vec!["/two".to_string(), "/one".into()]);
        assert!(g.dirty);
    }

    /// Gives an empty state with the rate of the real state.
    fn base() -> Sprockets {
        let s = state().lock().unwrap();
        Sprockets {
            tracks: Vec::new(), mode: Mode::Off, tc_in: None, tc_out: None, fps: s.fps.clone(), folder: String::new(), recent: Vec::new(),
            now: 0, sod: 0, synced: false, ntp_offset: String::new(), files: VecDeque::new(), errors: Vec::new(), dirty: false,
            film: Film { input: String::new(), input_label: String::new(), offset_perfs: 0, in_peak: Vec::new(), out_peak: Vec::new(), perfs_run: 0.0, tracks: 1 },
        }
    }

    #[test]
    fn posts() {
        let mut d = Map::new();
        d.insert("track".into(), json!({"n": 3, "arm": true, "gain_db": 6, "ch": 2}));
        let v = post(&d).unwrap();
        assert_eq!(v["tracks"][2]["arm"], json!(true));
        assert_eq!(v["tracks"][2]["gain_db"], json!(6.0));
        let mut d = Map::new();
        d.insert("in".into(), json!("10:00:00:00"));
        d.insert("fps".into(), json!("25"));
        assert_eq!(post(&d).unwrap()["in"], json!("10:00:00:00"));
        let mut d = Map::new();
        d.insert("film".into(), json!({"offset_perfs": 6}));
        d.insert("tracks".into(), json!(4));
        d.insert("fps".into(), json!("24"));
        let v = post(&d).unwrap();
        assert_eq!(v["film"]["offset_frames"], json!("1+2"), "six perfs: a frame and two");
        assert_eq!(v["film"]["offset_ms"], json!(62.5), "500 samples a perf at 24 fps");
        assert_eq!(v["film"]["format"], json!("35"), "four tracks: 35 mm");
        assert_eq!(v["tracks"].as_array().unwrap().len(), 4, "an M411 a track");
        let mut d = Map::new();
        d.insert("tracks".into(), json!(24));
        let v = post(&d).unwrap();
        assert_eq!((v["film"]["format"].clone(), v["film"]["stacks"].clone()), (json!("70"), json!(2)), "24 tracks: 70 mm, odd / even stacks");
        let mut d = Map::new();
        d.insert("track".into(), json!({"n": 1, "flow": FLOW}));
        assert!(post(&d).is_err(), "no feedback through the SPROCKETS output");
    }
}

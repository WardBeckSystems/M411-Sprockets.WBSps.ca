// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The Broadcast WAVE files of SPROCKETS: the file header and the writer thread.
//!
//! Why a separate file: the file format and the disk work are one job, away from the audio thread. engine.rs sends
//! the `Cmd`s, and lib.rs starts the writer. lib.rs re-exports `bwf_header`.

use super::{lock, state, RATE};
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

// ── Broadcast WAVE ───────────────────────────────────────────────────────────────────────────────────────────────────

/// Gives the header of a file: RIFF/WAVE, bext (602 bytes + coding history), fmt (PCM, or EXTENSIBLE above two
/// channels), iXML, then the header of the data chunk. It also gives the offset of the size field of the data chunk.
///
/// Why: the bext TimeReference and the iXML put the timecode and the track names in the file.
pub fn bwf_header(tracks: &[String], sod: u64, date: &str, tc: &str, fps: &str) -> (Vec<u8>, u64) {
    let ch = tracks.len().max(1) as u16;
    let mut h = Vec::new();
    h.extend_from_slice(b"RIFF\0\0\0\0WAVE");
    // bext.
    let history = format!("A=PCM,F={RATE},W=24,M=multitrack,T=Ward-Beck SPROCKETS M411\r\n");
    let mut bext = vec![0u8; 602];
    let put = |b: &mut Vec<u8>, at: usize, len: usize, s: &str| { let s = s.as_bytes(); b[at..at + s.len().min(len)].copy_from_slice(&s[..s.len().min(len)]); };
    put(&mut bext, 0, 256, &format!("SPROCKETS {tc} {fps} fps: {}", tracks.join(", ")));
    put(&mut bext, 256, 32, "Ward-Beck Systems SPROCKETS");
    put(&mut bext, 288, 32, &format!("WBS{}", tc.replace([':', ';'], "")));
    put(&mut bext, 320, 10, date);
    let hms: String = tc.chars().take(8).collect();
    put(&mut bext, 330, 8, &hms);
    bext[338..346].copy_from_slice(&sod.to_le_bytes());
    bext[346..348].copy_from_slice(&1u16.to_le_bytes());
    bext.extend_from_slice(history.as_bytes());
    if bext.len() % 2 == 1 { bext.push(0); }
    h.extend_from_slice(b"bext");
    h.extend_from_slice(&(bext.len() as u32).to_le_bytes());
    h.extend_from_slice(&bext);
    // fmt.
    let (bits, align) = (24u16, ch * 3);
    let ext = ch > 2;
    h.extend_from_slice(b"fmt ");
    h.extend_from_slice(&(if ext { 40u32 } else { 16 }).to_le_bytes());
    h.extend_from_slice(&(if ext { 0xFFFEu16 } else { 1 }).to_le_bytes());
    h.extend_from_slice(&ch.to_le_bytes());
    h.extend_from_slice(&RATE.to_le_bytes());
    h.extend_from_slice(&(RATE * align as u32).to_le_bytes());
    h.extend_from_slice(&align.to_le_bytes());
    h.extend_from_slice(&bits.to_le_bytes());
    if ext {
        h.extend_from_slice(&22u16.to_le_bytes());
        h.extend_from_slice(&bits.to_le_bytes());
        h.extend_from_slice(&0u32.to_le_bytes()); // No speaker positions: these are tracks.
        // KSDATAFORMAT_SUBTYPE_PCM.
        h.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71]);
    }
    // iXML: the names of the tracks and the timecode.
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let (rate, flag) = match fps { "24" => ("24/1", "NDF"), "25" => ("25/1", "NDF"), "29.97" => ("30000/1001", "DF"), "100" => ("100/1", "NDF"), _ => ("30/1", "NDF") };
    let list: String = tracks.iter().enumerate().map(|(i, t)| format!("<TRACK><CHANNEL_INDEX>{0}</CHANNEL_INDEX><INTERLEAVE_INDEX>{0}</INTERLEAVE_INDEX><NAME>{1}</NAME></TRACK>", i + 1, esc(t))).collect();
    let mut x = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><BWFXML><IXML_VERSION>1.61</IXML_VERSION><PROJECT>WBS SPROCKETS</PROJECT><TAPE>{date}</TAPE><SPEED><MASTER_SPEED>{rate}</MASTER_SPEED><CURRENT_SPEED>{rate}</CURRENT_SPEED><TIMECODE_RATE>{rate}</TIMECODE_RATE><TIMECODE_FLAG>{flag}</TIMECODE_FLAG><FILE_SAMPLE_RATE>{RATE}</FILE_SAMPLE_RATE><AUDIO_BIT_DEPTH>24</AUDIO_BIT_DEPTH><TIMESTAMP_SAMPLES_SINCE_MIDNIGHT_HI>{}</TIMESTAMP_SAMPLES_SINCE_MIDNIGHT_HI><TIMESTAMP_SAMPLES_SINCE_MIDNIGHT_LO>{}</TIMESTAMP_SAMPLES_SINCE_MIDNIGHT_LO><TIMESTAMP_SAMPLE_RATE>{RATE}</TIMESTAMP_SAMPLE_RATE></SPEED><TRACK_LIST><TRACK_COUNT>{}</TRACK_COUNT>{list}</TRACK_LIST></BWFXML>", sod >> 32, sod & 0xFFFF_FFFF, tracks.len()).into_bytes();
    if x.len() % 2 == 1 { x.push(b' '); }
    h.extend_from_slice(b"iXML");
    h.extend_from_slice(&(x.len() as u32).to_le_bytes());
    h.extend_from_slice(&x);
    h.extend_from_slice(b"data\0\0\0\0");
    let at = h.len() as u64 - 4;
    (h, at)
}

/// A command from the audio thread to the writer thread.
pub(super) enum Cmd {
    Open { id: u64, path: PathBuf, header: Vec<u8>, size_at: u64 },
    Data { id: u64, bytes: Vec<u8> },
    Close { id: u64 },
}

/// The writer thread: it opens, writes and closes the files away from the audio. It corrects the sizes each second.
///
/// Why: a file that a crash cuts short still opens. Errors go to the log and to the `error` of the status.
pub(super) fn writer(rx: Receiver<Cmd>) {
    struct Open { f: BufWriter<File>, size_at: u64, data: u64, synced: Instant, path: PathBuf }
    let mut open: Vec<(u64, Open)> = Vec::new();
    let fix = |o: &mut Open| -> std::io::Result<()> {
        o.f.flush()?;
        let f = o.f.get_mut();
        let end = f.stream_position()?;
        f.seek(SeekFrom::Start(4))?;
        f.write_all(&((end - 8).min(u32::MAX as u64) as u32).to_le_bytes())?;
        f.seek(SeekFrom::Start(o.size_at))?;
        f.write_all(&(o.data.min(u32::MAX as u64) as u32).to_le_bytes())?;
        f.seek(SeekFrom::Start(end))?;
        Ok(())
    };
    let fail = |what: &str, p: &PathBuf, e: std::io::Error| {
        let m = format!("{what} {}: {e}", p.display());
        wbs_log::warn("sprockets", &m);
        lock(state()).errors.push(m);
    };
    while let Ok(c) = rx.recv() {
        match c {
            Cmd::Open { id, path, header, size_at } => {
                let r = path.parent().map(std::fs::create_dir_all).unwrap_or(Ok(())).and_then(|_| File::create(&path)).and_then(|f| {
                    let mut f = BufWriter::with_capacity(1 << 20, f);
                    f.write_all(&header)?;
                    Ok(f)
                });
                match r {
                    Ok(f) => {
                        wbs_log::info("sprockets", &format!("capturing {}", path.display()));
                        open.push((id, Open { f, size_at, data: 0, synced: Instant::now(), path }));
                    }
                    Err(e) => fail("could not open", &path, e),
                }
            }
            Cmd::Data { id, bytes } => {
                if let Some((_, o)) = open.iter_mut().find(|(i, _)| *i == id) {
                    let r = o.f.write_all(&bytes).and_then(|_| {
                        o.data += bytes.len() as u64;
                        if o.synced.elapsed() >= Duration::from_secs(1) { o.synced = Instant::now(); fix(o) } else { Ok(()) }
                    });
                    if let Err(e) = r {
                        let p = o.path.clone();
                        open.retain(|(i, _)| *i != id);
                        fail("could not write", &p, e);
                    }
                }
            }
            Cmd::Close { id } => {
                if let Some(k) = open.iter().position(|(i, _)| *i == id) {
                    let (_, mut o) = open.remove(k);
                    if o.data % 2 == 1 { let _ = o.f.write_all(&[0]); }
                    match fix(&mut o) {
                        Ok(()) => wbs_log::info("sprockets", &format!("closed {} ({} MB)", o.path.display(), o.data / 1_000_000)),
                        Err(e) => fail("could not close", &o.path, e),
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{timecode::date_of, R};

    #[test]
    fn date_and_header() {
        assert_eq!(date_of(0, 0), "1970-01-01");
        assert_eq!(date_of(1_796_342_400 * R, 0), "2026-12-04");
        let (h, at) = bwf_header(&["TRK1 a".into(), "TRK2 b".into(), "TRK3 c".into()], 12345, "2026-12-04", "00:00:00;00", "29.97");
        assert_eq!(&h[..4], b"RIFF");
        assert_eq!(&h[at as usize - 4..at as usize], b"data");
        assert_eq!(h.len() as u64, at + 4);
        let b = h.windows(4).position(|w| w == b"bext").unwrap() + 8;
        assert_eq!(u64::from_le_bytes(h[b + 338..b + 346].try_into().unwrap()), 12345, "bext TimeReference");
    }
}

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

/// Gives the header of a file: RIFF/WAVE, bext (602 bytes + coding history), the format chunk (PCM (Pulse-Code
/// Modulation), or EXTENSIBLE above two
/// channels), iXML, then the header of the data chunk. It also gives the offset of the size field of the data chunk.
///
/// Why: the bext TimeReference and the iXML put the timecode and the track names in the file.
pub fn broadcast_wave_header(tracks: &[String], samples_of_day: u64, date: &str, timecode: &str, frame_rate: &str) -> (Vec<u8>, u64) {
    let channel_count = tracks.len().max(1) as u16;
    let mut header = Vec::new();
    header.extend_from_slice(b"RIFF\0\0\0\0WAVE");
    // bext.
    let history = format!("A=PCM,F={RATE},W=24,M=multitrack,T=Ward-Beck SPROCKETS M411\r\n");
    let mut bext = vec![0u8; 602];
    let put = |buffer: &mut Vec<u8>, at: usize, length: usize, text: &str| { let text = text.as_bytes(); buffer[at..at + text.len().min(length)].copy_from_slice(&text[..text.len().min(length)]); };
    put(&mut bext, 0, 256, &format!("SPROCKETS {timecode} {frame_rate} fps: {}", tracks.join(", ")));
    put(&mut bext, 256, 32, "Ward-Beck Systems SPROCKETS");
    put(&mut bext, 288, 32, &format!("WBS{}", timecode.replace([':', ';'], "")));
    put(&mut bext, 320, 10, date);
    let hms: String = timecode.chars().take(8).collect();
    put(&mut bext, 330, 8, &hms);
    bext[338..346].copy_from_slice(&samples_of_day.to_le_bytes());
    bext[346..348].copy_from_slice(&1u16.to_le_bytes());
    bext.extend_from_slice(history.as_bytes());
    if bext.len() % 2 == 1 { bext.push(0); }
    header.extend_from_slice(b"bext");
    header.extend_from_slice(&(bext.len() as u32).to_le_bytes());
    header.extend_from_slice(&bext);
    // The format chunk.
    let (bits, align) = (24u16, channel_count * 3);
    let extensible = channel_count > 2;
    header.extend_from_slice(b"fmt ");
    header.extend_from_slice(&(if extensible { 40u32 } else { 16 }).to_le_bytes());
    header.extend_from_slice(&(if extensible { 0xFFFEu16 } else { 1 }).to_le_bytes());
    header.extend_from_slice(&channel_count.to_le_bytes());
    header.extend_from_slice(&RATE.to_le_bytes());
    header.extend_from_slice(&(RATE * align as u32).to_le_bytes());
    header.extend_from_slice(&align.to_le_bytes());
    header.extend_from_slice(&bits.to_le_bytes());
    if extensible {
        header.extend_from_slice(&22u16.to_le_bytes());
        header.extend_from_slice(&bits.to_le_bytes());
        header.extend_from_slice(&0u32.to_le_bytes()); // No speaker positions: these are tracks.
        // KSDATAFORMAT_SUBTYPE_PCM.
        header.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71]);
    }
    // iXML: the names of the tracks and the timecode.
    let escape_xml = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let (rate, flag) = match frame_rate { "24" => ("24/1", "NDF"), "25" => ("25/1", "NDF"), "29.97" => ("30000/1001", "DF"), "100" => ("100/1", "NDF"), _ => ("30/1", "NDF") };
    let track_list: String = tracks.iter().enumerate().map(|(track_index, track)| format!("<TRACK><CHANNEL_INDEX>{0}</CHANNEL_INDEX><INTERLEAVE_INDEX>{0}</INTERLEAVE_INDEX><NAME>{1}</NAME></TRACK>", track_index + 1, escape_xml(track))).collect();
    let mut xml = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><BWFXML><IXML_VERSION>1.61</IXML_VERSION><PROJECT>WBS SPROCKETS</PROJECT><TAPE>{date}</TAPE><SPEED><MASTER_SPEED>{rate}</MASTER_SPEED><CURRENT_SPEED>{rate}</CURRENT_SPEED><TIMECODE_RATE>{rate}</TIMECODE_RATE><TIMECODE_FLAG>{flag}</TIMECODE_FLAG><FILE_SAMPLE_RATE>{RATE}</FILE_SAMPLE_RATE><AUDIO_BIT_DEPTH>24</AUDIO_BIT_DEPTH><TIMESTAMP_SAMPLES_SINCE_MIDNIGHT_HI>{}</TIMESTAMP_SAMPLES_SINCE_MIDNIGHT_HI><TIMESTAMP_SAMPLES_SINCE_MIDNIGHT_LO>{}</TIMESTAMP_SAMPLES_SINCE_MIDNIGHT_LO><TIMESTAMP_SAMPLE_RATE>{RATE}</TIMESTAMP_SAMPLE_RATE></SPEED><TRACK_LIST><TRACK_COUNT>{}</TRACK_COUNT>{track_list}</TRACK_LIST></BWFXML>", samples_of_day >> 32, samples_of_day & 0xFFFF_FFFF, tracks.len()).into_bytes();
    if xml.len() % 2 == 1 { xml.push(b' '); }
    header.extend_from_slice(b"iXML");
    header.extend_from_slice(&(xml.len() as u32).to_le_bytes());
    header.extend_from_slice(&xml);
    header.extend_from_slice(b"data\0\0\0\0");
    let at = header.len() as u64 - 4;
    (header, at)
}

/// A command from the audio thread to the writer thread.
pub(super) enum Command {
    Open { id: u64, path: PathBuf, header: Vec<u8>, size_at: u64 },
    Data { id: u64, bytes: Vec<u8> },
    Close { id: u64 },
}

/// The writer thread: it opens, writes and closes the files away from the audio. It corrects the sizes each second.
///
/// Why: a file that a crash cuts short still opens. Errors go to the log and to the `error` of the status.
pub(super) fn writer(commands: Receiver<Command>) {
    struct Open { file: BufWriter<File>, size_at: u64, data: u64, synced: Instant, path: PathBuf }
    let mut open: Vec<(u64, Open)> = Vec::new();
    let fix = |open_file: &mut Open| -> std::io::Result<()> {
        open_file.file.flush()?;
        let file = open_file.file.get_mut();
        let end = file.stream_position()?;
        file.seek(SeekFrom::Start(4))?;
        file.write_all(&((end - 8).min(u32::MAX as u64) as u32).to_le_bytes())?;
        file.seek(SeekFrom::Start(open_file.size_at))?;
        file.write_all(&(open_file.data.min(u32::MAX as u64) as u32).to_le_bytes())?;
        file.seek(SeekFrom::Start(end))?;
        Ok(())
    };
    let fail = |what: &str, path: &PathBuf, error: std::io::Error| {
        let message = format!("{what} {}: {error}", path.display());
        wbs_log::warn("sprockets", &message);
        lock(state()).errors.push(message);
    };
    while let Ok(command) = commands.recv() {
        match command {
            Command::Open { id, path, header, size_at } => {
                let result = path.parent().map(std::fs::create_dir_all).unwrap_or(Ok(())).and_then(|_| File::create(&path)).and_then(|file| {
                    let mut file = BufWriter::with_capacity(1 << 20, file);
                    file.write_all(&header)?;
                    Ok(file)
                });
                match result {
                    Ok(file) => {
                        wbs_log::information("sprockets", &format!("capturing {}", path.display()));
                        open.push((id, Open { file, size_at, data: 0, synced: Instant::now(), path }));
                    }
                    Err(error) => fail("could not open", &path, error),
                }
            }
            Command::Data { id, bytes } => {
                if let Some((_, open_file)) = open.iter_mut().find(|(open_id, _)| *open_id == id) {
                    let result = open_file.file.write_all(&bytes).and_then(|_| {
                        open_file.data += bytes.len() as u64;
                        if open_file.synced.elapsed() >= Duration::from_secs(1) { open_file.synced = Instant::now(); fix(open_file) } else { Ok(()) }
                    });
                    if let Err(error) = result {
                        let path = open_file.path.clone();
                        open.retain(|(open_id, _)| *open_id != id);
                        fail("could not write", &path, error);
                    }
                }
            }
            Command::Close { id } => {
                if let Some(position) = open.iter().position(|(open_id, _)| *open_id == id) {
                    let (_, mut open_file) = open.remove(position);
                    if open_file.data % 2 == 1 { let _ = open_file.file.write_all(&[0]); }
                    match fix(&mut open_file) {
                        Ok(()) => wbs_log::information("sprockets", &format!("closed {} ({} MB)", open_file.path.display(), open_file.data / 1_000_000)),
                        Err(error) => fail("could not close", &open_file.path, error),
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{timecode::date_of, RATE_SAMPLES};

    #[test]
    fn date_and_header() {
        assert_eq!(date_of(0, 0), "1970-01-01");
        assert_eq!(date_of(1_796_342_400 * RATE_SAMPLES, 0), "2026-12-04");
        let (header, at) = broadcast_wave_header(&["TRK1 a".into(), "TRK2 b".into(), "TRK3 c".into()], 12345, "2026-12-04", "00:00:00;00", "29.97");
        assert_eq!(&header[..4], b"RIFF");
        assert_eq!(&header[at as usize - 4..at as usize], b"data");
        assert_eq!(header.len() as u64, at + 4);
        let bext_start = header.windows(4).position(|window| window == b"bext").unwrap() + 8;
        assert_eq!(u64::from_le_bytes(header[bext_start + 338..bext_start + 346].try_into().unwrap()), 12345, "bext TimeReference");
    }
}

// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The Broadcast WAVE files of SPROCKETS: the file header and the writer thread.
//!
//! Why a separate file: the file format and the disk work are one job, away from the audio thread. engine.rs sends
//! the `Cmd`s, and lib.rs starts the writer. lib.rs re-exports `bwf_header`.

use super::identity::{checksum_text, CHECKSUM_ELEMENT, CHECKSUM_LENGTH, IDENTIFIER_ELEMENT};
use super::{lock, mix_follow, state, RATE};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};
use uuid::Uuid;

// ── Broadcast WAVE ───────────────────────────────────────────────────────────────────────────────────────────────────

/// The header of a file, and the places in it that are filled later.
pub struct WaveHeader {
    pub bytes: Vec<u8>,
    /// Where the size of the data chunk goes, each second and at the close.
    pub size_at: u64,
    /// Where the checksum of the audio goes, at the close. Until then there are spaces.
    pub checksum_at: u64,
}

/// Gives the header of a file: RIFF/WAVE, bext (602 bytes + coding history), the format chunk (PCM (Pulse-Code
/// Modulation), or EXTENSIBLE above two
/// channels), iXML, then the header of the data chunk.
///
/// Why: the bext TimeReference and the iXML put the timecode, the track names and the UUID (Universally Unique
/// Identifier) in the file, so they go where the file goes.
pub fn broadcast_wave_header(tracks: &[String], samples_of_day: u64, date: &str, timecode: &str, frame_rate: &str, identifier: &Uuid) -> WaveHeader {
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
    let mut xml = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><BWFXML><IXML_VERSION>1.61</IXML_VERSION><PROJECT>WBS SPROCKETS</PROJECT><TAPE>{date}</TAPE><{IDENTIFIER_ELEMENT}>{identifier}</{IDENTIFIER_ELEMENT}><SPEED><MASTER_SPEED>{rate}</MASTER_SPEED><CURRENT_SPEED>{rate}</CURRENT_SPEED><TIMECODE_RATE>{rate}</TIMECODE_RATE><TIMECODE_FLAG>{flag}</TIMECODE_FLAG><FILE_SAMPLE_RATE>{RATE}</FILE_SAMPLE_RATE><AUDIO_BIT_DEPTH>24</AUDIO_BIT_DEPTH><TIMESTAMP_SAMPLES_SINCE_MIDNIGHT_HI>{}</TIMESTAMP_SAMPLES_SINCE_MIDNIGHT_HI><TIMESTAMP_SAMPLES_SINCE_MIDNIGHT_LO>{}</TIMESTAMP_SAMPLES_SINCE_MIDNIGHT_LO><TIMESTAMP_SAMPLE_RATE>{RATE}</TIMESTAMP_SAMPLE_RATE></SPEED><TRACK_LIST><TRACK_COUNT>{}</TRACK_COUNT>{track_list}</TRACK_LIST><WARD_BECK><{CHECKSUM_ELEMENT}>", samples_of_day >> 32, samples_of_day & 0xFFFF_FFFF, tracks.len()).into_bytes();
    let checksum_in_xml = xml.len() as u64;
    xml.extend_from_slice(&[b' '; CHECKSUM_LENGTH]);
    xml.extend_from_slice(format!("</{CHECKSUM_ELEMENT}></WARD_BECK></BWFXML>").as_bytes());
    if xml.len() % 2 == 1 { xml.push(b' '); }
    header.extend_from_slice(b"iXML");
    header.extend_from_slice(&(xml.len() as u32).to_le_bytes());
    let checksum_at = header.len() as u64 + checksum_in_xml;
    header.extend_from_slice(&xml);
    header.extend_from_slice(b"data\0\0\0\0");
    let size_at = header.len() as u64 - 4;
    WaveHeader { bytes: header, size_at, checksum_at }
}

/// A command from the audio thread to the writer thread.
pub(super) enum Command {
    Open { id: u64, identifier: Uuid, path: PathBuf, header: WaveHeader },
    Data { id: u64, bytes: Vec<u8> },
    Close { id: u64 },
}

/// A file that the writer thread has open.
struct Open {
    file: BufWriter<File>,
    identifier: Uuid,
    size_at: u64,
    checksum_at: u64,
    data: u64,
    /// The checksum of the audio written until now. Why: at the close nothing has to be read again.
    checksum: Sha256,
    synced: Instant,
    path: PathBuf,
}

/// Puts the finished checksum in the closed file, in its sidecar and in the status.
fn seal(mut open_file: Open) -> std::io::Result<()> {
    let checksum = checksum_text(open_file.checksum);
    open_file.file.seek(SeekFrom::Start(open_file.checksum_at))?;
    open_file.file.write_all(checksum.as_bytes())?;
    open_file.file.flush()?;
    mix_follow::seal_sidecar(&open_file.path, &open_file.identifier, &checksum);
    if let Some(row) = lock(state()).files.iter_mut().find(|row| row.identifier == open_file.identifier) {
        row.audio_checksum = Some(checksum);
    }
    Ok(())
}

/// Makes the file at `path` and writes its header through to the disk file. Why at once: a crash in the first second
/// must leave the UUID in the file.
fn create(path: &Path, header: &[u8]) -> std::io::Result<BufWriter<File>> {
    path.parent().map(std::fs::create_dir_all).unwrap_or(Ok(()))?;
    let mut file = BufWriter::with_capacity(1 << 20, File::create(path)?);
    file.write_all(header)?;
    file.flush()?;
    Ok(file)
}

/// The writer thread: it opens, writes and closes the files away from the audio. It corrects the sizes each second.
///
/// Why: a file that a crash cuts short still opens. Errors go to the log and to the `error` of the status.
pub(super) fn writer(commands: Receiver<Command>) {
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
            Command::Open { id, identifier, path, header } => {
                match create(&path, &header.bytes) {
                    Ok(file) => {
                        wbs_log::information("sprockets", &format!("capturing {}", path.display()));
                        open.push((id, Open { file, identifier, size_at: header.size_at, checksum_at: header.checksum_at, data: 0, checksum: Sha256::new(), synced: Instant::now(), path }));
                    }
                    Err(error) => fail("could not open", &path, error),
                }
            }
            Command::Data { id, bytes } => {
                if let Some((_, open_file)) = open.iter_mut().find(|(open_id, _)| *open_id == id) {
                    let result = open_file.file.write_all(&bytes).and_then(|_| {
                        open_file.data += bytes.len() as u64;
                        open_file.checksum.update(&bytes);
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
                    let (path, megabytes) = (open_file.path.clone(), open_file.data / 1_000_000);
                    match fix(&mut open_file).and_then(|_| seal(open_file)) {
                        Ok(()) => wbs_log::information("sprockets", &format!("closed {} ({megabytes} MB)", path.display())),
                        Err(error) => fail("could not close", &path, error),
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
        let identifier = super::super::identity::new_identifier(0);
        let WaveHeader { bytes: header, size_at: at, checksum_at } = broadcast_wave_header(&["TRK1 a".into(), "TRK2 b".into(), "TRK3 c".into()], 12345, "2026-12-04", "00:00:00;00", "29.97", &identifier);
        assert_eq!(&header[..4], b"RIFF");
        assert_eq!(&header[at as usize - 4..at as usize], b"data");
        assert_eq!(header.len() as u64, at + 4);
        let bext_start = header.windows(4).position(|window| window == b"bext").unwrap() + 8;
        assert_eq!(u64::from_le_bytes(header[bext_start + 338..bext_start + 346].try_into().unwrap()), 12345, "bext TimeReference");
        let text = String::from_utf8_lossy(&header[checksum_at as usize - 14..]).into_owned();
        assert!(text.starts_with(&format!("<AUDIO_SHA256>{}</AUDIO_SHA256>", " ".repeat(CHECKSUM_LENGTH))), "the place of the checksum: {text}");
    }

    /// The writer thread tells the status the checksum of the file that it closed.
    #[test]
    fn the_status_gets_the_checksum_at_the_close() {
        use super::super::{identity, FileRow};
        let folder = identity::tests::Folder::new("status");
        let identifier = identity::new_identifier(0);
        let path = folder.0.join("take.wav");
        let header = broadcast_wave_header(&["ONE".into()], 0, "2026-12-30", "00:00:00.00", "100", &identifier);
        lock(state()).files.push_back(FileRow { identifier, audio_checksum: None, path: path.to_string_lossy().into_owned(), timecode: String::new(), tracks: 1, samples: 2, open: true });
        let (commands, received) = std::sync::mpsc::channel();
        for command in [Command::Open { id: 1, identifier, path, header }, Command::Data { id: 1, bytes: vec![1, 2, 3] }, Command::Data { id: 1, bytes: vec![4, 5, 6] }, Command::Close { id: 1 }] {
            commands.send(command).unwrap();
        }
        drop(commands);
        writer(received);
        let status = super::super::status();
        let row = status["files"].as_array().unwrap().iter().find(|row| row["uuid"] == serde_json::json!(identifier.to_string())).unwrap();
        assert_eq!(row["audio_sha256"], serde_json::json!(checksum_text(Sha256::new_with_prefix([1u8, 2, 3, 4, 5, 6]))));
    }
}

// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The Broadcast WAVE files of SPROCKETS: the file header and the writer thread.
//!
//! Why a separate file: the file format and the disk work are one job, away from the audio thread. engine.rs sends
//! the commands, and lib.rs starts the writer. derive.rs writes its new files through the same `WaveWriter`, so every
//! file gets its checksum and is made read-only in one place (`WaveWriter::close`).

use super::capture_context::{coding_history, context_now, Followed, CHANGES_ELEMENT, CHANGES_ROOM, CONTEXT_ELEMENT};
use super::identity::{checksum_text, CHECKSUM_ELEMENT, CHECKSUM_LENGTH, IDENTIFIER_ELEMENT, RECIPE_ELEMENT, SOURCE_ELEMENT};
use super::protection::{make_read_only, NOT_READ_ONLY};
use super::{lock, long_wave, mix_follow, state, FileRow, RATE};
use serde_json::{json, Value};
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
    /// Where the changes of the capture context go, while the file is written. None: the file has no context that can change.
    pub changes_at: Option<u64>,
    /// The bytes in one sample of every track.
    pub frame_size: u64,
}

/// The iXML element of the moment at which a capture started, inside the vendor object `WARD_BECK`. The asset catalogue of the Tap
/// reads it as the creation date of the take (WardBeckSystems/WBSps.ca-Site-building-tools#176).
pub(super) const START_ELEMENT: &str = "CAPTURE_START";

/// What the header says of where the audio comes from.
pub(super) enum Told<'told> {
    Nothing,
    /// A capture: its context at the start (capture_context.rs), and the moment of its first sample on the clock of this
    /// machine with its zone (`timecode::moment_of`). An empty moment is left out.
    Captured(&'told Value, &'told str),
    /// A file made from another one.
    Derived(&'told Origin),
}

/// The recording that a new file is made from, and what was done to it. Why: a change of audio is a new file, and the new
/// file says where it comes from.
pub(super) struct Origin {
    pub identifier: Uuid,
    pub file_name: String,
    /// What was done, as JSON (JavaScript Object Notation).
    pub recipe: String,
    /// The context elements of the source, as they stand in its iXML chunk. Empty: none, or not taken over.
    pub context: String,
}

/// Writes text so that it can stand in XML (Extensible Markup Language).
pub(super) fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Gives the header of a file that a capture makes. See `header_of`.
pub fn broadcast_wave_header(tracks: &[String], samples_of_day: u64, date: &str, timecode: &str, frame_rate: &str, identifier: &Uuid) -> WaveHeader {
    header_of(tracks, samples_of_day, date, timecode, frame_rate, identifier, Told::Nothing)
}

/// The parts of the iXML chunk that say where the audio comes from: beside the other objects, and first in `WARD_BECK`.
#[derive(Default)]
struct ToldParts {
    beside: String,
    vendor: String,
    /// Where the changes go, in bytes from the start of `vendor`.
    changes: Option<usize>,
}

impl ToldParts {
    fn of(told: &Told) -> ToldParts {
        match told {
            Told::Nothing => ToldParts::default(),
            Told::Derived(origin) => ToldParts {
                beside: format!("<HISTORY><{SOURCE_ELEMENT}>{}</{SOURCE_ELEMENT}><PARENT_FILENAME>{}</PARENT_FILENAME></HISTORY>", origin.identifier, escape_xml(&origin.file_name)),
                vendor: format!("<{RECIPE_ELEMENT}>{}</{RECIPE_ELEMENT}>{}", escape_xml(&origin.recipe), origin.context),
                changes: None,
            },
            Told::Captured(context, started) => {
                // The iXML specification has the room, and TOD: the timecode is the time of day.
                let room = context["room"]["value"].as_str().map(|room| format!("<LOCATION><LOCATION_NAME>{}</LOCATION_NAME></LOCATION>", escape_xml(room))).unwrap_or_default();
                // The creation date with its zone: the bext chunk has the local day and the time of UTC (Coordinated Universal Time), and no zone.
                let moment = Some(started).filter(|started| !started.is_empty()).map(|started| format!("<{START_ELEMENT}>{}</{START_ELEMENT}>", escape_xml(started))).unwrap_or_default();
                let start = format!("{moment}<{CONTEXT_ELEMENT}>{}</{CONTEXT_ELEMENT}><{CHANGES_ELEMENT}>", escape_xml(&context.to_string()));
                let changes = start.len();
                ToldParts { beside: format!("{room}<TIMECODE_SOURCE><PROTOCOL>TOD</PROTOCOL></TIMECODE_SOURCE>"), vendor: format!("{start}{:CHANGES_ROOM$}</{CHANGES_ELEMENT}>", "[]"), changes: Some(changes) }
            }
        }
    }
}

/// Gives the header of a file: RIFF/WAVE, the empty place for the sizes of a long file (long_wave.rs), bext (602 bytes + coding history), the format chunk (PCM (Pulse-Code
/// Modulation), or EXTENSIBLE above two
/// channels), iXML, then the header of the data chunk.
///
/// Why: the bext TimeReference and the iXML put the timecode, the track names and the UUID (Universally Unique
/// Identifier) in the file, so they go where the file goes. A file made from another one has the UUID and the name of its
/// source in the iXML object `HISTORY`. A capture has its context (`told`).
pub(super) fn header_of(tracks: &[String], samples_of_day: u64, date: &str, timecode: &str, frame_rate: &str, identifier: &Uuid, told: Told) -> WaveHeader {
    let channel_count = tracks.len().max(1) as u16;
    let mut header = long_wave::short_start();
    // bext.
    let mut history = format!("A=PCM,F={RATE},W=24,M=multitrack,T=Ward-Beck SPROCKETS M411\r\n");
    if let Told::Captured(context, _) = told { history.push_str(&coding_history(context, RATE)); }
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
    let (rate, flag) = match frame_rate { "24" => ("24/1", "NDF"), "25" => ("25/1", "NDF"), "29.97" => ("30000/1001", "DF"), "100" => ("100/1", "NDF"), _ => ("30/1", "NDF") };
    let track_list: String = tracks.iter().enumerate().map(|(track_index, track)| format!("<TRACK><CHANNEL_INDEX>{0}</CHANNEL_INDEX><INTERLEAVE_INDEX>{0}</INTERLEAVE_INDEX><NAME>{1}</NAME></TRACK>", track_index + 1, escape_xml(track))).collect();
    let parts = ToldParts::of(&told);
    let mut xml = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><BWFXML><IXML_VERSION>1.61</IXML_VERSION><PROJECT>WBS SPROCKETS</PROJECT><TAPE>{date}</TAPE><{IDENTIFIER_ELEMENT}>{identifier}</{IDENTIFIER_ELEMENT}><SPEED><MASTER_SPEED>{rate}</MASTER_SPEED><CURRENT_SPEED>{rate}</CURRENT_SPEED><TIMECODE_RATE>{rate}</TIMECODE_RATE><TIMECODE_FLAG>{flag}</TIMECODE_FLAG><FILE_SAMPLE_RATE>{RATE}</FILE_SAMPLE_RATE><AUDIO_BIT_DEPTH>24</AUDIO_BIT_DEPTH><TIMESTAMP_SAMPLES_SINCE_MIDNIGHT_HI>{}</TIMESTAMP_SAMPLES_SINCE_MIDNIGHT_HI><TIMESTAMP_SAMPLES_SINCE_MIDNIGHT_LO>{}</TIMESTAMP_SAMPLES_SINCE_MIDNIGHT_LO><TIMESTAMP_SAMPLE_RATE>{RATE}</TIMESTAMP_SAMPLE_RATE></SPEED><TRACK_LIST><TRACK_COUNT>{}</TRACK_COUNT>{track_list}</TRACK_LIST>{}<WARD_BECK>", samples_of_day >> 32, samples_of_day & 0xFFFF_FFFF, tracks.len(), parts.beside).into_bytes();
    let vendor_in_xml = xml.len();
    xml.extend_from_slice(format!("{}<{CHECKSUM_ELEMENT}>", parts.vendor).as_bytes());
    let checksum_in_xml = xml.len() as u64;
    xml.extend_from_slice(&[b' '; CHECKSUM_LENGTH]);
    xml.extend_from_slice(format!("</{CHECKSUM_ELEMENT}></WARD_BECK></BWFXML>").as_bytes());
    if xml.len() % 2 == 1 { xml.push(b' '); }
    header.extend_from_slice(b"iXML");
    header.extend_from_slice(&(xml.len() as u32).to_le_bytes());
    let checksum_at = header.len() as u64 + checksum_in_xml;
    let changes_at = parts.changes.map(|changes| (header.len() + vendor_in_xml + changes) as u64);
    header.extend_from_slice(&xml);
    header.extend_from_slice(b"data\0\0\0\0");
    let size_at = header.len() as u64 - 4;
    WaveHeader { bytes: header, size_at, checksum_at, changes_at, frame_size: u64::from(align) }
}

/// A command from the audio thread to the writer thread. `sidecar` goes beside the new file.
pub(super) enum Command {
    Open { id: u64, identifier: Uuid, path: PathBuf, header: WaveHeader, sidecar: Value },
    Data { id: u64, bytes: Vec<u8> },
    Close { id: u64 },
}

/// The most names that are tried for a new file when its name is taken.
const MOST_NAMES: usize = 1000;

/// A WAVE file that is being written. Until `close` it can be written; after that nothing here writes to it again.
pub(super) struct WaveWriter {
    file: BufWriter<File>,
    /// Where the file is. It is not the path asked for when that name was taken.
    pub path: PathBuf,
    size_at: u64,
    checksum_at: u64,
    changes_at: Option<u64>,
    frame_size: u64,
    /// The file is an RF64 file from now on (long_wave.rs).
    is_long: bool,
    /// The largest size that goes in a 32-bit field. Why a field: the tests make it small.
    largest_short_size: u64,
    data: u64,
    /// The checksum of the audio written until now. Why: at the close nothing has to be read again.
    checksum: Sha256,
    synced: Instant,
}

/// What `WaveWriter::close` gives: the checksum of the audio, and why the file is not read-only (None: it is).
pub(super) struct Closed {
    pub checksum: String,
    pub not_read_only: Option<String>,
}

/// Makes the first file that does not exist yet of `path`, `<name> (2)` … with the same extension. Also gives its path.
pub(super) fn new_file(path: &Path) -> std::io::Result<(File, PathBuf)> {
    let part = |part: Option<&std::ffi::OsStr>| part.unwrap_or_default().to_string_lossy().into_owned();
    let (stem, extension) = (part(path.file_stem()), part(path.extension()));
    let mut candidate = path.to_path_buf();
    for number in 2..=MOST_NAMES {
        match File::create_new(&candidate) {
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => candidate = path.with_file_name(format!("{stem} ({number}).{extension}")),
            result => return result.map(|file| (file, candidate)),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

impl WaveWriter {
    /// Makes a new file at `path` and writes its header through to the disk file. When the name is taken, the new file is
    /// `<name> (2).wav`, `<name> (3).wav` …
    ///
    /// Why at once: a crash in the first second must leave the UUID in the file. Why a new name: a file that exists is
    /// never emptied. Two Taps that record to one network folder cut at the same second and ask for the same name.
    pub fn create(path: &Path, header: &WaveHeader) -> std::io::Result<WaveWriter> {
        path.parent().map(std::fs::create_dir_all).unwrap_or(Ok(()))?;
        let (file, path) = new_file(path)?;
        let mut file = BufWriter::with_capacity(1 << 20, file);
        file.write_all(&header.bytes)?;
        file.flush()?;
        Ok(WaveWriter { file, path, size_at: header.size_at, checksum_at: header.checksum_at, changes_at: header.changes_at, frame_size: header.frame_size, is_long: false, largest_short_size: long_wave::LARGEST_SHORT_SIZE, data: 0, checksum: Sha256::new(), synced: Instant::now() })
    }

    /// Adds audio. It corrects the sizes in the header each second. Why: a file that a crash cuts short still opens.
    pub fn write(&mut self, audio: &[u8]) -> std::io::Result<()> {
        self.file.write_all(audio)?;
        self.data += audio.len() as u64;
        self.checksum.update(audio);
        if self.synced.elapsed() >= Duration::from_secs(1) {
            self.synced = Instant::now();
            self.fix_sizes()?;
        }
        Ok(())
    }

    /// Writes the sizes of the file and of its audio in the header. A file that became too long for them becomes RF64.
    fn fix_sizes(&mut self) -> std::io::Result<()> {
        self.file.flush()?;
        let end = self.file.stream_position()?;
        let becomes_long = !self.is_long && end - 8 > self.largest_short_size;
        self.is_long |= becomes_long;
        if self.is_long {
            // One write, so that no reader and no crash finds half of it.
            self.write_at(0, &long_wave::long_start(end, self.data, self.frame_size))?;
        } else {
            self.write_at(4, &((end - 8) as u32).to_le_bytes())?;
            self.write_at(self.size_at, &(self.data as u32).to_le_bytes())?;
        }
        if becomes_long {
            // Until this write the size of the audio is that of one second ago, which is right for a crash here too.
            self.write_at(self.size_at, &long_wave::SIZE_IS_ELSEWHERE.to_le_bytes())?;
            wbs_log::information("sprockets", &format!("{} passed 4 GB: it is an RF64 file now", self.path.display()));
        }
        self.file.seek(SeekFrom::Start(end))?;
        Ok(())
    }

    /// Writes `bytes` at byte `position` of the file, through to the disk file.
    fn write_at(&mut self, position: u64, bytes: &[u8]) -> std::io::Result<()> {
        self.file.seek(SeekFrom::Start(position))?;
        self.file.write_all(bytes)?;
        self.file.flush()
    }

    /// Writes the changes of the capture context in their room in the header. Why there and at once: a file that a crash
    /// cuts short has them, and nothing stands after the audio.
    fn write_changes(&mut self, changes: &str) -> std::io::Result<()> {
        let Some(changes_at) = self.changes_at else { return Ok(()) };
        let end = self.file.stream_position()?;
        self.write_at(changes_at, format!("{changes:CHANGES_ROOM$}").as_bytes())?;
        self.file.seek(SeekFrom::Start(end))?;
        Ok(())
    }

    /// Finishes the file: the padding byte, the sizes, the checksum, then read-only. Why last: every write is before it.
    pub fn close(mut self) -> std::io::Result<Closed> {
        if self.data % 2 == 1 {
            self.file.write_all(&[0])?;
        }
        self.fix_sizes()?;
        let checksum = checksum_text(std::mem::take(&mut self.checksum));
        self.write_at(self.checksum_at, checksum.as_bytes())?;
        Ok(Closed { checksum, not_read_only: make_read_only(self.file.get_ref()).err() })
    }
}

/// Changes the row of recording `identifier` in the status, if it still has one.
fn change_row(identifier: &Uuid, change: impl FnOnce(&mut FileRow)) {
    if let Some(row) = lock(state()).files.iter_mut().find(|row| row.identifier == *identifier) {
        change(row);
    }
}

/// Opens the file of a recording with its sidecar. A name that was taken is told in the log and in the status.
fn open_recording(identifier: &Uuid, path: &Path, header: &WaveHeader, mut sidecar: Value) -> std::io::Result<WaveWriter> {
    let file = WaveWriter::create(path, header)?;
    if file.path != path {
        wbs_log::warn("sprockets", &format!("{} exists and is kept", path.display()));
        sidecar["file"] = json!(file.path.file_name().map(|name| name.to_string_lossy()));
        change_row(identifier, |row| row.path = file.path.to_string_lossy().into_owned());
    }
    mix_follow::write_sidecar(&file.path, &sidecar);
    wbs_log::information("sprockets", &format!("capturing {}", file.path.display()));
    Ok(file)
}

/// Closes the file of a recording and tells it.
fn close_recording(identifier: &Uuid, file: WaveWriter) -> std::io::Result<()> {
    let (path, megabytes) = (file.path.clone(), file.data / 1_000_000);
    let closed = file.close()?;
    wbs_log::information("sprockets", &format!("closed {} ({megabytes} MB)", path.display()));
    let trouble = tell_closed(identifier, &path, closed);
    keep_newest_trouble(&mut lock(state()).errors, trouble);
    // After the sidecar has the checksum: the catalogue keeps the take as sealed.
    crate::catalogue::register_take(&path);
    Ok(())
}

/// Puts what the close gave in the sidecar and in the row of the status. Gives the message of a file that could not be
/// made read-only, which goes to the log too. The capture goes on.
fn tell_closed(identifier: &Uuid, path: &Path, closed: Closed) -> Option<String> {
    mix_follow::seal_sidecar(path, identifier, &closed.checksum);
    let trouble = closed.not_read_only.map(|reason| format!("{NOT_READ_ONLY} {}: {reason}", path.display()));
    change_row(identifier, |row| {
        row.audio_checksum = Some(closed.checksum);
        row.read_only = Some(trouble.is_none());
    });
    if let Some(message) = &trouble {
        wbs_log::warn("sprockets", message);
    }
    trouble
}

/// Keeps one message of a file that is not read-only in `errors`: the newest, or none when the newest file is.
///
/// Why: a long capture onto a disk without permissions closes a file each ten minutes.
fn keep_newest_trouble(errors: &mut Vec<String>, trouble: Option<String>) {
    errors.retain(|error| !error.starts_with(NOT_READ_ONLY));
    errors.extend(trouble);
}

/// Gives the capture context now of the tracks (by index). None: do not look.
pub(super) type Look<'look> = dyn Fn(&[usize]) -> Option<Value> + 'look;

/// A recording that the writer thread writes.
struct OpenRecording {
    id: u64,
    identifier: Uuid,
    file: WaveWriter,
    /// The bytes in one sample of every track.
    frame_size: u64,
    followed: Option<Followed>,
}

impl OpenRecording {
    fn write(&mut self, audio: &[u8], look: &Look) -> std::io::Result<()> {
        self.file.write(audio)?;
        if self.followed.as_ref().is_some_and(Followed::is_due) {
            self.follow(look)?;
        }
        Ok(())
    }

    /// Looks for changes of the capture context, and writes new ones in the header and in the sidecar.
    fn follow(&mut self, look: &Look) -> std::io::Result<()> {
        let Some(followed) = &mut self.followed else { return Ok(()) };
        if followed.look(self.file.data / self.frame_size, look) {
            self.file.write_changes(&followed.text())?;
            mix_follow::change_sidecar(&self.file.path, &self.identifier, |content| content["capture_context_changes"] = json!(followed.changes));
        }
        Ok(())
    }

    /// Closes the file, after a last look for changes.
    fn close(mut self, look: &Look) -> std::io::Result<()> {
        self.follow(look)?;
        close_recording(&self.identifier, self.file)
    }
}

/// The writer thread: it opens, writes and closes the files away from the audio.
///
/// Errors go to the log and to the `error` of the status. A file that could not be written to its end stays writable and
/// has no checksum: derive.rs can make a repaired copy of it.
pub(super) fn writer(commands: Receiver<Command>) {
    writer_with(commands, &context_now);
}

/// The writer thread, with where it looks for changes of the capture context. Why: the tests give their own.
pub(super) fn writer_with(commands: Receiver<Command>, look: &Look) {
    let mut open: Vec<OpenRecording> = Vec::new();
    let fail = |what: &str, path: &Path, error: std::io::Error| {
        let message = format!("{what} {}: {error}", path.display());
        wbs_log::warn("sprockets", &message);
        lock(state()).errors.push(message);
    };
    while let Ok(command) = commands.recv() {
        match command {
            Command::Open { id, identifier, path, header, sidecar } => {
                let followed = Followed::new(&sidecar["capture_context"]);
                let frame_size = 3 * sidecar["tracks"].as_array().map_or(1, |tracks| tracks.len().max(1)) as u64;
                match open_recording(&identifier, &path, &header, sidecar) {
                    Ok(file) => open.push(OpenRecording { id, identifier, file, frame_size, followed }),
                    Err(error) => fail("could not open", &path, error),
                }
            }
            Command::Data { id, bytes } => {
                if let Some(position) = open.iter().position(|recording| recording.id == id) {
                    if let Err(error) = open[position].write(&bytes, look) {
                        fail("could not write", &open.remove(position).file.path, error);
                    }
                }
                super::outbox::give_back(bytes);
            }
            Command::Close { id } => {
                if let Some(position) = open.iter().position(|recording| recording.id == id) {
                    let recording = open.remove(position);
                    let path = recording.file.path.clone();
                    if let Err(error) = recording.close(look) {
                        fail("could not close", &path, error);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "long_wave_tests.rs"]
mod long_wave_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{timecode::{date_of, moment_of}, RATE_SAMPLES};

    #[test]
    fn date_and_header() {
        assert_eq!(date_of(0, 0), "1970-01-01");
        assert_eq!(date_of(1_796_342_400 * RATE_SAMPLES, 0), "2026-12-04");
        // The creation date of a take: the same moment on the clock of three zones, each with its zone.
        let moment = 1_798_679_700 * RATE_SAMPLES;
        assert_eq!(moment_of(moment, -5 * 3600), "2026-12-30T20:15:00-05:00");
        assert_eq!(moment_of(moment, 0), "2026-12-31T01:15:00+00:00");
        assert_eq!(moment_of(moment, 5 * 3600 + 1800), "2026-12-31T06:45:00+05:30");
        let identifier = super::super::identity::new_identifier(0);
        let WaveHeader { bytes: header, size_at: at, checksum_at, .. } = broadcast_wave_header(&["TRK1 a".into(), "TRK2 b".into(), "TRK3 c".into()], 12345, "2026-12-04", "00:00:00;00", "29.97", &identifier);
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
        use super::super::identity;
        let folder = identity::tests::Folder::new("status");
        let identifier = identity::new_identifier(0);
        let path = folder.0.join("take.wav");
        let header = broadcast_wave_header(&["ONE".into()], 0, "2026-12-30", "00:00:00.00", "100", &identifier);
        lock(state()).files.push_back(FileRow { identifier, audio_checksum: None, read_only: None, path: path.to_string_lossy().into_owned(), timecode: String::new(), tracks: 1, samples: 2, open: true });
        let (commands, received) = std::sync::mpsc::channel();
        for command in [Command::Open { id: 1, identifier, path, header, sidecar: json!({}) }, Command::Data { id: 1, bytes: vec![1, 2, 3] }, Command::Data { id: 1, bytes: vec![4, 5, 6] }, Command::Close { id: 1 }] {
            commands.send(command).unwrap();
        }
        drop(commands);
        writer(received);
        let status = super::super::status();
        let row = status["files"].as_array().unwrap().iter().find(|row| row["uuid"] == serde_json::json!(identifier.to_string())).unwrap();
        assert_eq!(row["read_only"], json!(true));
        assert_eq!(row["audio_sha256"], serde_json::json!(checksum_text(Sha256::new_with_prefix([1u8, 2, 3, 4, 5, 6]))));
    }

    /// Why: two Taps that record to one folder ask for the same name in the same second. Neither take is lost.
    #[test]
    fn a_name_that_is_taken_is_kept_and_the_take_gets_another() {
        use super::super::identity;
        let folder = identity::tests::Folder::new("taken");
        let (taken, identifier) = (folder.0.join("take.wav"), identity::new_identifier(0));
        std::fs::write(&taken, "the take of another Tap").unwrap();
        std::fs::write(folder.0.join("take.wav.json"), "its sidecar").unwrap();
        lock(state()).files.push_back(FileRow { identifier, audio_checksum: None, read_only: None, path: taken.to_string_lossy().into_owned(), timecode: String::new(), tracks: 1, samples: 1, open: true });
        let header = broadcast_wave_header(&["ONE".into()], 0, "2026-12-30", "00:00:00.00", "100", &identifier);
        let (commands, received) = std::sync::mpsc::channel();
        let sidecar = json!({"file": "take.wav", "asset": {"uuid": identifier.to_string()}});
        for command in [Command::Open { id: 1, identifier, path: taken.clone(), header, sidecar }, Command::Data { id: 1, bytes: vec![1, 2, 3] }, Command::Close { id: 1 }] {
            commands.send(command).unwrap();
        }
        drop(commands);
        writer(received);
        let second = folder.0.join("take (2).wav");
        assert_eq!(std::fs::read_to_string(&taken).unwrap(), "the take of another Tap");
        assert_eq!(std::fs::read_to_string(folder.0.join("take.wav.json")).unwrap(), "its sidecar");
        assert_eq!(identity::read_identity(&second).unwrap().identifier, Some(identifier));
        let sidecar: Value = serde_json::from_str(&std::fs::read_to_string(folder.0.join("take (2).wav.json")).unwrap()).unwrap();
        assert_eq!(sidecar["file"], json!("take (2).wav"));
        assert!(sidecar["asset"]["audio_sha256"].is_string());
        assert!(lock(state()).files.iter().any(|row| row.identifier == identifier && row.path == second.to_string_lossy()));
    }

    /// The catalogue of the Tap is told of a take when the writer closed it, with the checksum in the file
    /// (WardBeckSystems/WBSps.ca-Site-building-tools#154).
    #[test]
    fn a_closed_take_goes_to_the_catalogue() {
        use super::super::{catalogue, identity};
        wbs_plugin::register(&catalogue::tests::Catalogue);
        let folder = identity::tests::Folder::new("told");
        let (take, identifier) = (folder.0.join("told take.wav"), identity::new_identifier(0));
        let header = broadcast_wave_header(&["ONE".into()], 0, "2026-12-31", "00:00:00.00", "100", &identifier);
        let (commands, received) = std::sync::mpsc::channel();
        let sidecar = json!({"file": "told take.wav", "asset": {"uuid": identifier.to_string()}});
        for command in [Command::Open { id: 1, identifier, path: take.clone(), header, sidecar }, Command::Data { id: 1, bytes: vec![1, 2, 3] }, Command::Close { id: 1 }] {
            commands.send(command).unwrap();
        }
        drop(commands);
        writer(received);
        // The writer does not wait for the catalogue.
        let is_told = || catalogue::tests::PATHS.lock().unwrap().iter().any(|path| *path == take.to_string_lossy());
        let started = std::time::Instant::now();
        while !is_told() && started.elapsed() < std::time::Duration::from_secs(10) {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(is_told(), "the catalogue was not told of {}", take.display());
        assert!(identity::read_identity(&take).unwrap().stored_checksum.is_some(), "the take was sealed before");
    }

    /// Why: a disk without permissions must not stop a recording, and must not be silent.
    #[test]
    fn a_file_that_is_not_read_only_is_told_in_the_status() {
        let identifier = super::super::identity::new_identifier(0);
        lock(state()).files.push_back(FileRow { identifier, audio_checksum: None, read_only: None, path: "card.wav".into(), timecode: String::new(), tracks: 1, samples: 1, open: false });
        let closed = || Closed { checksum: "0".repeat(CHECKSUM_LENGTH), not_read_only: Some("the disk does not keep file permissions".into()) };
        let trouble = tell_closed(&identifier, Path::new("card.wav"), closed());
        let status = super::super::status();
        let row = status["files"].as_array().unwrap().iter().find(|row| row["uuid"] == json!(identifier.to_string())).unwrap();
        assert_eq!((&row["read_only"], row["audio_sha256"].is_string()), (&json!(false), true));
        let mut errors = vec!["could not open other.wav".to_string()];
        keep_newest_trouble(&mut errors, trouble.clone());
        keep_newest_trouble(&mut errors, trouble);
        assert_eq!(errors, ["could not open other.wav", "finished but not read-only: card.wav: the disk does not keep file permissions"]);
        keep_newest_trouble(&mut errors, None);
        assert_eq!(errors.len(), 1);
    }
}

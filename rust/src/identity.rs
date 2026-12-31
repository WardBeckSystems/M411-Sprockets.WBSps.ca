// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The identity of a recording: a UUID (Universally Unique Identifier) and a checksum of its audio, so that a renamed
//! or moved file keeps every reference (WardBeckSystems/WBSps.ca-Site-building-tools#139).
//!
//! - The UUID is given when the file opens, so a growing or cut-short file has one too. It is version 7: it starts with
//!   the time of the first sample, so identifiers sort by recording time. It is in the iXML chunk (`FILE_UID`), in the
//!   sidecar, in the A/V metadata and in the status.
//! - The checksum is SHA-256 (Secure Hash Algorithm, 256 bits) of the audio data only, without the header, the padding
//!   byte or any other chunk. So an edit of a header does not look like changed audio. The writer thread counts it as
//!   it writes and stores it when the file closes. A file without one was not closed, or is older than this.
//! - A copy of a file has the same UUID: `find` gives every copy.
//!
//! Nothing here writes to a file. Nothing here runs on the audio thread but `new_identifier`, which only
//! takes random bits.

use super::capture_context::{CHANGES_ELEMENT, CONTEXT_ELEMENT};
use super::{flac_copy, long_wave, protection};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use uuid::{NoContext, Timestamp, Uuid};

/// The number of characters of a checksum in the file and in JSON (JavaScript Object Notation).
pub(super) const CHECKSUM_LENGTH: usize = 64;
/// The iXML element of the UUID. Why: the iXML specification has it for "a unique number which identifies this physical FILE".
pub(super) const IDENTIFIER_ELEMENT: &str = "FILE_UID";
/// The iXML element of the checksum, inside the vendor object `WARD_BECK`.
pub(super) const CHECKSUM_ELEMENT: &str = "AUDIO_SHA256";
/// The iXML element of the UUID of the recording that a file was made from, inside the object `HISTORY`. Why: the iXML
/// specification has it for the file that this one comes from.
pub(super) const SOURCE_ELEMENT: &str = "PARENT_UID";
/// The iXML element of what was done to the source, inside the vendor object `WARD_BECK`.
pub(super) const RECIPE_ELEMENT: &str = "RECIPE";
/// The most folders inside each other that `find` goes down.
const MOST_DEPTH: usize = 8;
/// The longest iXML chunk that is read. Why: a damaged size must not fill the memory.
const MOST_XML: u64 = 16 << 20;
/// The size of one read while a checksum is made.
const READ_SIZE: usize = 1 << 20;

/// Gives a new UUID for a recording that starts at `start_sample` (samples since the Unix epoch).
pub(super) fn new_identifier(start_sample: u64) -> Uuid {
    let (seconds, samples) = (start_sample / super::RATE_SAMPLES, start_sample % super::RATE_SAMPLES);
    Uuid::new_v7(Timestamp::from_unix(NoContext, seconds, (samples * 1_000_000_000 / super::RATE_SAMPLES) as u32))
}

/// Gives a finished checksum as text, in small hexadecimal letters.
pub(super) fn checksum_text(checksum: Sha256) -> String {
    checksum.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What a Broadcast WAVE file says of itself, and where its audio is.
#[derive(Debug, PartialEq)]
pub struct WaveIdentity {
    /// None: the file is older than the identifiers, or another machine made it.
    pub identifier: Option<Uuid>,
    /// The checksum stored when the file closed. None: not closed, or an older file.
    pub stored_checksum: Option<String>,
    /// The recording that this file was made from (derive.rs). None: a capture.
    pub source: Option<Uuid>,
    /// The first byte of the audio, and its length in bytes.
    audio_start: u64,
    audio_length: u64,
    /// The file is a FLAC copy (flac_copy.rs): its audio has no such place, because it must be decoded.
    is_flac: bool,
}

impl WaveIdentity {
    pub(super) fn of_flac(identifier: Option<Uuid>, stored_checksum: Option<String>, source: Option<Uuid>) -> WaveIdentity {
        WaveIdentity { identifier, stored_checksum, source, audio_start: 0, audio_length: 0, is_flac: true }
    }
}

/// All that a new file made from this one needs: its identity, its format, its place in the day and its tracks.
pub(super) struct WaveDetails {
    pub identity: WaveIdentity,
    /// The first 16 bytes of the format chunk.
    pub format: Vec<u8>,
    /// The date in the bext chunk, and the samples from midnight to the first one.
    pub date: String,
    pub samples_of_day: u64,
    pub track_names: Vec<String>,
    /// The elements of the capture context and its changes, as they stand in the iXML chunk. Empty: none.
    pub context: String,
    /// The bytes in one sample of every track, and those from the start of the audio to the end of the file.
    pub frame_size: u64,
    pub bytes_to_end: u64,
}

impl WaveDetails {
    pub fn audio_start(&self) -> u64 { self.identity.audio_start }
    pub fn audio_length(&self) -> u64 { self.identity.audio_length }
}

/// Gives the names of the tracks in `xml`.
fn track_names(xml: &str) -> Vec<String> {
    xml.split("<TRACK>").skip(1).map(|track| element(track, "NAME").map(unescape_xml).unwrap_or_default()).collect()
}

/// Gives the text of an element back from XML (Extensible Markup Language).
fn unescape_xml(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

/// Gives the capture context element `name` of `xml`. None: not there, or a crash left half of it.
fn context_part(xml: &str, name: &str) -> Option<Value> {
    serde_json::from_str(&unescape_xml(element(xml, name)?)).ok()
}

/// Gives the capture context elements of `xml` for a repaired copy, without the empty room after the changes.
fn context_elements(xml: &str) -> String {
    let elements = [CONTEXT_ELEMENT, CHANGES_ELEMENT].into_iter().filter(|name| context_part(xml, name).is_some());
    elements.filter_map(|name| Some(format!("<{name}>{}</{name}>", element(xml, name)?))).collect()
}

/// Reads the capture context of the Broadcast WAVE file at `path`: `{start, changes}` (capture_context.rs). What the file does
/// not have is left out.
pub fn read_capture_context(path: &Path) -> Result<Value, String> {
    let xml = if flac_copy::is_flac(path) { flac_copy::context_of(path)? } else { read_details(path)?.context };
    let parts = [("start", CONTEXT_ELEMENT), ("changes", CHANGES_ELEMENT)];
    Ok(Value::Object(parts.into_iter().filter_map(|(key, name)| Some((key.to_string(), context_part(&xml, name)?))).collect()))
}

/// Gives the date and the samples since midnight in the bext chunk (EBU (European Broadcasting Union) Tech 3285).
fn origination(bext: &[u8]) -> (String, u64) {
    let date = bext.get(320..330).map(|text| String::from_utf8_lossy(text).trim_end_matches('\0').to_string()).unwrap_or_default();
    let samples = bext.get(338..346).and_then(|bytes| bytes.try_into().ok()).map_or(0, u64::from_le_bytes);
    (date, samples)
}

/// Gives the text of the first element `name` of `xml`.
fn element<'xml>(xml: &'xml str, name: &str) -> Option<&'xml str> {
    let (_, after) = xml.split_once(&format!("<{name}>"))?;
    Some(after.split_once(&format!("</{name}>"))?.0.trim())
}

/// Reads the four letters and the size of the next chunk. None at the end, or where no chunk starts (a file cut short).
fn chunk_header(file: &mut impl Read) -> Option<([u8; 4], u64)> {
    let mut bytes = [0u8; 8];
    file.read_exact(&mut bytes).ok()?;
    let name = [bytes[0], bytes[1], bytes[2], bytes[3]];
    let size = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    name.iter().all(|letter| (b' '..=b'~').contains(letter)).then_some((name, u64::from(size)))
}

/// Gives the length of the audio that starts at `audio_start`, when the file says `size`. None: it does not say one.
///
/// Why: a recording above 4 gigabytes from before RF64 (long_wave.rs) does not say its size, and a damaged file says too
/// much. Then the audio goes to the end of the file, in whole frames (this leaves out the padding byte).
fn audio_length(size: Option<u64>, audio_start: u64, file_length: u64, frame_size: u64) -> u64 {
    let present = file_length - audio_start.min(file_length);
    size.filter(|size| *size <= present).unwrap_or(present - present % frame_size.max(1))
}

/// Reads the identity of the Broadcast WAVE file or the FLAC copy at `path`. It reads the headers, not the audio.
pub fn read_identity(path: &Path) -> Result<WaveIdentity, String> {
    if flac_copy::is_flac(path) {
        return flac_copy::read_identity(path);
    }
    read_details(path).map(|details| details.identity)
}

/// Reads the headers of the Broadcast WAVE file at `path`.
pub(super) fn read_details(path: &Path) -> Result<WaveDetails, String> {
    let fail = |error: std::io::Error| format!("{}: {error}", path.display());
    let file = File::open(path).map_err(fail)?;
    let file_length = file.metadata().map_err(fail)?.len();
    let mut file = BufReader::new(file);
    let mut form = [0u8; 12];
    file.read_exact(&mut form).map_err(fail)?;
    let is_long = long_wave::is_long(&form[..4]);
    if !(is_long || &form[..4] == b"RIFF") || &form[8..] != b"WAVE" {
        let what = if &form[..4] == b"fLaC" { "a FLAC copy; use the recording that it was made from" } else { "not a WAVE file" };
        return Err(format!("{}: {what}", path.display()));
    }
    let (mut position, mut frame_size, mut audio, mut xml) = (12u64, 1u64, None, None);
    let (mut format, mut bext, mut long_size) = (Vec::new(), Vec::new(), None);
    while let Some((name, size)) = chunk_header(&mut file) {
        let start = position + 8;
        let mut length = size;
        match &name {
            b"fmt " => {
                format.clear();
                file.by_ref().take(size.min(16)).read_to_end(&mut format).map_err(fail)?;
                frame_size = format.get(12..14).map_or(1, |bytes| u64::from(u16::from_le_bytes([bytes[0], bytes[1]])));
            }
            b"ds64" if is_long => {
                let mut sizes = Vec::new();
                file.by_ref().take(size.min(16)).read_to_end(&mut sizes).map_err(fail)?;
                long_size = long_wave::audio_size_in(&sizes);
            }
            b"bext" if bext.is_empty() => {
                file.by_ref().take(size.min(602)).read_to_end(&mut bext).map_err(fail)?;
            }
            b"data" if audio.is_none() => {
                let said = if size == u64::from(long_wave::SIZE_IS_ELSEWHERE) { long_size } else { Some(size) };
                length = audio_length(said, start, file_length, frame_size);
                audio = Some((start, length));
            }
            b"iXML" if xml.is_none() => {
                let mut bytes = Vec::new();
                file.by_ref().take(size.min(MOST_XML)).read_to_end(&mut bytes).map_err(fail)?;
                xml = Some(String::from_utf8_lossy(&bytes).into_owned());
            }
            _ => {}
        }
        position = start + length + length % 2;
        file.seek(SeekFrom::Start(position)).map_err(fail)?;
    }
    let (audio_start, audio_length) = audio.ok_or_else(|| format!("{}: no audio in the file", path.display()))?;
    let xml = xml.unwrap_or_default();
    let identifier_in = |name: &str| element(&xml, name).and_then(|text| Uuid::parse_str(text).ok());
    let identity = WaveIdentity {
        identifier: identifier_in(IDENTIFIER_ELEMENT),
        stored_checksum: element(&xml, CHECKSUM_ELEMENT).filter(|text| text.len() == CHECKSUM_LENGTH).map(str::to_ascii_lowercase),
        source: identifier_in(SOURCE_ELEMENT),
        audio_start,
        audio_length,
        is_flac: false,
    };
    let (date, samples_of_day) = origination(&bext);
    Ok(WaveDetails { identity, format, date, samples_of_day, track_names: track_names(&xml), context: context_elements(&xml), frame_size, bytes_to_end: file_length.saturating_sub(audio_start) })
}

/// Reads all the audio of the file at `path` and gives its checksum. It takes seconds for a long file.
pub fn audio_checksum(path: &Path, identity: &WaveIdentity) -> Result<String, String> {
    if identity.is_flac {
        return flac_copy::checksum_of(path);
    }
    checksum_of(path, identity.audio_start, identity.audio_length)
}

/// Gives the checksum of `length` bytes of the file at `path`, from byte `start`.
pub(super) fn checksum_of(path: &Path, start: u64, length: u64) -> Result<String, String> {
    let fail = |error: std::io::Error| format!("{}: {error}", path.display());
    let mut file = File::open(path).map_err(fail)?;
    file.seek(SeekFrom::Start(start)).map_err(fail)?;
    let mut audio = file.take(length);
    let (mut checksum, mut bytes) = (Sha256::new(), vec![0u8; READ_SIZE]);
    loop {
        match audio.read(&mut bytes).map_err(fail)? {
            0 => return Ok(checksum_text(checksum)),
            count => checksum.update(&bytes[..count]),
        }
    }
}

/// Tells whether `path` has the extension of a recording or of a copy of one.
fn is_recording_name(path: &Path) -> bool {
    path.extension().is_some_and(|extension| ["wav", "flac"].iter().any(|known| extension.eq_ignore_ascii_case(known)))
}

/// Adds the WAVE and FLAC files under `folder` to `waves`. It does not follow links, so it cannot go in circles.
fn waves_under(folder: &Path, depth: usize, waves: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let (Ok(kind), path) = (entry.file_type(), entry.path()) else { continue };
        if kind.is_dir() && depth > 0 {
            waves_under(&path, depth - 1, waves);
        } else if kind.is_file() && is_recording_name(&path) {
            waves.push(path);
        }
    }
}

/// Finds the recording `identifier` under `folders`, by what the files say and not by their names. More than one path:
/// copies of one file.
pub fn find(identifier: Uuid, folders: &[PathBuf]) -> Vec<PathBuf> {
    let mut waves = Vec::new();
    for folder in folders {
        waves_under(folder, MOST_DEPTH, &mut waves);
    }
    // One bin can be inside another.
    waves.sort();
    waves.dedup();
    waves.retain(|path| read_identity(path).is_ok_and(|identity| identity.identifier == Some(identifier)));
    waves
}

/// Compares the audio of the file at `path` with the checksum stored in it.
fn verify(path: &Path, identity: &WaveIdentity) -> Value {
    match (audio_checksum(path, identity), &identity.stored_checksum) {
        (Err(error), _) => json!({"state": "unreadable", "error": error}),
        (Ok(now), None) => json!({"state": "not sealed", "audio_sha256": now}),
        (Ok(now), Some(stored)) => json!({"state": if now == *stored { "unchanged" } else { "changed" }, "audio_sha256": now}),
    }
}

/// Answers GET /api/sprockets/asset: where the recording `uuid` is now, in the `folders` of the bins. With `check=1`
/// it also reads the audio of each copy and compares it with the stored checksum.
pub(super) fn asset(uuid_text: &str, check: bool, folders: &[PathBuf]) -> Result<Value, String> {
    let identifier = Uuid::parse_str(uuid_text.trim()).map_err(|_| "uuid is the identifier of a recording".to_string())?;
    let files: Vec<Value> = find(identifier, folders)
        .iter()
        .filter_map(|path| {
            let identity = read_identity(path).ok()?;
            let mut file = json!({"path": path.to_string_lossy(), "audio_sha256": identity.stored_checksum, "read_only": protection::is_read_only(path), "derived_from": identity.source.map(|source| source.to_string())});
            if check {
                file["check"] = verify(path, &identity);
            }
            Some(file)
        })
        .collect();
    Ok(json!({"uuid": identifier.to_string(), "files": files, "searched": folders.iter().map(|folder| folder.to_string_lossy()).collect::<Vec<_>>()}))
}

#[cfg(test)]
#[path = "identity_tests.rs"]
pub(super) mod tests;

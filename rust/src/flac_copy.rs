// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! A copy of a recording in FLAC (Free Lossless Audio Codec, RFC (Request for Comments) 9639): about half the size or less, and every sample the
//! same (WardBeckSystems/WBSps.ca-Site-building-tools#143). derive.rs calls it. The recording is only read.
//!
//! - A FLAC file has at most 8 channels. A recording with more tracks becomes a set: `<name> tracks 1-8.flac` …
//! - Each file has a UUID (Universally Unique Identifier) of its own and that of the recording, in its comments, with the names that
//!   the iXML chunk of a WAVE file uses: `FILE_UID`, `PARENT_UID`, `PARENT_FILENAME`, `RECIPE`, `AUDIO_SHA256`.
//! - `AUDIO_SHA256` is the checksum of the decoded samples, laid out as in a WAVE file. So a copy that has every track has the
//!   checksum of its recording, whatever the container.
//! - Before a copy is given it is decoded again from the disk, with another library than the one that made it, and compared.
//!   A copy that is not the same is removed.
//! - It is read-only as a recording is.
//!
//! Why these libraries: the Tap has no FLAC encoder. flac-codec (MIT or Apache-2.0) is Rust only and writes as it goes, so a
//! long recording is not held in memory. The decoder is that of symphonia, which the players of the Tap have already.

use super::broadcast_wave::{new_file, Closed};
use super::identity::{checksum_text, new_identifier, WaveDetails, WaveIdentity, CHECKSUM_ELEMENT, CHECKSUM_LENGTH, IDENTIFIER_ELEMENT, RECIPE_ELEMENT, SOURCE_ELEMENT};
use super::protection::make_read_only;
use flac_codec::byteorder::LittleEndian;
use flac_codec::encode::{FlacByteWriter, Options};
use flac_codec::metadata::{block, VorbisComment};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use symphonia_bundle_flac::{FlacDecoder, FlacReader};
use symphonia_core::audio::{AudioBuffer, AudioBufferRef, Signal};
use symphonia_core::codecs::Decoder;
use symphonia_core::errors::Error;
use symphonia_core::formats::FormatReader;
use symphonia_core::io::MediaSourceStream;
use uuid::Uuid;

/// The most channels in a FLAC file.
const MOST_CHANNELS: usize = 8;
/// The number of frames that are read at one time. A frame is one sample of every track.
const FRAMES_AT_ONCE: u64 = 1 << 14;
/// The checksum is one of the first comments, so its place is in this many bytes from the start of the file.
const COMMENT_SEARCH: u64 = 1 << 16;
/// The comments that iXML has no name for: the checksum of the recording, its capture context, and the tracks.
const SOURCE_CHECKSUM: &str = "PARENT_AUDIO_SHA256";
const CONTEXT: &str = "WARD_BECK_CONTEXT";
const TRACK_NAME: &str = "TRACK_NAME";

/// The recording that is copied. Its audio has been compared with `checksum`.
pub(super) struct Recording<'source> {
    pub path: &'source Path,
    pub identifier: Uuid,
    pub checksum: &'source str,
    pub details: &'source WaveDetails,
    pub sample_rate: u32,
    pub bit_depth: u16,
    pub channel_count: usize,
}

/// One new file, and what was done to make it.
pub(super) struct Copy {
    pub recipe: Value,
    pub identifier: Uuid,
    pub path: PathBuf,
    pub closed: Closed,
}

/// A file of the set while it is written.
struct Part {
    tracks: Range<usize>,
    recipe: Value,
    identifier: Uuid,
    path: PathBuf,
    file: BufWriter<File>,
    checksum: Sha256,
}

/// Makes the copy. When something fails, no new file stays.
pub(super) fn copy(recording: &Recording, keeps_context: bool) -> Result<Vec<Copy>, String> {
    let mut made = Vec::new();
    let done = copy_into(recording, keeps_context, &mut made);
    done.map_err(|error| {
        // This removes only the files that were made here.
        for path in &made {
            let _ = std::fs::remove_file(path);
        }
        format!("could not make a FLAC copy of {}: {error}", recording.path.display())
    })
}

/// Does the work of `copy`. `made` gets the path of each file as soon as it exists.
fn copy_into(recording: &Recording, keeps_context: bool, made: &mut Vec<PathBuf>) -> Result<Vec<Copy>, String> {
    let tell = |error: std::io::Error| error.to_string();
    let mut parts = Vec::new();
    for first in (0..recording.channel_count).step_by(MOST_CHANNELS) {
        let part = Part::create(recording, first..(first + MOST_CHANNELS).min(recording.channel_count), keeps_context).map_err(tell)?;
        made.push(part.path.clone());
        parts.push(part);
    }
    encode(recording, keeps_context, &mut parts)?;
    parts.into_iter().map(|part| part.finish(recording)).collect()
}

impl Part {
    /// Makes the empty file for the tracks `tracks` (from 0).
    fn create(recording: &Recording, tracks: Range<usize>, keeps_context: bool) -> std::io::Result<Part> {
        let stem = recording.path.file_stem().unwrap_or_default().to_string_lossy();
        let is_whole = tracks.len() == recording.channel_count;
        let name = if is_whole { format!("{stem}.flac") } else { format!("{stem} tracks {}-{}.flac", tracks.start + 1, tracks.end) };
        let (file, path) = new_file(&recording.path.with_file_name(name))?;
        let recipe = json!({"make": "flac", "first_track": tracks.start + 1, "last_track": tracks.end, "context": keeps_context});
        Ok(Part { tracks, recipe, identifier: new_identifier(super::timecode::wall()), path, file: BufWriter::with_capacity(1 << 20, file), checksum: Sha256::new() })
    }

    /// Gives the comments of the file. The checksum is the first, and is spaces until the audio is written.
    fn comments(&self, recording: &Recording, keeps_context: bool) -> VorbisComment {
        let details = recording.details;
        let mut comments = VorbisComment::default();
        let mut add = |name: &str, text: &str| comments.insert(name, text);
        add(CHECKSUM_ELEMENT, &" ".repeat(CHECKSUM_LENGTH));
        add(IDENTIFIER_ELEMENT, &self.identifier.to_string());
        add(SOURCE_ELEMENT, &recording.identifier.to_string());
        add("PARENT_FILENAME", &recording.path.file_name().unwrap_or_default().to_string_lossy());
        add(SOURCE_CHECKSUM, recording.checksum);
        add(RECIPE_ELEMENT, &self.recipe.to_string());
        // The names that ffmpeg gives to these two fields of the bext chunk.
        add("DATE", &details.date);
        add("TIME_REFERENCE", &details.samples_of_day.to_string());
        for track in self.tracks.clone() {
            add(TRACK_NAME, details.track_names.get(track).map_or("", String::as_str));
        }
        if self.tracks.len() > 2 {
            // No speaker positions: these are tracks (RFC 9639, section 8.6.2).
            add("WAVEFORMATEXTENSIBLE_CHANNEL_MASK", "0x0");
        }
        if keeps_context && !details.context.is_empty() {
            add(CONTEXT, &details.context);
        }
        comments
    }

    /// Writes the checksum in its place, compares the file with it, and makes it read-only.
    fn finish(mut self, recording: &Recording) -> Result<Copy, String> {
        let tell = |error: std::io::Error| error.to_string();
        let checksum = checksum_text(self.checksum);
        self.file.flush().map_err(tell)?;
        let place = [CHECKSUM_ELEMENT.as_bytes(), b"=", &[b' '; CHECKSUM_LENGTH]].concat();
        let mut start = Vec::new();
        File::open(&self.path).map_err(tell)?.take(COMMENT_SEARCH).read_to_end(&mut start).map_err(tell)?;
        let found = start.windows(place.len()).position(|window| window == place).ok_or("the place of the checksum is not in the file")?;
        self.file.seek(SeekFrom::Start((found + place.len() - CHECKSUM_LENGTH) as u64)).map_err(tell)?;
        self.file.write_all(checksum.as_bytes()).map_err(tell)?;
        self.file.flush().map_err(tell)?;
        let is_whole = self.tracks.len() == recording.channel_count;
        if checksum_of(&self.path)? != checksum || (is_whole && checksum != recording.checksum) {
            return Err(format!("{}: its samples are not those of the recording", self.path.display()));
        }
        let closed = Closed { checksum, not_read_only: make_read_only(self.file.get_ref()).err() };
        Ok(Copy { recipe: self.recipe, identifier: self.identifier, path: self.path, closed })
    }
}

/// Reads the recording once and writes its tracks to the files of the set.
fn encode(recording: &Recording, keeps_context: bool, parts: &mut [Part]) -> Result<(), String> {
    let tell = |error: std::io::Error| error.to_string();
    let sample_size = usize::from(recording.bit_depth / 8);
    let frame_size = recording.channel_count * sample_size;
    let length = recording.details.audio_length();
    let mut writers = Vec::new();
    for part in parts {
        let comments = part.comments(recording, keeps_context);
        let Part { tracks, file, checksum, .. } = part;
        let part_length = length / frame_size as u64 * (tracks.len() * sample_size) as u64;
        let writer = FlacByteWriter::endian(file, LittleEndian, Options::default().comment(comments), recording.sample_rate, u32::from(recording.bit_depth), tracks.len() as u8, Some(part_length));
        writers.push((tracks.start * sample_size..tracks.end * sample_size, checksum, writer.map_err(|error| error.to_string())?));
    }
    let mut source = File::open(recording.path).map_err(tell)?;
    source.seek(SeekFrom::Start(recording.details.audio_start())).map_err(tell)?;
    let mut source = BufReader::new(source).take(length);
    let (mut block, mut audio) = (Vec::new(), Vec::new());
    loop {
        block.clear();
        source.by_ref().take(FRAMES_AT_ONCE * frame_size as u64).read_to_end(&mut block).map_err(tell)?;
        if block.is_empty() {
            break;
        }
        for (place, checksum, writer) in &mut writers {
            audio.clear();
            block.chunks_exact(frame_size).for_each(|frame| audio.extend_from_slice(&frame[place.clone()]));
            checksum.update(&audio);
            writer.write_all(&audio).map_err(tell)?;
        }
    }
    writers.into_iter().try_for_each(|(_, _, writer)| writer.finalize().map_err(|error| error.to_string()))
}

/// Tells whether the file at `path` starts as a FLAC file does.
pub(super) fn is_flac(path: &Path) -> bool {
    let mut form = [0u8; 4];
    File::open(path).and_then(|mut file| file.read_exact(&mut form)).is_ok() && &form == b"fLaC"
}

/// Reads the comments of the FLAC file at `path`.
fn comments_of(path: &Path) -> Result<VorbisComment, String> {
    let comments = block::<_, VorbisComment>(path).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(comments.unwrap_or_default())
}

/// Reads the identity of the FLAC file at `path`.
pub(super) fn read_identity(path: &Path) -> Result<WaveIdentity, String> {
    let comments = comments_of(path)?;
    let identifier_in = |name: &str| comments.get(name).and_then(|text| Uuid::parse_str(text).ok());
    let stored_checksum = comments.get(CHECKSUM_ELEMENT).map(|text| text.trim().to_ascii_lowercase()).filter(|text| text.len() == CHECKSUM_LENGTH);
    Ok(WaveIdentity::of_flac(identifier_in(IDENTIFIER_ELEMENT), stored_checksum, identifier_in(SOURCE_ELEMENT)))
}

/// Gives the elements of the capture context in the FLAC file at `path`. Empty: none.
pub(super) fn context_of(path: &Path) -> Result<String, String> {
    Ok(comments_of(path)?.get(CONTEXT).unwrap_or_default().to_string())
}

/// Decodes the FLAC file at `path` and gives the checksum of its samples, laid out as in a WAVE file.
pub(super) fn checksum_of(path: &Path) -> Result<String, String> {
    let tell = |error: Error| format!("{}: {error}", path.display());
    let file = File::open(path).map_err(|error| tell(error.into()))?;
    let mut reader = FlacReader::try_new(MediaSourceStream::new(Box::new(file), Default::default()), &Default::default()).map_err(tell)?;
    let parameters = reader.default_track().map(|track| track.codec_params.clone()).ok_or_else(|| format!("{}: no audio in the file", path.display()))?;
    let sample_size = parameters.bits_per_sample.unwrap_or(0).div_ceil(8).clamp(1, 4) as usize;
    let mut decoder = FlacDecoder::try_new(&parameters, &Default::default()).map_err(tell)?;
    let (mut checksum, mut bytes) = (Sha256::new(), Vec::new());
    loop {
        let packet = match reader.next_packet() {
            Err(Error::IoError(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(checksum_text(checksum)),
            packet => packet.map_err(tell)?,
        };
        let AudioBufferRef::S32(audio) = decoder.decode(&packet).map_err(tell)? else { return Err(format!("{}: unknown samples", path.display())) };
        lay_out(&audio, sample_size, &mut bytes);
        checksum.update(&bytes);
    }
}

/// Puts `audio` in `bytes` as a WAVE file has it. The decoder gives each sample at the top of 32 bits.
fn lay_out(audio: &AudioBuffer<i32>, sample_size: usize, bytes: &mut Vec<u8>) {
    let channels = audio.planes();
    bytes.clear();
    for frame in 0..audio.frames() {
        for channel in channels.planes() {
            bytes.extend_from_slice(&channel[frame].to_le_bytes()[4 - sample_size..]);
        }
    }
}

#[cfg(test)]
#[path = "flac_copy_tests.rs"]
mod tests;

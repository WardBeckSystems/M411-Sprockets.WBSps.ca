// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! A change of audio is a new file: an export with a recipe (a part, a gain, fades), or a repaired copy of a take that was
//! cut short (WardBeckSystems/WBSps.ca-Site-building-tools#138). The recording it is made from is only read.
//!
//! ```text
//! POST /api/sprockets/asset   {uuid, make: "export", first_sample?, end_sample?, gain_db?, fade_in_samples?, fade_out_samples?}
//!                             {uuid, make: "repair"}
//!                             {uuid, make: "flac", context?: true}
//! ```
//!
//! - The new file stands beside its source: `<name> export.wav`, `<name> repair.wav`, with a number when that name is
//!   taken. It has a UUID (Universally Unique Identifier) and a checksum of its own, and is read-only as a capture is.
//! - It names its source by the UUID, in the iXML chunk (`HISTORY` / `PARENT_UID`) and in its sidecar (`derived_from`),
//!   with the recipe. Its timecode is that of its first sample.
//! - An export reads only a finished source whose audio still has its checksum. Else the link would lie.
//! - A repair is the same take, so it has the capture context of its source. An export has not: it can go to other
//!   people, and the names in the context were declared for the recording. Its link leads to the source.
//! - A repair takes all the audio that is in the file, to its end: the sizes in the header of a file that a crash cut
//!   short are up to one second old. The broken file stays as it is.
//!
//! - A FLAC (Free Lossless Audio Codec) copy has the same samples (flac_copy.rs). It can go to other people too, so it has
//!   the capture context only when the request says `context: true`.
//!
//! The rules for metadata in files and beside them are in docs/METADATA-IN-FILES.md of the Audio Tap.
//!
//! Why a separate file: this work runs on the thread of the request, away from the audio thread and the writer thread.

use super::broadcast_wave::{header_of, Closed, Origin, Told, WaveWriter};
use super::flac_copy::{self, Recording};
use super::identity::{checksum_of, find, new_identifier, read_details, WaveDetails};
use super::timecode::{timecode_label, RECORD_FRAME_RATE};
use super::{mix_follow, RATE};
use serde_json::{json, Map, Value};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;
use uuid::Uuid;

/// The bytes in one 24-bit sample, and the largest of them.
const SAMPLE_SIZE: usize = 3;
const FULL_SCALE: f64 = 8_388_607.0;
/// The number of frames that are read at one time.
const FRAMES_AT_ONCE: u64 = 1 << 14;
/// The range of the gain of an export, in decibels.
const GAIN_RANGE: std::ops::RangeInclusive<f64> = -120.0..=40.0;
/// A file with no checksum that changed in this time is still being written. Why: the writer thread corrects the header
/// each second, on this machine or on another one that records to the same folder.
const STILL_WRITTEN: Duration = Duration::from_secs(10);

/// What an export does to the audio. A frame is one sample of every track.
#[derive(Debug, PartialEq)]
struct Recipe {
    first_frame: u64,
    end_frame: u64,
    gain_decibels: f64,
    fade_in_frames: u64,
    fade_out_frames: u64,
}

impl Recipe {
    /// Reads the recipe in `request` for a source of `frame_count` frames. What is not given changes nothing.
    fn read(request: &Map<String, Value>, frame_count: u64) -> Result<Recipe, String> {
        const KEYS: [&str; 7] = ["uuid", "make", "first_sample", "end_sample", "gain_db", "fade_in_samples", "fade_out_samples"];
        if let Some(key) = request.keys().find(|key| !KEYS.contains(&key.as_str())) {
            return Err(format!("{key}: an export has {}", KEYS.join(", ")));
        }
        let samples = |key: &str, otherwise: u64| request.get(key).map_or(Ok(otherwise), |value| value.as_u64().ok_or(format!("{key} is a number of samples")));
        let recipe = Recipe {
            first_frame: samples("first_sample", 0)?,
            end_frame: samples("end_sample", frame_count)?,
            gain_decibels: request.get("gain_db").map_or(Some(0.0), Value::as_f64).filter(|gain| GAIN_RANGE.contains(gain)).ok_or(format!("gain_db is {} … {}", GAIN_RANGE.start(), GAIN_RANGE.end()))?,
            fade_in_frames: samples("fade_in_samples", 0)?,
            fade_out_frames: samples("fade_out_samples", 0)?,
        };
        if recipe.first_frame >= recipe.end_frame || recipe.end_frame > frame_count {
            return Err(format!("first_sample … end_sample is a part of 0 … {frame_count}"));
        }
        if recipe.fade_in_frames.checked_add(recipe.fade_out_frames).is_none_or(|fades| fades > recipe.end_frame - recipe.first_frame) {
            return Err("the fades are longer than the part".into());
        }
        Ok(recipe)
    }

    fn json(&self) -> Value {
        json!({"make": "export", "first_sample": self.first_frame, "end_sample": self.end_frame, "gain_db": self.gain_decibels, "fade_in_samples": self.fade_in_frames, "fade_out_samples": self.fade_out_frames})
    }

    /// Gives what frame `frame` of the part is multiplied by: the gain and the fades (straight lines from and to silence).
    fn factor(&self, frame: u64) -> f64 {
        let from_end = self.end_frame - self.first_frame - 1 - frame;
        let fade = |position: u64, length: u64| if position < length { position as f64 / length as f64 } else { 1.0 };
        10f64.powf(self.gain_decibels / 20.0) * fade(frame, self.fade_in_frames) * fade(from_end, self.fade_out_frames)
    }

    /// Applies the recipe to `audio`, whole frames of which the first is frame `first` of the part. Gives the number of
    /// samples that were too loud and are held at full scale.
    fn apply(&self, audio: &mut [u8], first: u64, frame_size: usize) -> u64 {
        let mut clipped = 0;
        for (frame, frame_bytes) in (first..).zip(audio.chunks_exact_mut(frame_size)) {
            let factor = self.factor(frame);
            for sample in frame_bytes.chunks_exact_mut(SAMPLE_SIZE) {
                let value = f64::from(i32::from_le_bytes([0, sample[0], sample[1], sample[2]]) >> 8) * factor;
                clipped += u64::from(value.round() > FULL_SCALE || value.round() < -FULL_SCALE - 1.0);
                sample.copy_from_slice(&(value.round().clamp(-FULL_SCALE - 1.0, FULL_SCALE) as i32).to_le_bytes()[..SAMPLE_SIZE]);
            }
        }
        clipped
    }
}

/// A recording that a new file is made from.
struct Source {
    path: PathBuf,
    identifier: Uuid,
    details: WaveDetails,
    channel_count: u16,
    sample_rate: u32,
    bit_depth: u16,
}

impl Source {
    /// Reads the headers of the file at `path`. An export and a repair take only the format that SPROCKETS writes. A FLAC
    /// copy takes 16 bits and other sample rates too, because it changes no sample.
    fn read(identifier: Uuid, path: PathBuf, takes_all: bool) -> Result<Source, String> {
        let mut details = read_details(&path)?;
        let field = |at: usize| details.format.get(at..at + 2).map_or(0, |bytes| u16::from_le_bytes([bytes[0], bytes[1]]));
        let sample_rate = details.format.get(4..8).map_or(0, |bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]));
        let (channel_count, bit_depth) = (field(2), field(14));
        let whole = (1..=super::MOST_TRACKS).contains(&usize::from(channel_count)) && details.frame_size == u64::from(channel_count) * u64::from(bit_depth / 8);
        let known = if takes_all { matches!(bit_depth, 16 | 24) } else { bit_depth == 24 && sample_rate == RATE };
        if !matches!(field(0), 1 | 0xFFFE) || !known || !whole {
            let wanted = if takes_all { "16-bit or 24-bit PCM (Pulse-Code Modulation)".into() } else { format!("24-bit PCM (Pulse-Code Modulation) at {RATE} Hz") };
            return Err(format!("{}: not {wanted}", path.display()));
        }
        // The new header has a track for each name, so a file whose list of names has another length would get wrong audio.
        details.track_names.resize(usize::from(channel_count), String::new());
        Ok(Source { path, identifier, details, channel_count, sample_rate, bit_depth })
    }

    /// Checks that the file is finished and that its audio still has its checksum.
    fn check_unchanged(&self) -> Result<(), String> {
        let stored = self.details.identity.stored_checksum.as_ref().ok_or_else(|| format!("{}: not finished; make \"repair\" gives a finished copy of a take that was cut short", self.path.display()))?;
        if *stored == checksum_of(&self.path, self.details.audio_start(), self.details.audio_length())? {
            Ok(())
        } else {
            Err(format!("{}: its audio or its header has changed since it was recorded", self.path.display()))
        }
    }

    /// Gives the number of bytes of audio that a repaired copy takes.
    fn repairable_length(&self) -> Result<u64, String> {
        let length = self.details.bytes_to_end - self.details.bytes_to_end % self.details.frame_size;
        if length == 0 {
            return Err(format!("{}: no audio in the file", self.path.display()));
        }
        let Some(stored) = &self.details.identity.stored_checksum else {
            let modified = std::fs::metadata(&self.path).and_then(|metadata| metadata.modified()).map_err(|error| format!("{}: {error}", self.path.display()))?;
            // A time in the future gives an error: the clock of a network drive that is ahead.
            return if modified.elapsed().is_ok_and(|age| age >= STILL_WRITTEN) { Ok(length) } else { Err(format!("{}: still being written; wait {} s after the last change", self.path.display(), STILL_WRITTEN.as_secs())) };
        };
        // A finished file with a damaged header: the checksum tells whether this is all of its audio.
        if *stored == checksum_of(&self.path, self.details.audio_start(), length)? {
            Ok(length)
        } else {
            Err(format!("{}: its audio does not have its checksum, and a repair would hide that", self.path.display()))
        }
    }

    /// Makes the new file: `length` bytes of audio from byte `start` of the audio, each block through `change`.
    fn copy(&self, recipe: &Value, start: u64, length: u64, change: impl FnMut(&mut [u8], u64)) -> Result<(Uuid, PathBuf, Closed), String> {
        let samples_of_day = self.details.samples_of_day + start / self.details.frame_size;
        let identifier = new_identifier(super::timecode::wall());
        let context = if recipe["make"] == json!("repair") { self.details.context.clone() } else { String::new() };
        let origin = Origin { identifier: self.identifier, file_name: name_of(&self.path), recipe: recipe.to_string(), context };
        let header = header_of(&self.details.track_names, samples_of_day, &self.details.date, &timecode_label(samples_of_day, RECORD_FRAME_RATE), RECORD_FRAME_RATE, &identifier, Told::Derived(&origin));
        let stem = self.path.file_stem().unwrap_or_default().to_string_lossy();
        let wanted = self.path.with_file_name(format!("{stem} {}.wav", recipe["make"].as_str().unwrap_or_default()));
        let mut file = WaveWriter::create(&wanted, &header).map_err(|error| format!("could not make {}: {error}", wanted.display()))?;
        let path = file.path.clone();
        let done = self.copy_audio(&mut file, start, length, change).and_then(|()| file.close());
        done.map(|closed| (identifier, path.clone(), closed)).map_err(|error| {
            // Half of a new file is of no use. This removes only the file that was made here.
            let _ = std::fs::remove_file(&path);
            format!("could not make {}: {error}", path.display())
        })
    }

    fn copy_audio(&self, file: &mut WaveWriter, start: u64, length: u64, mut change: impl FnMut(&mut [u8], u64)) -> std::io::Result<()> {
        let mut source = File::open(&self.path)?;
        source.seek(SeekFrom::Start(self.details.audio_start() + start))?;
        let block_size = FRAMES_AT_ONCE * self.details.frame_size;
        let (mut done, mut block) = (0, vec![0u8; block_size as usize]);
        while done < length {
            let audio = &mut block[..block_size.min(length - done) as usize];
            source.read_exact(audio)?;
            change(audio, done / self.details.frame_size);
            file.write(audio)?;
            done += audio.len() as u64;
        }
        Ok(())
    }
}

/// Gives the name of the file at `path`.
fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// A new file: what was done, its identifier, its path and how it closed.
type Made = (Value, (Uuid, PathBuf, Closed));

/// Makes the export of the first finished copy whose audio has not changed.
fn export(request: &Map<String, Value>, sources: Vec<Source>) -> Result<Value, String> {
    let source = first_good(sources, Source::check_unchanged)?.0;
    let frame_size = source.details.frame_size;
    let recipe = Recipe::read(request, source.details.audio_length() / frame_size)?;
    let mut clipped = 0;
    let (start, length) = (recipe.first_frame * frame_size, (recipe.end_frame - recipe.first_frame) * frame_size);
    let made = source.copy(&recipe.json(), start, length, |audio, first| clipped += recipe.apply(audio, first, frame_size as usize))?;
    let mut reply = tell_made(&source, (recipe.json(), made));
    reply["clipped_samples"] = json!(clipped);
    Ok(reply)
}

/// Makes the repaired copy of the first file that can be repaired. When one copy is whole there is nothing to repair.
fn repair(sources: Vec<Source>) -> Result<Value, String> {
    if let Some(whole) = sources.iter().find(|source| source.check_unchanged().is_ok()) {
        return Err(format!("{}: finished and unchanged, there is nothing to repair", whole.path.display()));
    }
    let (source, length) = first_good(sources, Source::repairable_length)?;
    let recipe = json!({"make": "repair", "samples": length / source.details.frame_size, "samples_in_header": source.details.audio_length() / source.details.frame_size});
    let made = source.copy(&recipe, 0, length, |_, _| {})?;
    let mut reply = tell_made(&source, (recipe, made));
    reply["clipped_samples"] = json!(0);
    Ok(reply)
}

/// Makes the FLAC copy of the first finished copy whose audio has not changed: one file for each eight tracks.
fn flac(request: &Map<String, Value>, sources: Vec<Source>) -> Result<Value, String> {
    if let Some(key) = request.keys().find(|key| !["uuid", "make", "context"].contains(&key.as_str())) {
        return Err(format!("{key}: a FLAC copy has uuid, make, context; an export can change the audio first"));
    }
    let keeps_context = request.get("context").map_or(Some(false), Value::as_bool).ok_or("context is true or false")?;
    let source = first_good(sources, Source::check_unchanged)?.0;
    let recording = Recording {
        path: &source.path,
        identifier: source.identifier,
        checksum: source.details.identity.stored_checksum.as_deref().unwrap_or_default(),
        details: &source.details,
        sample_rate: source.sample_rate,
        bit_depth: source.bit_depth,
        channel_count: usize::from(source.channel_count),
    };
    let copies = flac_copy::copy(&recording, keeps_context)?;
    let files: Vec<Value> = copies.into_iter().map(|copy| tell_made(&source, (copy.recipe, (copy.identifier, copy.path, copy.closed)))).collect();
    Ok(json!({"files": files}))
}

/// Writes the sidecar of a new file, tells the log, and gives the answer for it.
fn tell_made(source: &Source, (recipe, (made, path, closed)): Made) -> Value {
    let derived_from = json!({"uuid": source.identifier.to_string(), "audio_sha256": source.details.identity.stored_checksum, "file": name_of(&source.path), "recipe": recipe});
    let asset = json!({"uuid": made.to_string(), "audio_sha256": closed.checksum});
    mix_follow::write_sidecar(&path, &json!({"schema": "wbs-sprockets-derived/1", "file": name_of(&path), "asset": asset, "derived_from": derived_from}));
    wbs_log::information("sprockets", &format!("{}: {} from {}", recipe["make"].as_str().unwrap_or_default(), path.display(), source.path.display()));
    if let Some(reason) = &closed.not_read_only {
        wbs_log::warn("sprockets", &format!("{} {}: {reason}", super::protection::NOT_READ_ONLY, path.display()));
    }
    json!({
        "uuid": made.to_string(), "path": path.to_string_lossy(), "audio_sha256": closed.checksum,
        "read_only": closed.not_read_only.is_none(), "not_read_only": closed.not_read_only, "derived_from": derived_from,
    })
}

/// Gives the first source that passes `check`, with what the check gave. None passes: the reason of the first.
fn first_good<Good>(sources: Vec<Source>, check: impl Fn(&Source) -> Result<Good, String>) -> Result<(Source, Good), String> {
    let mut reason = None;
    for source in sources {
        match check(&source) {
            Ok(good) => return Ok((source, good)),
            Err(error) => reason = reason.or(Some(error)),
        }
    }
    Err(reason.unwrap_or_else(|| "no file".into()))
}

/// Answers POST /api/sprockets/asset: makes a new file from the recording `uuid`, looked for in `folders`.
pub(super) fn make(request: &Map<String, Value>, folders: &[PathBuf]) -> Result<Value, String> {
    let text = |key: &str| request.get(key).and_then(Value::as_str).unwrap_or_default().trim();
    let identifier = Uuid::parse_str(text("uuid")).map_err(|_| "uuid is the identifier of a recording".to_string())?;
    let work = text("make");
    if !["export", "repair", "flac"].contains(&work) {
        return Err("make is \"export\", \"repair\" or \"flac\"".into());
    }
    let paths = find(identifier, folders);
    if paths.is_empty() {
        return Err(format!("{identifier}: no such recording in the folders of the bin"));
    }
    let sources = paths.into_iter().map(|path| Source::read(identifier, path, work == "flac")).collect::<Vec<_>>();
    // One copy in another format does not stop the others.
    let first_error = sources.iter().find_map(|source| source.as_ref().err().cloned());
    let sources: Vec<Source> = sources.into_iter().flatten().collect();
    if sources.is_empty() {
        return Err(first_error.unwrap_or_default());
    }
    match work {
        "export" => export(request, sources),
        "repair" => repair(sources),
        _ => flac(request, sources),
    }
}

#[cfg(test)]
#[path = "derive_tests.rs"]
mod tests;

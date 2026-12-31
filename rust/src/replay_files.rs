// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The recordings of a day as REPLAY reads them (XTM (Ward-Beck XTM console) #430): the list, the files of one
//! recording joined into one run of samples, and the reading of their 24-bit audio.
//!
//! - A capture cuts a file every 10 minutes, and each file has one more second, which the next file has too. Here the
//!   files of one capture are one recording. They join by the sample at which each file starts: the next file takes
//!   over at its first sample, so the second that two files share is read one time and no overlap is heard.
//! - The start of a file is in its sidecar (`start.sample_since_unix_epoch`). A file with no sidecar has the date and
//!   the samples since midnight of its bext chunk (EBU (European Broadcasting Union) Tech 3285); it joins only with
//!   files that have no sidecar either, because that clock is the local one.
//! - The sidecar names the strip and the side of each track (record_strips.rs), its flow, its channel and its GAIN.
//! - Refused, each with its reason: a FLAC copy, a file that is not 48 kilohertz and 24 bit, and a file that is still
//!   open (no checksum in it yet: a capture writes it).
//!
//! Nothing here writes to a file, and nothing here runs on an audio thread: the reader works for a thread that reads
//! the disk ahead.
//!
//! Why a separate file: the list and the joining are tested here with real files and no thread.

// The reader has no user outside the tests until the player of the recordings is built: the list is in use already.
#![cfg_attr(not(test), allow(dead_code))]

use super::identity::{read_details, WaveDetails};
use super::{DAY, OVERLAP, RATE, RATE_SAMPLES};
use serde_json::{json, Value};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// The bytes of one sample of one track: 24 bit.
const SAMPLE_BYTES: u64 = 3;
/// The value of the largest 24-bit sample plus one: a sample divided by it is −1 … 1.
const FULL_SCALE: f32 = 8_388_608.0;
/// The most frames read from the disk in one call.
const MOST_FRAMES_A_READ: usize = 4800;

/// One track of a file, as its sidecar names it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct TrackFacts {
    /// The flow that the track recorded ("" when the sidecar does not say).
    pub flow: String,
    /// 0: the track is the mono sum (an average) of all channels of the flow. n: channel n.
    pub channel: usize,
    /// The GAIN that is in the recording, decibels.
    pub gain_decibels: f64,
    /// The FADERS strip that the track recorded, and its side (1: mono or left, 2: right). None: the sidecar names none.
    pub strip: Option<(usize, usize)>,
}

/// One file of a recording.
#[derive(Clone, Debug)]
pub(super) struct TakeFile {
    pub path: PathBuf,
    pub identifier: Option<Uuid>,
    /// The sample at which the file starts: since 1970 with a sidecar, else on the local clock of its bext chunk.
    pub start_sample: u64,
    pub has_sidecar: bool,
    /// The samples of each track in the file.
    pub frames: u64,
    /// The tracks in the file, and what the sidecar says of each (empty with no sidecar).
    pub track_count: usize,
    pub tracks: Vec<TrackFacts>,
    /// The date of the bext chunk (the local day of the first sample), and its samples since midnight.
    pub date: String,
    pub samples_of_day: u64,
    audio_start: u64,
    frame_size: u64,
}

/// Gives the days from 1970-01-01 to the date `text` (`2026-12-30`), or None when it is no date.
fn days_since_1970(text: &str) -> Option<u64> {
    let mut parts = text.split('-').map(|part| part.parse::<i64>().ok());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || year < 1970 {
        return None;
    }
    // The count of days of a civil date: years start in March, so the leap day is the last of its year.
    let shifted_year = if month <= 2 { year - 1 } else { year };
    let era = shifted_year.div_euclid(400);
    let year_of_era = shifted_year.rem_euclid(400);
    let day_of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    u64::try_from(era * 146_097 + day_of_era - 719_468).ok()
}

/// Gives why the format chunk is not what REPLAY plays, or None when it is 48 kilohertz, 24 bit, not compressed.
fn format_trouble(format: &[u8]) -> Option<String> {
    let word = |at: usize| format.get(at..at + 2).map_or(0, |bytes| u16::from_le_bytes([bytes[0], bytes[1]]));
    let rate = format.get(4..8).map_or(0, |bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]));
    let (kind, bits) = (word(0), word(14));
    // 1: PCM (pulse code modulation). 0xFFFE: the extensible form of it, for many channels.
    if kind != 1 && kind != 0xFFFE {
        return Some("its audio is compressed".into());
    }
    (rate != RATE || bits != 24).then(|| format!("it is {rate} Hz, {bits} bit; REPLAY plays {RATE} Hz, 24 bit"))
}

/// Reads the tracks that the sidecar `sidecar` names, in the order of the file.
fn sidecar_tracks(sidecar: &Value) -> Vec<TrackFacts> {
    let listed = sidecar["tracks"].as_array().map(Vec::as_slice).unwrap_or_default();
    listed
        .iter()
        .map(|track| TrackFacts {
            flow: track["flow"].as_str().unwrap_or_default().to_string(),
            channel: track["channel"].as_u64().unwrap_or(0) as usize,
            gain_decibels: track["gain_db"].as_f64().unwrap_or(0.0),
            strip: track["strip"].as_u64().filter(|strip| *strip > 0).map(|strip| (strip as usize, track["side"].as_u64().unwrap_or(1).clamp(1, 2) as usize)),
        })
        .collect()
}

/// Reads the sidecar of the file at `path` (`<name>.wav.json`). None: there is none, or it is not JSON (JavaScript Object Notation).
fn read_sidecar(path: &Path) -> Option<Value> {
    let mut name = path.as_os_str().to_owned();
    name.push(".json");
    serde_json::from_str(&std::fs::read_to_string(PathBuf::from(name)).ok()?).ok()
}

/// Reads the file at `path` as a file of a recording, or gives why REPLAY cannot play it.
pub(super) fn read_file(path: &Path) -> Result<TakeFile, String> {
    let details: WaveDetails = read_details(path)?;
    if let Some(trouble) = format_trouble(&details.format) {
        return Err(format!("{}: {trouble}", path.display()));
    }
    if details.identity.stored_checksum.is_none() {
        return Err(format!("{}: the file is open (a capture writes it), or it was never closed", path.display()));
    }
    let track_count = (details.frame_size / SAMPLE_BYTES) as usize;
    if track_count == 0 || details.frame_size % SAMPLE_BYTES != 0 {
        return Err(format!("{}: its frames are not 24-bit samples", path.display()));
    }
    let sidecar = read_sidecar(path).filter(|sidecar| sidecar["start"]["sample_since_unix_epoch"].is_u64());
    let local_start = days_since_1970(&details.date).unwrap_or(0) * DAY + details.samples_of_day;
    Ok(TakeFile {
        path: path.to_path_buf(),
        identifier: details.identity.identifier,
        start_sample: sidecar.as_ref().and_then(|sidecar| sidecar["start"]["sample_since_unix_epoch"].as_u64()).unwrap_or(local_start),
        has_sidecar: sidecar.is_some(),
        frames: details.audio_length() / details.frame_size,
        track_count,
        tracks: sidecar.as_ref().map(sidecar_tracks).filter(|tracks| tracks.len() == track_count).unwrap_or_default(),
        date: details.date.clone(),
        samples_of_day: details.samples_of_day,
        audio_start: details.audio_start(),
        frame_size: details.frame_size,
    })
}

/// The files of one capture, in the order of their first samples.
#[derive(Clone, Debug)]
pub(super) struct Recording {
    pub files: Vec<TakeFile>,
}

impl Recording {
    /// Gives the UUID (Universally Unique Identifier) of the recording: that of its first file.
    pub fn identifier(&self) -> Option<Uuid> {
        self.files[0].identifier
    }
    /// Gives the samples of each track from the first sample of the first file to the last sample that a file has.
    pub fn frames(&self) -> u64 {
        let end = self.files.iter().map(|file| file.start_sample + file.frames).max().unwrap_or(0);
        end - self.files[0].start_sample
    }
    /// Gives the tracks in each file.
    pub fn track_count(&self) -> usize {
        self.files[0].track_count
    }
    /// Gives the line of the recording in the list (GET /api/sprockets/replay). `start` is the time code of its first
    /// sample at the frame rate `frame_rate`.
    pub fn json(&self, frame_rate: &str) -> Value {
        let first = &self.files[0];
        json!({
            "uuid": self.identifier().map(|identifier| identifier.to_string()),
            "date": first.date,
            "start": super::timecode::timecode_label(first.samples_of_day, frame_rate),
            "seconds": self.frames() / RATE_SAMPLES,
            "tracks": self.track_count(),
            "files": self.files.len(),
            "strips": first.tracks.iter().filter_map(|track| track.strip.map(|(strip, _)| strip)).fold(Vec::new(), |mut strips: Vec<usize>, strip| {
                if !strips.contains(&strip) {
                    strips.push(strip);
                }
                strips
            }),
            "sidecar": first.has_sidecar,
        })
    }
}

/// Tells if `next` goes on where `before` ends: it starts inside `before` or at its end (never more than the overlap
/// of a cut before the end), on the same clock and with the same tracks.
fn continues(before: &TakeFile, next: &TakeFile) -> bool {
    let end = before.start_sample + before.frames;
    next.has_sidecar == before.has_sidecar && next.tracks == before.tracks && next.track_count == before.track_count && next.start_sample > before.start_sample && next.start_sample <= end && next.start_sample + OVERLAP >= end
}

/// Joins `files` into recordings: each file goes on the recording whose last file it continues, else it starts one.
pub(super) fn join(mut files: Vec<TakeFile>) -> Vec<Recording> {
    files.sort_by(|one, other| (one.has_sidecar, one.start_sample, &one.path).cmp(&(other.has_sidecar, other.start_sample, &other.path)));
    let mut recordings: Vec<Recording> = Vec::new();
    for file in files {
        match recordings.iter_mut().find(|recording| continues(&recording.files[recording.files.len() - 1], &file)) {
            Some(recording) => recording.files.push(file),
            None => recordings.push(Recording { files: vec![file] }),
        }
    }
    recordings
}

/// What the list of a day holds: the recordings, and the files that REPLAY refuses, each with its reason.
pub(super) struct Listed {
    pub recordings: Vec<Recording>,
    pub refused: Vec<String>,
}

/// Lists the recordings of the day `day` (`2026-12-30`) under `folders`: the WAVE files of the folder `<folder>/<day>`,
/// where a capture puts them. A FLAC copy there is not named: its recording is.
pub(super) fn list(folders: &[PathBuf], day: &str) -> Listed {
    let (mut files, mut refused) = (Vec::new(), Vec::new());
    if days_since_1970(day).is_none() {
        return Listed { recordings: Vec::new(), refused: vec![format!("day must be a date as 2026-12-30, not {day:?}")] };
    }
    for folder in folders {
        let Ok(entries) = std::fs::read_dir(folder.join(day)) else { continue };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("wav"))).collect();
        paths.sort();
        for path in paths {
            match read_file(&path) {
                Ok(file) => files.push(file),
                Err(reason) => refused.push(reason),
            }
        }
    }
    Listed { recordings: join(files), refused }
}

/// Reads the audio of a recording as one run of samples.
pub(super) struct Reader {
    recording: Recording,
    /// The file that is open now, by its place in the recording.
    open: Option<(usize, File)>,
    /// The bytes of one read. Why a field: a read allocates nothing after the first.
    bytes: Vec<u8>,
}

impl Reader {
    pub fn new(recording: Recording) -> Reader {
        let frame_size = recording.files[0].frame_size as usize;
        Reader { recording, open: None, bytes: vec![0; MOST_FRAMES_A_READ * frame_size] }
    }

    pub fn recording(&self) -> &Recording {
        &self.recording
    }

    /// Gives the file that has the sample `sample`: the last file that holds it. Why the last: the next file takes
    /// over at its first sample, so the shared second is read from one file only.
    fn file_at(&self, sample: u64) -> Option<usize> {
        self.recording.files.iter().rposition(|file| file.start_sample <= sample && sample < file.start_sample + file.frames)
    }

    /// Reads `frame_count` samples of the tracks `tracks` (0 is the first track of the files) from the sample `position`
    /// of the recording into `out`, one list for each track, cleared first. Past the end, and for a track that the files
    /// do not have, it gives silence. An error of the disk is given with the path.
    pub fn read(&mut self, position: u64, frame_count: usize, tracks: &[usize], out: &mut [Vec<f32>]) -> Result<(), String> {
        for samples in out.iter_mut() {
            samples.clear();
        }
        let (mut sample, mut left) = (self.recording.files[0].start_sample + position, frame_count);
        while left > 0 {
            let Some(place) = self.file_at(sample) else {
                // Past the last file (or in a hole, which a joined recording does not have): silence.
                out.iter_mut().for_each(|samples| samples.extend(std::iter::repeat_n(0.0, left)));
                return Ok(());
            };
            let file = &self.recording.files[place];
            // To the end of this file, or to the first sample of a later file that takes over before it.
            let takes_over = self.recording.files[place + 1..].iter().map(|next| next.start_sample).filter(|start| *start > sample).min();
            let until = takes_over.unwrap_or(u64::MAX).min(file.start_sample + file.frames);
            let frames = left.min((until - sample) as usize).min(MOST_FRAMES_A_READ);
            let (frame_size, offset) = (file.frame_size as usize, file.audio_start + (sample - file.start_sample) * file.frame_size);
            let path = file.path.clone();
            let fail = |error: std::io::Error| format!("{}: {error}", path.display());
            if self.open.as_ref().is_none_or(|(open_place, _)| *open_place != place) {
                self.open = Some((place, File::open(&path).map_err(fail)?));
            }
            let Some((_, handle)) = self.open.as_mut() else { return Err(format!("{}: not open", path.display())) };
            handle.seek(SeekFrom::Start(offset)).map_err(fail)?;
            let bytes = &mut self.bytes[..frames * frame_size];
            handle.read_exact(bytes).map_err(fail)?;
            for (samples, &track) in out.iter_mut().zip(tracks) {
                let at = track * SAMPLE_BYTES as usize;
                if at + SAMPLE_BYTES as usize > frame_size {
                    samples.extend(std::iter::repeat_n(0.0, frames));
                    continue;
                }
                samples.extend(bytes.chunks_exact(frame_size).map(|frame| sample_of([frame[at], frame[at + 1], frame[at + 2]])));
            }
            sample += frames as u64;
            left -= frames;
        }
        Ok(())
    }
}

/// Gives a 24-bit sample (the low byte first, two's complement) as −1 … 1.
fn sample_of(bytes: [u8; 3]) -> f32 {
    // The three bytes go to the top of 32 bits, and come down again with the sign.
    (i32::from_le_bytes([0, bytes[0], bytes[1], bytes[2]]) >> 8) as f32 / FULL_SCALE
}

#[cfg(test)]
#[path = "replay_files_tests.rs"]
mod tests;

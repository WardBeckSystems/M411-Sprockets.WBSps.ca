// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! SPROCKETS, the recorder and player of the XTM (Ward-Beck XTM console) (crate `wbs-sprockets`, `/api/sprockets`).
//!
//! Why: the user asked for it (user, 2026-12-04: "sprockets … this is the name of the recorder and player"; it was
//! first called the LAYBACK rack; user, 2026-12-04: "a time code locked wave recorder … records 10 minute chunks that
//! are time coded … a multi track that is based on the film layback amplifier … M410 transcription `amp` … record to a
//! folder in the disk based on the ntp time … an overlap of 1 second exactly in the 10 `min` … an in and out … take the
//! markings: the ARM, the Enable capture, and the inputs selection, and the time code as displayed"). The transcription
//! amplifier in the archive is the M411 (1969, mono; the M411S has two). Its GAIN is adjustable. Its SCRATCH filter is
//! selectable (−6 decibels at 6 kHz, −20 decibels at 10 kHz: here a third-order Butterworth low-pass at 5 kHz).
//!
//! - M411 ×8 at the start: a track. Its input (an MXL (Media eXchange Layer) flow, one channel of it or the mono sum), GAIN, the
//!   equaliser trims,
//!   SCRATCH and ARM.
//! - TRANSPORT: the time of day as UTC (Coordinated Universal Time) timecode (the clock of this machine, kept by
//!   NTP (Network Time Protocol); LOCK is lit while NTP is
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
//! GET  /api/sprockets/asset?uuid=<uuid>[&check=1]   where a recording is now, whatever its name (identity.rs)
//! POST /api/sprockets/asset   {uuid, make: "export" | "repair" | "flac", …}   a new file made from a recording (derive.rs)
//! GET  /api/sprockets/declaration   what an operator declared for the recordings (declaration.rs)
//! POST /api/sprockets/declaration   {room?, operator?, sources?: [{flow, channel?, microphone?, …}]}
//! GET  /api/sprockets/replay?day=2026-12-30   the recordings of a day that REPLAY can play, each capture as one
//!                        recording, and the files that it refuses with the reason (replay_files.rs)
//! POST /api/sprockets   {record_strips: true}   each FADERS strip with a source on its own armed tracks (record_strips.rs)
//! POST /api/sprockets   {av: true | false} (audio and video on one frame boundary, av_record.rs) ·
//!                       {track: {n: 1…, flow?, `ch`?: 0 (mono sum) | 1…, gain_db?: -20…20, lo_db?, hi_db?, gap_db?, scratch?, arm?}} ·
//!                       {tracks: 1…64} · {input: flow} · {film: {offset_perfs}} ·
//!                       {capture: true | false} · {in: "HH:MM:SS:FF" | ""} · {out: …} · {fps: "24"|"25"|"29.97"|"30"|"100"} ·
//!                       {folder: path} ("" = the default; the last few are kept as `recent`)
//! ```
//!
//! The `folders` of the status: where the bin can go. The folder now, the default, the recent ones, and a WBS (Ward-Beck
//! Systems) Sprockets folder on each mounted drive (/media/<user>/*, /run/media/<user>/*, /mnt/*, /Volumes/*).
//! The settings are kept in sprockets.json beside the log.
//!
//! This file holds the state, the status, the POST changes and the start. The other jobs are in their own files:
//! timecode.rs (timecode and the clock), dsp.rs (SCRATCH and the equaliser trims), broadcast_wave.rs (the Broadcast WAVE header and the
//! writer thread), engine.rs (the audio thread), input.rs (its inputs), outbox.rs (its way to the writer thread), identity.rs (the identifier and the checksum of a recording), long_wave.rs (a file above 4 gigabytes), protection.rs (a finished file is read-only), derive.rs (a change is a new file), flac_copy.rs (a FLAC (Free Lossless Audio Codec) copy), declaration.rs (what an operator declares), capture_context.rs (the context that each file carries), av_record.rs (the A/V record key), folders.rs (where the bin goes), store.rs (sprockets.json) and
//! plugin.rs (the Tap host). The Tap host uses this crate through `plug`.

mod av_record;
mod broadcast_wave;
mod catalogue;
mod capture_context;
mod declaration;
mod derive;
mod dsp;
mod engine;
mod flac_copy;
mod folders;
mod identity;
mod input;
mod long_wave;
mod mix_follow;
mod outbox;
mod plugin;
mod protection;
mod record_strips;
mod replay_files;
mod store;
mod timecode;
pub use broadcast_wave::{broadcast_wave_header, WaveHeader};
pub use identity::{audio_checksum, find, read_capture_context, read_identity, WaveIdentity};
pub use plugin::plug;
pub use timecode::{timecode_label, timecode_parse, RECORD_FRAME_RATE};

use broadcast_wave::writer;
use engine::worker;
use folders::{default_folder, drive_folders, folder_choices, set_folder};
use serde_json::{json, Map, Value};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::sync_channel;
use std::sync::{Mutex, OnceLock};
use store::{restore, save};
use wbs_rackio::lock;

/// The sample rate of the machine, in hertz.
pub const RATE: u32 = 48000;
/// RATE as u64, for sample counts.
const RATE_SAMPLES: u64 = RATE as u64;
/// The number of tracks at the start. The machine has 1 … MOST_TRACKS, with an M411 for each.
///
/// Why: the user asked for it (user, 2026-12-04: "as the tracks grow the number of `amps` and tracks grow").
pub const TRACKS: usize = 8;
/// The most tracks a machine has.
pub const MOST_TRACKS: usize = 64;
/// The length of a file: ten minutes of the day …
pub const CHUNK: u64 = 600 * RATE_SAMPLES;
/// … plus exactly one second into the next file. Why: the user asked for an overlap of exactly 1 second.
pub const OVERLAP: u64 = RATE_SAMPLES;
/// One day, in samples.
const DAY: u64 = 86400 * RATE_SAMPLES;
/// The most that a reader catches up in one pass (its ring holds `wbs_rackio::RING_SECONDS` seconds).
const MOST_CATCH_UP: usize = RATE as usize * 2;
/// The timecode rates. 100 is the default (user, 2026-12-06: "a TC for UTC for the speed this runs at. Default 100").
pub const FRAME_RATES: [&str; 5] = ["24", "25", "29.97", "30", "100"];
/// The MXL flow of the record head (the tracks after GAIN, the equaliser and SCRATCH).
pub const FLOW: &str = "wbs-sprockets";
/// The range of the `LO` and `HI` equaliser trims, ± decibels.
pub const TRIM_DECIBELS: f64 = 6.0;
/// The most GAP equaliser: 0 … +5.5 decibels. Its peak goes down from 20 kHz to 10 kHz as the gain goes up.
pub const GAP_DECIBELS: f64 = 5.5;

/// One track: the settings and the meters of one M411.
#[derive(Clone)]
struct Track {
    flow: String,
    label: String,
    /// 0: the mono sum of all channels. n: channel n.
    channel: usize,
    gain_decibels: f64,
    /// The equaliser trims, in decibels (user, 2026-12-04: "the `EQ` functions as trim pots": `LO EQ` / `HI EQ` / `GAP EQ`).
    low_decibels: f64,
    high_decibels: f64,
    gap_decibels: f64,
    scratch: bool,
    arm: bool,
    peak: f64,
    rms: f64,
    /// The peak of each channel of the input in the last block (linear).
    inputs: Vec<f64>,
    /// The FADERS strip that this track records (1 … 128), with `side` 1 (mono, or left) or 2 (right); 0: none
    /// (record_strips.rs). A flow, a channel or an input picked by hand takes it away.
    strip: usize,
    side: usize,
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
#[derive(Clone)]
struct FileRow {
    identifier: uuid::Uuid,
    /// The checksum of the audio. None until the writer thread has closed the file.
    audio_checksum: Option<String>,
    /// The closed file refuses writing. None until then; false: the disk does not keep the permission.
    read_only: Option<bool>,
    path: String,
    timecode: String,
    tracks: usize,
    samples: u64,
    open: bool,
}

/// The state of the whole machine. Why: one lock keeps the API (Application Programming Interface) and the audio thread in step.
#[derive(Clone)]
struct Sprockets {
    tracks: Vec<Track>,
    mode: Mode,
    timecode_in: Option<u64>,
    timecode_out: Option<u64>,
    /// The A/V record key's one-shot start and stop (samples since the Unix epoch), and the sample the roll began at.
    start_at: Option<u64>,
    stop_at: Option<u64>,
    rolled_at: Option<u64>,
    frame_rate: String,
    folder: String,
    /// The folders used before, newest first (RECENT at most).
    recent: Vec<String>,
    /// The clock: samples since the Unix epoch, and samples since midnight.
    now: u64,
    samples_of_day: u64,
    synced: bool,
    time_protocol_offset: String,
    files: VecDeque<FileRow>,
    errors: Vec<String>,
    dirty: bool,
    film: Film,
    /// FOLLOW MIX: a capture records the masters and everything that sums into them, when no track was picked by hand.
    follow_mix: bool,
    /// The strips that the last `record_strips` could not give a track (past the most tracks). Not saved.
    strips_left_out: Vec<usize>,
}

/// The FILM: magnetic film (full-coat, sepmag) that moves past a RECORD head and a PLAY head. What comes in at the
/// RECORD head goes onto the film. The PLAY head reads it back `offset_perforations` perforations later, out as
/// `wbs-sprockets-play`. The sprockets drive the film, so the offset is exact: a whole number of perforations (35
/// millimetre: four to a frame, 18 inches a second at 24 frames a second; 16 millimetre: one, 7.2 inches a second).
///
/// Why: the user asked for it (user, 2026-12-04: "a record head playout that is a single MXL flow in and out for the
/// record buffer and the playback buffer head … so the user can move the sprocket to head offset to make sync").
#[derive(Clone)]
struct Film {
    /// The one input flow of the machine, sent to the amplifiers (channel n to track n). Empty when each amplifier picks its own.
    input: String,
    input_label: String,
    offset_perforations: u32,
    input_peaks: Vec<f64>,
    output_peaks: Vec<f64>,
    /// The perforations run since the start (the footage counter).
    perforations_run: f64,
    /// The tracks on the heads (the channels of the input).
    tracks: usize,
}

/// The MXL flow of the PLAY head.
pub const FILM_FLOW: &str = "wbs-sprockets-play";
/// The number of tracks on the heads with nothing on them. The heads have as many tracks as the flow of the RECORD
/// head has channels, 1 … 64 (user, 2026-12-04: "a N TRACK TAP HEAD").
pub const FILM_CHANNELS: usize = 8;
/// The length of the film loop, in seconds. The longest head offset is one second less: four seconds of film.
const FILM_RING_SECONDS: usize = 5;

impl Film {
    /// Gives the film frames a second: 24, or 25 when the timecode is 25.
    fn film_frames_per_second(frame_rate: &str) -> f64 { if frame_rate == "25" { 25.0 } else { 24.0 } }
    /// Gives the film stock that the tracks need: 16 millimetre for one, 35 millimetre up to six, 70 millimetre (five perforations) up to 24 on
    /// interleaved odd / even head stacks, WIDE above that.
    ///
    /// Why: the user asked for it (user, 2026-12-04: "WIDE BANDWIDTH SPROCKETS").
    fn format(&self) -> &'static str {
        match self.tracks { 0..=1 => "16", 2..=6 => "35", 7..=24 => "70", _ => "WIDE" }
    }
    /// Gives the perforations in one frame of the stock.
    fn perforations_per_frame(&self) -> f64 { match self.format() { "16" => 1.0, "35" => 4.0, _ => 5.0 } }
    /// Gives the film speed at 24 frames a second, in inches a second.
    fn inches_per_second_at_24(&self) -> f64 { match self.format() { "16" => 7.2, "35" => 18.0, _ => 22.5 } }
    /// Gives the frames in one foot of the stock. Why: the footage counter.
    fn frames_per_foot(&self) -> f64 { match self.format() { "16" => 40.0, "35" => 16.0, _ => 12.8 } }
    /// Gives the samples in one perforation at the timecode rate `frame_rate`.
    fn samples_per_perforation(&self, frame_rate: &str) -> f64 { RATE as f64 / (Self::film_frames_per_second(frame_rate) * self.perforations_per_frame()) }
    /// Gives the longest head offset, in perforations.
    fn most_perforations(&self, frame_rate: &str) -> u32 { (((FILM_RING_SECONDS - 1) * RATE as usize) as f64 / self.samples_per_perforation(frame_rate)) as u32 }
    /// Gives the `film` part of the status.
    fn json(&self, frame_rate: &str) -> Value {
        let perforations_per_frame_whole = self.perforations_per_frame() as u32;
        let frames_per_foot = self.frames_per_foot();
        let frames = self.perforations_run / self.perforations_per_frame();
        json!({
            "input": self.input, "input_label": self.input_label, "format": self.format(), "stacks": if self.tracks > 6 { 2 } else { 1 },
            "offset_perfs": self.offset_perforations, "max_perfs": self.most_perforations(frame_rate),
            "offset_frames": format!("{}+{}", self.offset_perforations / perforations_per_frame_whole, self.offset_perforations % perforations_per_frame_whole),
            "offset_ms": (self.offset_perforations as f64 * self.samples_per_perforation(frame_rate) / RATE as f64 * 10000.0).round() / 10.0,
            "perfs_per_frame": perforations_per_frame_whole, "film_fps": Self::film_frames_per_second(frame_rate),
            "ips": self.inches_per_second_at_24() * Self::film_frames_per_second(frame_rate) / 24.0,
            "feet": format!("{}+{:02}", (frames / frames_per_foot) as u64, (frames % frames_per_foot) as u64),
            "perfs_run": self.perforations_run,
            "in": self.input_peaks.iter().map(|peak| decibels_full_scale(*peak)).collect::<Vec<_>>(),
            "out": self.output_peaks.iter().map(|peak| decibels_full_scale(*peak)).collect::<Vec<_>>(),
            "out_flow": FILM_FLOW, "tracks": self.tracks,
        })
    }
}

/// Gives the one state of the machine.
fn state() -> &'static Mutex<Sprockets> {
    static SPROCKETS_STATE: OnceLock<Mutex<Sprockets>> = OnceLock::new();
    SPROCKETS_STATE.get_or_init(|| Mutex::new(Sprockets::fresh()))
}

impl Sprockets {
    /// Gives the state at the start: TRACKS blank tracks, no capture, the default folder.
    fn fresh() -> Sprockets {
        let blank_track = Track { flow: String::new(), label: String::new(), channel: 0, gain_decibels: 0.0, low_decibels: 0.0, high_decibels: 0.0, gap_decibels: 0.0, scratch: false, arm: false, peak: 0.0, rms: 0.0, inputs: Vec::new(), strip: 0, side: 0 };
        Sprockets {
            tracks: vec![blank_track; TRACKS],
            mode: Mode::Off,
            timecode_in: None,
            timecode_out: None,
            start_at: None,
            stop_at: None,
            rolled_at: None,
            frame_rate: "100".into(),
            folder: default_folder(),
            recent: Vec::new(),
            now: 0,
            samples_of_day: 0,
            synced: false,
            time_protocol_offset: String::new(),
            files: VecDeque::new(),
            errors: Vec::new(),
            dirty: true,
            follow_mix: true,
            strips_left_out: Vec::new(),
            film: Film { input: String::new(), input_label: String::new(), offset_perforations: 24, input_peaks: Vec::new(), output_peaks: Vec::new(), perforations_run: 0.0, tracks: FILM_CHANNELS },
        }
    }
}

// ── status and changes ───────────────────────────────────────────────────────────────────────────────────────────────

/// Gives a linear peak in decibels full scale, to 0.1 decibel (−120 for silence).
fn decibels_full_scale(peak: f64) -> f64 {
    if peak > 1e-6 { (20.0 * peak.log10() * 10.0).round() / 10.0 } else { -120.0 }
}

/// Gives the free space where the files go, in bytes (None when it is not known).
fn free_bytes(folder: &str) -> Option<u64> {
    #[cfg(unix)]
    {
        let mut folder_path = PathBuf::from(folder);
        while !folder_path.exists() {
            folder_path = folder_path.parent()?.to_path_buf();
        }
        let null_terminated_path = std::ffi::CString::new(folder_path.to_string_lossy().as_bytes()).ok()?;
        unsafe {
            let mut statistics: libc::statvfs = std::mem::zeroed();
            if libc::statvfs(null_terminated_path.as_ptr(), &mut statistics) == 0 {
                #[allow(clippy::unnecessary_cast)] // The widths of the statvfs fields are different on different targets.
                return Some(statistics.f_bavail as u64 * statistics.f_frsize as u64);
            }
        }
    }
    let _ = folder;
    None
}

impl Sprockets {
    /// Starts or ends the capture at sample `sample_time` (`samples_of_day` of it): the A/V record key's one-shot
    /// boundaries, else IN and OUT.
    ///
    /// Why: the audio thread calls it for each sample, so both kinds of boundary are exact.
    fn gate(&mut self, sample_time: u64, samples_of_day: u64) {
        if self.mode == Mode::Wait {
            let now = match self.start_at { Some(start) => sample_time >= start, None => Some(samples_of_day) == self.timecode_in };
            if now {
                self.mode = Mode::Roll;
                self.start_at = None;
                self.rolled_at = Some(sample_time);
                wbs_log::information("sprockets", &format!("IN {}", timecode_label(samples_of_day, &self.frame_rate)));
            }
        }
        if self.mode == Mode::Roll && (self.stop_at.is_some_and(|stop| sample_time >= stop) || Some(samples_of_day) == self.timecode_out) {
            self.mode = Mode::Off;
            self.stop_at = None;
            wbs_log::information("sprockets", &format!("OUT {}", timecode_label(samples_of_day, &self.frame_rate)));
        }
    }
    /// Gives the indexes of the armed tracks.
    fn armed(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.tracks.len()).filter(|&track_index| self.tracks[track_index].arm)
    }
    /// Gives the status of the machine (GET /api/sprockets).
    fn json(&self) -> Value {
        let armed = self.armed().count();
        let free = free_bytes(&self.folder);
        let bytes_per_second = (armed.max(1) * 3) as u64 * RATE_SAMPLES;
        json!({
            "tracks": self.tracks.iter().enumerate().map(|(track_index, track)| json!({
                "n": track_index + 1, "flow": track.flow, "label": track.label, "ch": track.channel, "gain_db": track.gain_decibels, "lo_db": track.low_decibels, "hi_db": track.high_decibels, "gap_db": track.gap_decibels,
                "scratch": track.scratch, "arm": track.arm, "strip": track.strip, "side": track.side, "dbfs": decibels_full_scale(track.peak), "rms": decibels_full_scale(track.rms), "inputs": track.inputs.iter().map(|peak| decibels_full_scale(*peak)).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "capture": self.mode != Mode::Off, "follow_mix": self.follow_mix, "strips_left_out": self.strips_left_out,
            "state": match self.mode { Mode::Off => "off", Mode::Wait => "wait", Mode::Roll => "roll" },
            "in": self.timecode_in.map(|samples_of_day| timecode_label(samples_of_day, &self.frame_rate)).unwrap_or_default(),
            "out": self.timecode_out.map(|samples_of_day| timecode_label(samples_of_day, &self.frame_rate)).unwrap_or_default(),
            "fps": self.frame_rate, "fps_choices": FRAME_RATES,
            "tc": timecode_label(self.samples_of_day, &self.frame_rate),
            "sod": self.samples_of_day,
            "next_cut_s": ((CHUNK - self.samples_of_day % CHUNK) as f64 / RATE_SAMPLES as f64 * 10.0).round() / 10.0,
            "chunk_s": CHUNK / RATE_SAMPLES, "overlap_s": OVERLAP / RATE_SAMPLES,
            "lock": self.synced, "ntp_offset": self.time_protocol_offset,
            "folder": self.folder,
            "folders": folder_choices(&self.folder, &self.recent, &drive_folders()),
            "free_bytes": free,
            "free_hours": free.map(|free_space| ((free_space / bytes_per_second) as f64 / 3600.0 * 10.0).round() / 10.0),
            "files": self.files.iter().map(|file| json!({"path": file.path, "uuid": file.identifier.to_string(), "audio_sha256": file.audio_checksum, "read_only": file.read_only, "tc": file.timecode, "tracks": file.tracks, "seconds": (file.samples as f64 / RATE_SAMPLES as f64).round(), "open": file.open})).collect::<Vec<_>>(),
            "flow": FLOW,
            "film": self.film.json(&self.frame_rate),
            "error": self.errors.join("; "),
        })
    }
}

/// Gives the status of the machine (GET /api/sprockets). Why: the face polls it, and the plugin replies with it.
pub fn status() -> Value {
    // The text is built from a copy: it looks at the disks and the drives, and the audio thread waits for the lock.
    let machine = lock(state()).clone();
    let mut status = machine.json();
    // Read after the state is let go. Why: the A/V record key holds its take while it locks the state (a deadlock else).
    status["av"] = av_record::status();
    status
}

/// Finds the recording that `query` names (GET /api/sprockets/asset?uuid=…&check=1) in every folder that the bin can be.
///
/// Why: a reference holds the UUID (Universally Unique Identifier), and this gives the path of today.
pub fn asset(query: &str) -> Result<Value, String> {
    let value = |key: &str| wbs_plugin::reply::query_value(query, key).unwrap_or_default();
    identity::asset(&value("uuid"), value("check") == "1", &searched_folders())
}

/// Lists the recordings of a day for REPLAY (GET /api/sprockets/replay?day=2026-12-30): each capture as one recording
/// (its files joined), and the files that REPLAY refuses, each with its reason. It reads the headers and the sidecars
/// of the files of that day, not their audio.
///
/// What is not here yet: the player of these recordings (load, play, stop, locate, loop, assign) and its flows.
pub fn replay(query: &str) -> Result<Value, String> {
    let day = wbs_plugin::reply::query_value(query, "day").ok_or("day is needed: /api/sprockets/replay?day=2026-12-30")?;
    let frame_rate = lock(state()).frame_rate.clone();
    let listed = replay_files::list(&searched_folders(), &day);
    Ok(json!({"day": day, "recordings": listed.recordings.iter().map(|recording| recording.json(&frame_rate)).collect::<Vec<_>>(), "refused": listed.refused}))
}

/// Makes a new file from a recording (POST /api/sprockets/asset): an export with a recipe, or a repaired copy. The
/// recording itself is only read. The catalogue then gets the new files, each with its source.
pub fn derive(request: &Map<String, Value>) -> Result<Value, String> {
    let mut made = derive::make(request, &searched_folders())?;
    catalogue::register(&mut made);
    Ok(made)
}

/// Gives what is declared for the recordings (GET /api/sprockets/declaration), names of people too.
pub fn declarations() -> Value {
    declaration::status()
}

/// Declares the room, the operator, or the microphone, preamplifier gain and performer of a source (POST
/// /api/sprockets/declaration). Gives all declarations. A take that rolls gets them as a change.
pub fn declare(changes: &Map<String, Value>) -> Result<Value, String> {
    let declarations = declaration::post(changes)?;
    save();
    Ok(declarations)
}

/// Gives every folder that the bin can be. Recordings are looked for there.
fn searched_folders() -> Vec<PathBuf> {
    // The state is let go before the disks are read: the audio thread needs it.
    let (folder, recent) = {
        let sprockets = lock(state());
        (sprockets.folder.clone(), sprockets.recent.clone())
    };
    folder_choices(&folder, &recent, &drive_folders()).into_iter().map(PathBuf::from).collect()
}

/// Gives the devices of SPROCKETS (GET /api/plugins): one M411 for each track, the recorder (the transport and the flow
/// of the record head) and the film (the flow of the play head).
///
/// Why: the Tap host lists the devices of each plugin. It is fast: it reads the state under its lock (no disk or drive scan).
pub fn devices() -> Vec<wbs_plugin::Device> {
    // The audio thread waits for this lock: it is held for the copy only.
    let copy = lock(state()).clone();
    devices_of(&copy)
}

/// Gives the devices of the state `g`. Why: the test uses it without the lock.
fn devices_of(sprockets: &Sprockets) -> Vec<wbs_plugin::Device> {
    use wbs_plugin::Device;
    let mut devices: Vec<Device> = sprockets
        .tracks
        .iter()
        .enumerate()
        .map(|(track_index, track)| Device {
            id: format!("m411-{}", track_index + 1),
            label: format!("M411 TRACK {}", track_index + 1),
            kind: "track".into(),
            on: track.arm,
            reads: (!track.flow.is_empty()).then(|| track.flow.clone()).into_iter().collect(),
            endpoints: vec![format!("/api/sprockets#track{}", track_index + 1)],
            extra: json!({"ch": track.channel, "gain_db": track.gain_decibels, "scratch": track.scratch}),
            ..Default::default()
        })
        .collect();
    devices.push(Device {
        id: "recorder".into(),
        label: "SPROCKETS".into(),
        kind: "recorder".into(),
        on: sprockets.mode != Mode::Off,
        writes: vec![FLOW.into()],
        endpoints: vec!["/api/sprockets".into()],
        extra: json!({"state": match sprockets.mode { Mode::Off => "off", Mode::Wait => "wait", Mode::Roll => "roll" }, "armed": sprockets.armed().count(),
            "fps": sprockets.frame_rate, "folder": sprockets.folder, "lock": sprockets.synced}),
        ..Default::default()
    });
    devices.push(Device {
        id: "film".into(),
        label: "SPROCKETS FILM".into(),
        kind: "film".into(),
        on: !sprockets.film.input.is_empty(),
        writes: vec![FILM_FLOW.into()],
        reads: (!sprockets.film.input.is_empty()).then(|| sprockets.film.input.clone()).into_iter().collect(),
        endpoints: vec!["/api/sprockets#film".into()],
        extra: json!({"format": sprockets.film.format(), "tracks": sprockets.film.tracks, "offset_perfs": sprockets.film.offset_perforations}),
    });
    devices
}

/// Reads a number (or a numeric text) and clamps it to `lo` … `hi`.
fn number(value: &Value, lowest: f64, highest: f64, what: &str) -> Result<f64, String> {
    let read = value.as_f64().or_else(|| value.as_str().and_then(|text| text.trim().parse().ok())).ok_or(format!("{what} is not a number"))?;
    Ok(read.clamp(lowest, highest))
}

/// Applies one POST /api/sprockets. The reply is the whole status. Why: the face and the parameters change the machine here.
pub fn post(changes: &Map<String, Value>) -> Result<Value, String> {
    let mut sprockets = lock(state());
    if let Some(Value::Object(track_changes)) = changes.get("track") {
        let track_number = track_changes.get("n").and_then(Value::as_u64).filter(|track_number| (1..=sprockets.tracks.len() as u64).contains(track_number)).ok_or(format!("track n is 1 … {}", sprockets.tracks.len()))? as usize;
        let track = &mut sprockets.tracks[track_number - 1];
        if let Some(value) = track_changes.get("flow") {
            let value = value.as_str().unwrap_or_default().trim().to_string();
            if value == FLOW {
                return Err("a track cannot take the SPROCKETS' own output".into());
            }
            track.flow = value;
            track.label.clear();
            (track.strip, track.side) = (0, 0);
        }
        if let Some(value) = track_changes.get("ch") {
            track.channel = number(value, 0.0, wbs_rackio::MAXIMUM_CHANNELS as f64, "ch")? as usize;
            (track.strip, track.side) = (0, 0);
        }
        if let Some(value) = track_changes.get("gain_db") { track.gain_decibels = (number(value, -20.0, 20.0, "gain_db")? * 2.0).round() / 2.0; }
        for (key, slot) in [("lo_db", 0), ("hi_db", 1), ("gap_db", 2)] {
            if let Some(value) = track_changes.get(key) {
                let lowest = if slot == 2 { 0.0 } else { -TRIM_DECIBELS };
                let trim = (number(value, lowest, if slot == 2 { GAP_DECIBELS } else { TRIM_DECIBELS }, key)? * 2.0).round() / 2.0;
                match slot { 0 => track.low_decibels = trim, 1 => track.high_decibels = trim, _ => track.gap_decibels = trim }
            }
        }
        if let Some(value) = track_changes.get("scratch") { track.scratch = wbs_values::is_switched_on(value); }
        if let Some(value) = track_changes.get("arm") { track.arm = wbs_values::is_switched_on(value); }
        sprockets.dirty = true;
    }
    // The number of tracks: one M411 for each, and the film as wide as they need.
    if let Some(value) = changes.get("tracks") {
        let track_count = number(value, 1.0, MOST_TRACKS as f64, "tracks")? as usize;
        let blank = Track { flow: sprockets.film.input.clone(), label: String::new(), channel: 0, gain_decibels: 0.0, low_decibels: 0.0, high_decibels: 0.0, gap_decibels: 0.0, scratch: false, arm: false, peak: 0.0, rms: 0.0, inputs: Vec::new(), strip: 0, side: 0 };
        let old_count = sprockets.tracks.len();
        sprockets.tracks.resize(track_count, blank);
        if !sprockets.film.input.is_empty() { for track_index in old_count..track_count { sprockets.tracks[track_index].channel = track_index + 1; } }
        sprockets.film.tracks = track_count;
        sprockets.dirty = true;
    }
    // The input of the machine: one flow, channel n to track n.
    if let Some(value) = changes.get("input") {
        let value = value.as_str().unwrap_or_default().trim().to_string();
        if value == FLOW || value == FILM_FLOW {
            return Err("the SPROCKETS cannot record its own heads".into());
        }
        for (track_index, track) in sprockets.tracks.iter_mut().enumerate() {
            track.flow = value.clone();
            track.channel = if value.is_empty() { 0 } else { track_index + 1 };
            track.label.clear();
            (track.strip, track.side) = (0, 0);
        }
        sprockets.film.input = value;
        sprockets.film.input_label.clear();
        sprockets.dirty = true;
    }
    if let Some(Value::Object(film_changes)) = changes.get("film") {
        if let Some(value) = film_changes.get("offset_perfs") {
            let most = sprockets.film.most_perforations(&sprockets.frame_rate) as f64;
            sprockets.film.offset_perforations = number(value, 0.0, most, "offset_perfs")?.round() as u32;
        }
        sprockets.dirty = true;
    }
    if let Some(value) = changes.get("fps") {
        let value = value.as_str().map(str::to_string).unwrap_or_else(|| value.to_string());
        if !FRAME_RATES.contains(&value.as_str()) {
            return Err(format!("fps is one of {}", FRAME_RATES.join(", ")));
        }
        sprockets.frame_rate = value;
    }
    for (key, which) in [("in", 0), ("out", 1)] {
        if let Some(value) = changes.get(key) {
            let text = value.as_str().unwrap_or_default().trim();
            let samples_of_day = if text.is_empty() { None } else { Some(timecode_parse(text, &sprockets.frame_rate)?) };
            if which == 0 { sprockets.timecode_in = samples_of_day } else { sprockets.timecode_out = samples_of_day }
        }
    }
    if let Some(value) = changes.get("folder") {
        let text = value.as_str().unwrap_or_default().trim().to_string();
        set_folder(&mut sprockets, &text);
    }
    // RECORD STRIPS: each FADERS strip with a source takes its own tracks, over what was picked (record_strips.rs).
    if changes.get("record_strips").is_some_and(wbs_values::is_switched_on) {
        let strips = record_strips::strips_of(&wbs_rackio::manifest::anc_snapshot());
        let set = record_strips::record_strips(&mut sprockets, &strips)?;
        wbs_log::information("sprockets", &format!("RECORD STRIPS: {set} tracks, {} strips left out", sprockets.strips_left_out.len()));
    }
    if let Some(value) = changes.get("follow_mix") {
        sprockets.follow_mix = wbs_values::is_switched_on(value);
        // switched on: the masters and their sources take the tracks now, over what was picked
        if sprockets.follow_mix {
            let set = mix_follow::follow_mix(&mut sprockets);
            wbs_log::information("sprockets", &format!("FOLLOW MIX: {set} tracks"));
        }
    }
    if let Some(value) = changes.get("capture") {
        let on = wbs_values::is_switched_on(value);
        // a capture with FOLLOW MIX on and no track picked by hand records the mix
        if on && sprockets.follow_mix && mix_follow::tracks_are_blank(&sprockets) {
            let set = mix_follow::follow_mix(&mut sprockets);
            wbs_log::information("sprockets", &format!("FOLLOW MIX: {set} tracks"));
        }
        // ENABLE CAPTURE takes the machine back from a boundary that the A/V record key set.
        (sprockets.start_at, sprockets.stop_at, sprockets.rolled_at) = (None, None, None);
        sprockets.mode = match (on, sprockets.timecode_in) { (false, _) => Mode::Off, (true, Some(_)) => Mode::Wait, (true, None) => Mode::Roll };
        sprockets.errors.clear();
        wbs_log::information("sprockets", if on { "ENABLE CAPTURE" } else { "capture off" });
    }
    drop(sprockets);
    // Last, and without the lock: the A/V record key asks the video recorder.
    if let Some(value) = changes.get("av") {
        av_record::key(wbs_values::is_switched_on(value))?;
    }
    save();
    Ok(status())
}

/// Starts the machine: it restores the settings, then starts the writer thread, the audio thread and the thread that
/// gathers the capture context.
///
/// Why: plugin.rs calls it 3 s after the plug, when the MXL engine is up.
pub fn start() {
    restore();
    let (sender, receiver) = sync_channel(outbox::ROOM);
    std::thread::Builder::new().name("sprockets-writer".into()).spawn(move || writer(receiver)).ok();
    std::thread::Builder::new().name("sprockets-context".into()).spawn(capture_context::gatherer).ok();
    std::thread::Builder::new().name("sprockets".into()).spawn(move || worker(sender)).ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_are_eight_track_amplifiers_the_recorder_and_the_film() {
        let devices = devices_of(&Sprockets::fresh());
        let ids: Vec<String> = devices.iter().map(|device| device.id.clone()).collect();
        let mut want: Vec<String> = (1..=TRACKS).map(|track_number| format!("m411-{track_number}")).collect();
        want.extend(["recorder".to_string(), "film".into()]);
        assert_eq!(ids, want);
        assert_eq!(devices[TRACKS].writes, [FLOW]);
        assert_eq!(devices[TRACKS + 1].writes, [FILM_FLOW]);
    }

    #[test]
    fn folder_choices_keep_now_default_recent_drives_once() {
        let default = default_folder();
        let choices = folder_choices("/a", &["/b".into(), default.clone(), "/a".into()], &["/media/x/WBS Sprockets".into(), "/b".into()]);
        assert_eq!(choices, vec!["/a".to_string(), default, "/b".into(), "/media/x/WBS Sprockets".into()]);
    }

    #[test]
    fn a_new_folder_puts_the_old_one_first_in_recent() {
        let mut sprockets = Sprockets { folder: "/one".into(), recent: vec!["/two".into()], ..base() };
        set_folder(&mut sprockets, "/two");
        assert_eq!(sprockets.folder, "/two");
        assert_eq!(sprockets.recent, vec!["/one".to_string()]);
        set_folder(&mut sprockets, "");
        assert_eq!(sprockets.folder, default_folder());
        assert_eq!(sprockets.recent, vec!["/two".to_string(), "/one".into()]);
        assert!(sprockets.dirty);
    }

    /// Gives an empty state with the rate of the real state.
    fn base() -> Sprockets {
        let real_state = state().lock().unwrap();
        Sprockets {
            tracks: Vec::new(), mode: Mode::Off, timecode_in: None, timecode_out: None, start_at: None, stop_at: None, rolled_at: None, frame_rate: real_state.frame_rate.clone(), folder: String::new(), recent: Vec::new(),
            now: 0, samples_of_day: 0, synced: false, time_protocol_offset: String::new(), files: VecDeque::new(), errors: Vec::new(), dirty: false,
            follow_mix: false,
            strips_left_out: Vec::new(),
            film: Film { input: String::new(), input_label: String::new(), offset_perforations: 0, input_peaks: Vec::new(), output_peaks: Vec::new(), perforations_run: 0.0, tracks: 1 },
        }
    }

    #[test]
    fn posts() {
        let mut changes = Map::new();
        changes.insert("track".into(), json!({"n": 3, "arm": true, "gain_db": 6, "ch": 2}));
        let reply = post(&changes).unwrap();
        assert_eq!(reply["tracks"][2]["arm"], json!(true));
        assert_eq!(reply["tracks"][2]["gain_db"], json!(6.0));
        let mut changes = Map::new();
        changes.insert("in".into(), json!("10:00:00:00"));
        changes.insert("fps".into(), json!("25"));
        assert_eq!(post(&changes).unwrap()["in"], json!("10:00:00:00"));
        let mut changes = Map::new();
        changes.insert("film".into(), json!({"offset_perfs": 6}));
        changes.insert("tracks".into(), json!(4));
        changes.insert("fps".into(), json!("24"));
        let reply = post(&changes).unwrap();
        assert_eq!(reply["film"]["offset_frames"], json!("1+2"), "six perfs: a frame and two");
        assert_eq!(reply["film"]["offset_ms"], json!(62.5), "500 samples a perf at 24 fps");
        assert_eq!(reply["film"]["format"], json!("35"), "four tracks: 35 mm");
        assert_eq!(reply["tracks"].as_array().unwrap().len(), 4, "an M411 a track");
        let mut changes = Map::new();
        changes.insert("tracks".into(), json!(24));
        let reply = post(&changes).unwrap();
        assert_eq!((reply["film"]["format"].clone(), reply["film"]["stacks"].clone()), (json!("70"), json!(2)), "24 tracks: 70 mm, odd / even stacks");
        let mut changes = Map::new();
        changes.insert("track".into(), json!({"n": 1, "flow": FLOW}));
        assert!(post(&changes).is_err(), "no feedback through the SPROCKETS output");
    }
}

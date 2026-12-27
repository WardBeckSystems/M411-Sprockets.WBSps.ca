// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The A/V record key: one key starts the audio capture of SPROCKETS and the video recorder (X757 RECORD DESTINATION,
//! OBS (Open Broadcaster Software) Studio) at one timecode frame boundary, watches both, and stops both at one boundary.
//!
//! Why a separate file: the record channel joins two recorders; neither the audio thread nor the video plugin owns it.
//! The audio stays Broadcast WAVE, started and stopped on the exact sample. The video wrapper is made by the outside
//! recorder, reached only over `/api/x-record` (it can be in another process of the Tap).
//!
//! The replay's isolated cameras (X751 `ISO` (isolated camera recording) RECORD, mxl-replay, `/api/x-iso`) are watched, not
//! started: mxl-replay records its cameras all the time, and a changed `REC` setting applies only at its next start. The
//! cameras that record at the key press are named in the metadata, and one that stops raises an alarm. Without a
//! replay the take runs as before.
//!
//! What "agree" means here: the video recorder takes no timecode, so its start is measured (the boundary, plus the time
//! the start command took to be answered). The difference goes in the metadata beside the audio file, and it raises an
//! alarm when it is more than one video frame.

use super::timecode::{next_frame_boundary, timecode_label};
use super::{lock, mix_follow, state, Mode, Sprockets, DAY, RATE_SAMPLES};
use serde_json::{json, Value};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The time from a key press to the earliest frame boundary used. Why: both recorders must be told before it arrives.
pub(super) const LEAD: u64 = RATE_SAMPLES / 2;
/// Audio disk time under which the disk is low, in seconds.
const LOW_AUDIO_SECONDS: f64 = 600.0;
/// Video disk space under which the disk is low, in megabytes.
const LOW_VIDEO_MEGABYTES: f64 = 2000.0;
/// The time after a start before the recorders are expected to show a file and a length.
const SETTLE: Duration = Duration::from_secs(5);
/// How long the video length may stand still before the video is called stalled.
const STALL: Duration = Duration::from_secs(5);
/// How much further the video length may fall behind the clock before it is called different, in milliseconds. Why:
/// an encoder reports its length late by its own buffer (that wanders by some hundred milliseconds), and the reply of
/// X757 can be one second old.
const DRIFT_MILLISECONDS: f64 = 2000.0;
/// The time a recorder is given to show that it records. Why: OBS answers the start before its output is active.
const COMING_UP: Duration = Duration::from_secs(3);

/// What the video recorder says (a part of GET or POST /api/x-record).
#[derive(Debug, Clone, Default)]
pub(super) struct Video {
    pub online: bool,
    pub recording: bool,
    pub paused: bool,
    pub duration_milliseconds: f64,
    pub frames_per_second: f64,
    pub format: String,
    pub readable_while_recording: bool,
    /// Free video disk space; negative when unknown.
    pub disk_free_megabytes: f64,
    pub output_path: String,
    /// The time the recorder took to answer the last command.
    pub command_milliseconds: f64,
}

impl Video {
    /// Reads the reply of `/api/x-record`.
    pub(super) fn from_reply(reply: &Value) -> Video {
        Video {
            online: reply["link"]["online"].as_bool().unwrap_or(false),
            recording: reply["recording"].as_bool().unwrap_or(false),
            paused: reply["paused"].as_bool().unwrap_or(false),
            duration_milliseconds: reply["duration_ms"].as_f64().unwrap_or(0.0),
            frames_per_second: reply["video_fps"].as_f64().unwrap_or(0.0),
            format: reply["format"].as_str().unwrap_or("").into(),
            readable_while_recording: reply["readable_while_recording"].as_bool().unwrap_or(false),
            disk_free_megabytes: reply["disk_free_mb"].as_f64().unwrap_or(-1.0),
            output_path: reply["output_path"].as_str().unwrap_or("").into(),
            command_milliseconds: reply["command_ms"].as_f64().unwrap_or(0.0),
        }
    }
}

/// One camera of the replay (a part of GET /api/x-iso).
#[derive(Debug, Clone, Default)]
pub(super) struct Camera {
    /// 1-based. Why: two cameras can have one label.
    pub number: u32,
    pub label: String,
    /// Its frames arrive in the replay.
    pub recording: bool,
    pub write_error: String,
}

/// Reads the cameras of the reply of `/api/x-iso`; `None` when the replay is not reachable.
fn cameras_of(reply: &Value) -> Option<Vec<Camera>> {
    if !reply["link"]["online"].as_bool().unwrap_or(false) {
        return None;
    }
    let cameras = reply["cameras"].as_array()?;
    Some(
        cameras
            .iter()
            .enumerate()
            .map(|(place, camera)| Camera {
                number: camera["n"].as_u64().map_or(place as u32 + 1, |number| number as u32),
                label: camera["label"].as_str().unwrap_or("").into(),
                recording: camera["recording"].as_bool().unwrap_or(false),
                write_error: camera["write_error"].as_str().unwrap_or("").into(),
            })
            .collect(),
    )
}

/// Reads the cameras from the answer of the route `/api/x-iso`.
fn cameras_of_answer(answer: Option<wbs_plugin::RouteResult>) -> Option<Vec<Camera>> {
    match answer {
        Some(Ok(wbs_plugin::Reply::Json(200, bytes))) => cameras_of(&serde_json::from_slice(&bytes).ok()?),
        _ => None,
    }
}

/// The video recorder, as the record channel drives it. Why: the tests stand in for it.
pub(super) trait Recorder {
    /// Reads the recorder.
    fn read(&self) -> Result<Video, String>;
    /// Sends the `rec` or `stop` key.
    fn key(&self, key: &str) -> Result<Video, String>;
    /// Reads the cameras of the replay; `None` when there is no replay to read.
    fn cameras(&self) -> Option<Vec<Camera>>;
}

/// The X757 RECORD DESTINATION over the plugin registry.
struct RecordDestination;

/// Gives the video recorder's reply, or its error text.
fn video_of(result: Option<wbs_plugin::RouteResult>) -> Result<Video, String> {
    match result {
        Some(Ok(wbs_plugin::Reply::Json(code, bytes))) => {
            let reply: Value = serde_json::from_slice(&bytes).map_err(|error| format!("X757: {error}"))?;
            if code != 200 {
                return Err(reply["error"].as_str().unwrap_or("X757 refused").to_string());
            }
            Ok(Video::from_reply(&reply))
        }
        _ => Err("X757 RECORD DESTINATION is not running".into()),
    }
}

impl Recorder for RecordDestination {
    fn read(&self) -> Result<Video, String> {
        video_of(wbs_plugin::route_get("/api/x-record", ""))
    }
    fn key(&self, key: &str) -> Result<Video, String> {
        video_of(wbs_plugin::route_post("/api/x-record", &json!({"key": key}).to_string()))
    }
    fn cameras(&self) -> Option<Vec<Camera>> {
        cameras_of_answer(wbs_plugin::route_get("/api/x-iso", ""))
    }
}

/// What the audio recorder shows at one moment.
#[derive(Debug, Clone, Default)]
pub(super) struct Audio {
    pub rolling: bool,
    pub rolled_at: Option<u64>,
    /// The newest open file.
    pub open_file: Option<String>,
    /// The errors of the writer thread ("" when none).
    pub write_error: String,
    /// The time left on the audio disk, in seconds.
    pub free_seconds: Option<f64>,
}

impl Audio {
    /// Reads the audio recorder out of the state of the machine.
    fn of(sprockets: &Sprockets) -> Audio {
        let armed = sprockets.armed().len().max(1) as u64;
        Audio {
            rolling: sprockets.mode == Mode::Roll,
            rolled_at: sprockets.rolled_at,
            open_file: sprockets.files.iter().find(|file| file.open).map(|file| file.path.clone()),
            write_error: sprockets.errors.iter().filter(|error| error.starts_with("could not")).cloned().collect::<Vec<_>>().join("; "),
            free_seconds: super::free_bytes(&sprockets.folder).map(|free| free as f64 / (armed * 3 * RATE_SAMPLES) as f64),
        }
    }
}

/// Where a take is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    /// Before the start boundary.
    Waiting,
    Recording,
    /// Stop pressed, before the stop boundary.
    Stopping,
    Done,
}

/// One A/V take, from the key press to the stop.
#[derive(Debug, Clone)]
pub(super) struct Take {
    pub phase: Phase,
    frame_rate: String,
    /// The start boundary and, after the stop key, the stop boundary (samples since the Unix epoch).
    start: u64,
    stop: Option<u64>,
    /// The instants at which the boundaries fall on this machine.
    start_at: Instant,
    stop_at: Option<Instant>,
    video_start: Option<u64>,
    video_stop: Option<u64>,
    video_frames_per_second: f64,
    video_format: String,
    video_file: String,
    audio_file: String,
    /// The replay's cameras (number, label) that recorded at the key press; empty without a replay.
    replay_cameras: Vec<(u32, String)>,
    /// The last video length seen, and when it last moved.
    length: (f64, Option<Instant>),
    /// How far the length was behind the clock when the take had settled.
    lag: Option<f64>,
    /// The alarms raised in this take, in the order they came. They stay until the next take.
    pub alarms: Vec<String>,
}

/// Gives the instant at which sample `boundary` falls, when the clock reads sample `now` at instant `instant`.
fn instant_of(boundary: u64, now: u64, instant: Instant) -> Instant {
    instant + Duration::from_nanos(boundary.saturating_sub(now) * 1_000_000_000 / RATE_SAMPLES)
}

impl Take {
    /// Gives a take that starts at the next frame boundary at least `LEAD` after `now`.
    pub(super) fn new(now: u64, frame_rate: &str, video: &Video, instant: Instant) -> Take {
        let start = next_frame_boundary(now + LEAD, frame_rate);
        let mut take = Take {
            phase: Phase::Waiting,
            frame_rate: frame_rate.into(),
            start,
            stop: None,
            start_at: instant_of(start, now, instant),
            stop_at: None,
            video_start: None,
            video_stop: None,
            video_frames_per_second: video.frames_per_second,
            video_format: video.format.clone(),
            video_file: String::new(),
            audio_file: String::new(),
            replay_cameras: Vec::new(),
            length: (0.0, None),
            lag: None,
            alarms: Vec::new(),
        };
        if !video.readable_while_recording {
            take.alarm(format!("video format {} cannot be read while it grows: set MKV or Hybrid MP4 in OBS", if video.format.is_empty() { "unknown" } else { &video.format }));
        }
        take
    }

    /// Keeps the names of the replay's cameras that record now.
    pub(super) fn note_replay_cameras(&mut self, cameras: Option<Vec<Camera>>) {
        self.replay_cameras = cameras.unwrap_or_default().into_iter().filter(|camera| camera.recording).map(|camera| (camera.number, camera.label)).collect();
    }

    /// Checks the replay's cameras of this take while it records.
    pub(super) fn watch_replay(&mut self, cameras: Option<Vec<Camera>>) {
        if self.phase != Phase::Recording || self.replay_cameras.is_empty() {
            return;
        }
        let Some(cameras) = cameras else { return self.alarm("replay stopped answering".into()) };
        for (number, label) in self.replay_cameras.clone() {
            match cameras.iter().find(|camera| camera.number == number) {
                Some(camera) if !camera.write_error.is_empty() => self.alarm(format!("replay camera {label} stopped: {}", camera.write_error)),
                Some(camera) if camera.recording => {}
                _ => self.alarm(format!("replay camera {label} stopped")),
            }
        }
    }

    /// The sample at which both recorders start.
    pub(super) fn start(&self) -> u64 {
        self.start
    }

    /// Takes the stop key: gives the stop boundary.
    pub(super) fn press_stop(&mut self, now: u64, instant: Instant) -> u64 {
        let stop = next_frame_boundary(now + LEAD, &self.frame_rate).max(self.start);
        self.stop = Some(stop);
        self.stop_at = Some(instant_of(stop, now, instant));
        self.phase = Phase::Stopping;
        stop
    }

    /// Raises an alarm once.
    fn alarm(&mut self, text: String) {
        if !self.alarms.contains(&text) {
            wbs_log::warn("sprockets", &format!("A/V ALARM: {text}"));
            self.alarms.push(text);
        }
    }

    /// The video start minus the audio start, in milliseconds.
    pub(super) fn offset_milliseconds(&self) -> Option<f64> {
        self.video_start.map(|video| (video as f64 - self.start as f64) * 1000.0 / RATE_SAMPLES as f64)
    }

    /// Sends a video key at or after `boundary_at`; gives the sample at which the recorder answered it, and the reply.
    fn send(recorder: &dyn Recorder, key: &str, boundary: u64, boundary_at: Instant, instant: Instant) -> Result<(u64, Video), String> {
        let video = recorder.key(key)?;
        let late = instant.saturating_duration_since(boundary_at).as_secs_f64() * 1000.0 + video.command_milliseconds;
        Ok((boundary + (late * RATE_SAMPLES as f64 / 1000.0).round() as u64, video))
    }

    /// Starts the video when the start boundary has come.
    pub(super) fn start_video(&mut self, recorder: &dyn Recorder, instant: Instant) {
        if self.phase != Phase::Waiting || instant < self.start_at {
            return;
        }
        self.phase = Phase::Recording;
        match Self::send(recorder, "rec", self.start, self.start_at, instant) {
            Ok((sample, _)) => {
                self.video_start = Some(sample);
                let frame = if self.video_frames_per_second > 0.0 { 1000.0 / self.video_frames_per_second } else { 40.0 };
                if let Some(offset) = self.offset_milliseconds().filter(|offset| offset.abs() > frame) {
                    self.alarm(format!("timecodes differ: video started {offset:+.0} ms from audio"));
                }
            }
            Err(error) => self.alarm(format!("video did not start: {error}")),
        }
    }

    /// Stops the video when the stop boundary has come.
    pub(super) fn stop_video(&mut self, recorder: &dyn Recorder, instant: Instant) {
        let (Some(stop), Some(stop_at)) = (self.stop, self.stop_at) else { return };
        if self.phase != Phase::Stopping || instant < stop_at {
            return;
        }
        self.phase = Phase::Done;
        if self.video_start.is_none() {
            return;
        }
        match Self::send(recorder, "stop", stop, stop_at, instant) {
            Ok((sample, video)) => {
                self.video_stop = Some(sample);
                self.video_file = video.output_path;
            }
            Err(error) => self.alarm(format!("video did not stop cleanly: {error}")),
        }
    }

    /// Checks both recorders while they record.
    pub(super) fn watch(&mut self, audio: &Audio, video: &Result<Video, String>, instant: Instant) {
        if self.phase != Phase::Recording {
            return;
        }
        let since_start = instant.saturating_duration_since(self.start_at);
        if let Some(file) = &audio.open_file {
            if self.audio_file.is_empty() {
                self.audio_file = file.clone();
            }
        }
        // One second after the boundary the audio thread has certainly passed it.
        if since_start >= Duration::from_secs(1) {
            if !audio.rolling || audio.open_file.is_none() {
                self.alarm("audio recorder stopped".into());
            }
            if let Some(rolled) = audio.rolled_at.filter(|&rolled| rolled != self.start) {
                self.alarm(format!("timecodes differ: audio started {:+.0} ms from the boundary", (rolled as f64 - self.start as f64) * 1000.0 / RATE_SAMPLES as f64));
            }
        }
        if !audio.write_error.is_empty() {
            self.alarm(format!("audio recorder stopped: {}", audio.write_error));
        }
        if audio.free_seconds.is_some_and(|seconds| seconds < LOW_AUDIO_SECONDS) {
            self.alarm("audio disk low".into());
        }
        let video = match video {
            Ok(video) if video.online => video,
            Ok(_) => return self.alarm("video recorder stopped answering".into()),
            Err(error) => return self.alarm(format!("video recorder stopped answering: {error}")),
        };
        if (0.0..LOW_VIDEO_MEGABYTES).contains(&video.disk_free_megabytes) {
            self.alarm("video disk low".into());
        }
        if self.video_start.is_none() {
            return;
        }
        if !video.recording && since_start >= COMING_UP {
            return self.alarm("video recorder stopped".into());
        }
        if !video.recording {
            return;
        }
        if video.paused {
            return self.alarm("video recorder paused".into());
        }
        let (length, moved) = self.length;
        if video.duration_milliseconds != length || moved.is_none() {
            self.length = (video.duration_milliseconds, Some(instant));
        } else if since_start > SETTLE && moved.is_some_and(|moved| instant.saturating_duration_since(moved) > STALL) {
            self.alarm("video file stopped growing".into());
        }
        if since_start >= SETTLE {
            let lag = since_start.as_secs_f64() * 1000.0 - video.duration_milliseconds;
            let settled = *self.lag.get_or_insert(lag);
            if lag - settled > DRIFT_MILLISECONDS {
                self.alarm(format!("timecodes differ: video is {:.1} s behind", (lag - settled) / 1000.0));
            }
        }
    }

    /// Gives the timecode label of a sample at the rate of the take.
    fn label(&self, sample: Option<u64>) -> String {
        sample.map(|sample| timecode_label(sample % DAY, &self.frame_rate)).unwrap_or_default()
    }

    /// Gives the `av` part of the status, which is also the metadata of the take.
    pub(super) fn json(&self) -> Value {
        json!({
            "running": self.phase != Phase::Done,
            "phase": match self.phase { Phase::Waiting => "waiting", Phase::Recording => "recording", Phase::Stopping => "stopping", Phase::Done => "done" },
            "timecode_rate": self.frame_rate,
            "start_tc": self.label(Some(self.start)), "start_sample": self.start,
            "stop_tc": self.label(self.stop), "stop_sample": self.stop,
            "video_start_tc": self.label(self.video_start), "video_stop_tc": self.label(self.video_stop),
            "offset_ms": self.offset_milliseconds().map(|offset| (offset * 10.0).round() / 10.0),
            "video_format": self.video_format, "video_fps": self.video_frames_per_second,
            "audio_file": self.audio_file, "video_file": self.video_file,
            "replay_cameras": self.replay_cameras.iter().map(|(_, label)| label).collect::<Vec<_>>(),
            "alarm": !self.alarms.is_empty(), "alarms": self.alarms,
        })
    }

    /// Writes the metadata beside the first audio file (`<name>.wav.av.json`).
    fn write_metadata(&self) {
        if self.audio_file.is_empty() {
            return;
        }
        let path = format!("{}.av.json", self.audio_file);
        let mut metadata = self.json();
        metadata["schema"] = json!("wbs-sprockets-av/1");
        if let Err(error) = std::fs::write(&path, serde_json::to_string_pretty(&metadata).unwrap_or_default()) {
            wbs_log::warn("sprockets", &format!("could not write {path}: {error}"));
        }
    }
}

/// Gives the one take (the newest), if any.
fn take() -> &'static Mutex<Option<Take>> {
    static TAKE: OnceLock<Mutex<Option<Take>>> = OnceLock::new();
    TAKE.get_or_init(|| Mutex::new(None))
}

/// Gives the `av` part of the status.
pub(super) fn status() -> Value {
    lock(take()).as_ref().map_or_else(|| json!({"running": false, "phase": "idle", "alarm": false, "alarms": []}), Take::json)
}

/// The A/V record key: `on` starts a take, else stops it.
pub(super) fn key(on: bool) -> Result<(), String> {
    if on {
        let start = press_record(&RecordDestination)?;
        std::thread::Builder::new().name("sprockets-av".into()).spawn(move || run(&RecordDestination, start)).map_err(|error| format!("A/V: {error}"))?;
        // Its own thread: a slow replay must not make a video key late.
        if let Err(error) = std::thread::Builder::new().name("sprockets-av-replay".into()).spawn(move || run_replay(&RecordDestination, start)) {
            wbs_log::warn("sprockets", &format!("A/V: the replay is not watched: {error}"));
        }
    } else {
        press_stop();
    }
    Ok(())
}

/// Arms the audio at the start boundary and makes the take; gives that boundary. Refuses when either recorder is not ready.
pub(super) fn press_record(recorder: &dyn Recorder) -> Result<u64, String> {
    if lock(take()).as_ref().is_some_and(|take| take.phase != Phase::Done) {
        return Err("A/V REC is already running".into());
    }
    let video = recorder.read()?;
    if !video.online {
        return Err("A/V REC: the video recorder is not reachable (X757: OBS and its WebSocket server)".into());
    }
    if video.recording {
        return Err("A/V REC: the video recorder already records: stop it first".into());
    }
    let mut running = lock(take());
    if running.as_ref().is_some_and(|take| take.phase != Phase::Done) {
        return Err("A/V REC is already running".into());
    }
    let mut sprockets = lock(state());
    if sprockets.mode != Mode::Off {
        return Err("A/V REC: the audio capture already runs: stop it first".into());
    }
    if sprockets.follow_mix && mix_follow::tracks_are_blank(&sprockets) {
        mix_follow::follow_mix(&mut sprockets);
    }
    if sprockets.armed().is_empty() {
        return Err("A/V REC: no track is armed".into());
    }
    let new = Take::new(sprockets.now, &sprockets.frame_rate, &video, Instant::now());
    sprockets.errors.clear();
    sprockets.start_at = Some(new.start());
    sprockets.stop_at = None;
    sprockets.rolled_at = None;
    sprockets.mode = Mode::Wait;
    let start = new.start();
    wbs_log::info("sprockets", &format!("A/V REC at {}", new.label(Some(start))));
    *running = Some(new);
    Ok(start)
}

/// Stops the take: the audio at the stop boundary, then the video. Before the start boundary nothing has started.
pub(super) fn press_stop() {
    let mut running = lock(take());
    let Some(take) = running.as_mut().filter(|take| matches!(take.phase, Phase::Waiting | Phase::Recording)) else { return };
    let mut sprockets = lock(state());
    // The audio has not begun: nothing to stop. Once it rolls, the take is stopped on a boundary like any other.
    if take.phase == Phase::Waiting && sprockets.mode == Mode::Wait {
        take.phase = Phase::Done;
        sprockets.start_at = None;
        sprockets.mode = Mode::Off;
        return;
    }
    let stop = take.press_stop(sprockets.now, Instant::now());
    sprockets.stop_at = Some(stop);
    wbs_log::info("sprockets", &format!("A/V STOP at {}", take.label(Some(stop))));
}

/// Gives a copy of the take that is running.
fn copy() -> Option<Take> {
    lock(take()).clone()
}

/// Moves the take one step: sends a video key that is due, or checks both recorders. Gives false when it is done.
///
/// Why the copy: the recorder can take seconds to answer, and the status must not wait for it.
pub(super) fn step(recorder: &dyn Recorder, watch: bool) -> bool {
    let Some(mut moved) = copy() else { return false };
    let before = (moved.phase, moved.alarms.len(), moved.audio_file.clone());
    let instant = Instant::now();
    match moved.phase {
        Phase::Waiting => moved.start_video(recorder, instant),
        Phase::Stopping => moved.stop_video(recorder, instant),
        Phase::Recording if watch => {
            let video = recorder.read();
            let audio = Audio::of(&lock(state()));
            moved.watch(&audio, &video, Instant::now());
        }
        Phase::Recording | Phase::Done => {}
    }
    let mut running = lock(take());
    let Some(current) = running.as_mut().filter(|current| current.start == moved.start) else { return false };
    // The take was cancelled while the start key was on its way: stop the video again.
    if current.phase == Phase::Done && before.0 == Phase::Waiting && moved.video_start.is_some() {
        drop(running);
        if let Err(error) = recorder.key("stop") {
            wbs_log::warn("sprockets", &format!("A/V ALARM: video did not stop cleanly: {error}"));
        }
        return false;
    }
    // A stop key that came while the recorder was answering stays.
    if current.phase == Phase::Stopping && matches!(moved.phase, Phase::Waiting | Phase::Recording) {
        (moved.phase, moved.stop, moved.stop_at) = (current.phase, current.stop, current.stop_at);
    }
    // The replay's thread writes the cameras and its alarms while this step runs: they stay.
    moved.replay_cameras = current.replay_cameras.clone();
    for alarm in &current.alarms {
        if !moved.alarms.contains(alarm) {
            moved.alarms.push(alarm.clone());
        }
    }
    let changed = before != (moved.phase, moved.alarms.len(), moved.audio_file.clone());
    *current = moved;
    if changed {
        current.write_metadata();
    }
    current.phase != Phase::Done
}

/// Reads the replay once for the take of `start`: the `first` reading names the cameras that record, each later one
/// checks them. Gives false when there is nothing more to watch.
pub(super) fn step_replay(recorder: &dyn Recorder, start: u64, first: bool) -> bool {
    // Read before the lock: a replay that hangs takes seconds to answer.
    let cameras = recorder.cameras();
    let mut running = lock(take());
    let Some(current) = running.as_mut().filter(|current| current.start == start) else { return false };
    let alarms = current.alarms.len();
    if first {
        current.note_replay_cameras(cameras);
    } else {
        current.watch_replay(cameras);
    }
    if first || alarms != current.alarms.len() {
        current.write_metadata();
    }
    current.phase != Phase::Done && !current.replay_cameras.is_empty()
}

/// The replay's thread of a take: it reads the cameras at the key press, then once a second.
fn run_replay(recorder: &dyn Recorder, start: u64) {
    let mut first = true;
    while step_replay(recorder, start, first) {
        first = false;
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// The thread of a take: it sends each key on its boundary (to some milliseconds) and checks both once a second.
/// Why `start`: the thread ends when a newer take replaces its own.
fn run(recorder: &dyn Recorder, start: u64) {
    let mut checked = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(2));
        let watch = checked.elapsed() >= Duration::from_secs(1);
        if watch {
            checked = Instant::now();
        }
        if copy().is_none_or(|take| take.start != start) || !step(recorder, watch) {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// A video recorder that answers from a value and keeps the keys it was sent.
    struct StandIn {
        video: RefCell<Video>,
        keys: RefCell<Vec<String>>,
        cameras: RefCell<Option<Vec<Camera>>>,
    }

    impl Recorder for StandIn {
        fn read(&self) -> Result<Video, String> {
            Ok(self.video.borrow().clone())
        }
        fn key(&self, key: &str) -> Result<Video, String> {
            self.keys.borrow_mut().push(key.into());
            let mut video = self.video.borrow_mut();
            video.recording = key == "rec";
            video.output_path = if key == "stop" { "/video/take.mkv".into() } else { String::new() };
            Ok(video.clone())
        }
        fn cameras(&self) -> Option<Vec<Camera>> {
            self.cameras.borrow().clone()
        }
    }

    fn stand_in(command_milliseconds: f64) -> StandIn {
        let video = Video { online: true, frames_per_second: 25.0, format: "mkv".into(), readable_while_recording: true, disk_free_megabytes: 100_000.0, command_milliseconds, ..Default::default() };
        StandIn { video: RefCell::new(video), keys: RefCell::new(Vec::new()), cameras: RefCell::new(None) }
    }

    /// A take pressed at sample `now`, with the video started on its boundary.
    fn started(recorder: &StandIn, instant: Instant) -> Take {
        let now = 1_000 * RATE_SAMPLES + 7;
        let mut take = Take::new(now, "25", &recorder.read().unwrap(), instant);
        take.start_video(recorder, instant);
        assert!(recorder.keys.borrow().is_empty(), "nothing before the boundary");
        take.start_video(recorder, take.start_at);
        take
    }

    fn audio(take: &Take) -> Audio {
        Audio { rolling: true, rolled_at: Some(take.start), open_file: Some("/audio/take.wav".into()), write_error: String::new(), free_seconds: Some(10_000.0) }
    }

    /// The video as it looks `seconds` into the take, one second behind the clock in its length.
    fn video_at(recorder: &StandIn, seconds: u64) -> Result<Video, String> {
        let mut video = recorder.read().unwrap();
        video.duration_milliseconds = (seconds * 1000).saturating_sub(1000) as f64;
        Ok(video)
    }

    #[test]
    fn one_key_starts_both_on_a_frame_boundary_and_stops_both() {
        let recorder = stand_in(3.0);
        let instant = Instant::now();
        let mut take = started(&recorder, instant);
        assert_eq!(take.start % 1920, 0, "25 frames a second: 1920 samples a frame");
        assert!(take.start >= 1_000 * RATE_SAMPLES + 7 + LEAD);
        assert_eq!(take.offset_milliseconds(), Some(3.0));
        for seconds in 1..30 {
            take.watch(&audio(&take), &video_at(&recorder, seconds), take.start_at + Duration::from_secs(seconds));
        }
        assert!(take.alarms.is_empty(), "{:?}", take.alarms);
        let pressed = take.start_at + Duration::from_secs(30);
        let stop = take.press_stop(take.start + 30 * RATE_SAMPLES + 5, pressed);
        assert_eq!(stop % 1920, 0);
        take.stop_video(&recorder, pressed);
        assert_eq!(take.phase, Phase::Stopping, "not before the boundary");
        take.stop_video(&recorder, take.stop_at.unwrap());
        assert_eq!(*recorder.keys.borrow(), ["rec", "stop"]);
        let metadata = take.json();
        assert_eq!(metadata["phase"], json!("done"));
        assert_eq!(metadata["video_file"], json!("/video/take.mkv"));
        assert_eq!(metadata["audio_file"], json!("/audio/take.wav"));
        assert_eq!(take.video_stop, Some(stop + 144), "3 ms after the stop boundary");
    }

    #[test]
    fn a_late_video_start_differs() {
        let recorder = stand_in(120.0);
        let take = started(&recorder, Instant::now());
        assert_eq!(take.alarms, ["timecodes differ: video started +120 ms from audio"]);
    }

    #[test]
    fn each_recorder_that_stops_and_a_low_disk_raise_an_alarm() {
        let recorder = stand_in(1.0);
        let base = started(&recorder, Instant::now());
        let alarms_of = |change_audio: &dyn Fn(&mut Audio), change_video: &dyn Fn(&mut Video)| {
            let mut take = base.clone();
            let (mut sound, mut picture) = (audio(&take), video_at(&recorder, 3).unwrap());
            change_audio(&mut sound);
            change_video(&mut picture);
            take.watch(&sound, &Ok(picture), take.start_at + Duration::from_secs(3));
            take.alarms
        };
        assert_eq!(alarms_of(&|sound| sound.rolling = false, &|_| {}), ["audio recorder stopped"]);
        assert_eq!(alarms_of(&|sound| sound.write_error = "could not write x".into(), &|_| {}), ["audio recorder stopped: could not write x"]);
        assert_eq!(alarms_of(&|_| {}, &|picture| picture.recording = false), ["video recorder stopped"]);
        assert_eq!(alarms_of(&|_| {}, &|picture| picture.paused = true), ["video recorder paused"]);
        assert_eq!(alarms_of(&|sound| sound.free_seconds = Some(60.0), &|_| {}), ["audio disk low"]);
        assert_eq!(alarms_of(&|_| {}, &|picture| picture.disk_free_megabytes = 10.0), ["video disk low"]);
        assert_eq!(alarms_of(&|sound| sound.rolled_at = sound.rolled_at.map(|sample| sample + 4800), &|_| {}), ["timecodes differ: audio started +100 ms from the boundary"]);
    }

    #[test]
    fn a_video_that_stands_still_or_falls_behind_raises_an_alarm() {
        let recorder = stand_in(1.0);
        let mut take = started(&recorder, Instant::now());
        for seconds in 1..=8 {
            take.watch(&audio(&take), &video_at(&recorder, seconds), take.start_at + Duration::from_secs(seconds));
        }
        for seconds in 9..=18 {
            take.watch(&audio(&take), &video_at(&recorder, 8), take.start_at + Duration::from_secs(seconds));
        }
        assert_eq!(take.alarms[0], "timecodes differ: video is 3.0 s behind");
        assert!(take.alarms.contains(&"video file stopped growing".to_string()), "{:?}", take.alarms);
    }

    #[test]
    fn a_format_that_cannot_be_read_while_growing_is_told() {
        let recorder = stand_in(1.0);
        recorder.video.borrow_mut().readable_while_recording = false;
        recorder.video.borrow_mut().format = "mp4".into();
        let take = Take::new(0, "25", &recorder.read().unwrap(), Instant::now());
        assert!(take.alarms[0].starts_with("video format mp4 cannot be read"), "{:?}", take.alarms);
    }

    #[test]
    fn the_replay_cameras_that_record_are_named_and_watched() {
        let recorder = stand_in(1.0);
        let camera = |number: u32, recording: bool| Camera { number, label: format!("CAM {number}"), recording, write_error: String::new() };
        let mut take = started(&recorder, Instant::now());
        take.note_replay_cameras(Some(vec![camera(1, true), camera(2, false), camera(3, true)]));
        assert_eq!(take.json()["replay_cameras"], json!(["CAM 1", "CAM 3"]));
        // Before the start boundary has passed, nothing is checked.
        let mut waiting = take.clone();
        waiting.phase = Phase::Waiting;
        waiting.watch_replay(None);
        assert!(waiting.alarms.is_empty(), "{:?}", waiting.alarms);
        // A camera that did not record at the key press is not part of the take.
        take.watch_replay(Some(vec![camera(1, true), camera(3, true)]));
        assert!(take.alarms.is_empty(), "{:?}", take.alarms);
        let full = Camera { write_error: "disk full".into(), ..camera(3, true) };
        take.watch_replay(Some(vec![camera(1, false), full]));
        take.watch_replay(None);
        assert_eq!(take.alarms, ["replay camera CAM 1 stopped", "replay camera CAM 3 stopped: disk full", "replay stopped answering"]);
        // Two cameras with one label are told apart by their numbers.
        let wide = |number: u32, recording: bool| Camera { label: "WIDE".into(), ..camera(number, recording) };
        let mut twins = started(&stand_in(1.0), Instant::now());
        twins.note_replay_cameras(Some(vec![wide(1, false), wide(2, true)]));
        twins.watch_replay(Some(vec![wide(1, false), wide(2, true)]));
        assert!(twins.alarms.is_empty(), "{:?}", twins.alarms);
        twins.watch_replay(Some(vec![wide(1, true), wide(2, false)]));
        assert_eq!(twins.alarms, ["replay camera WIDE stopped"]);
        // No replay: nothing is named and nothing is watched.
        let mut alone = started(&stand_in(1.0), Instant::now());
        alone.note_replay_cameras(None);
        alone.watch_replay(None);
        assert!(alone.alarms.is_empty() && alone.json()["replay_cameras"] == json!([]));
    }

    #[test]
    fn a_reply_of_the_replay_is_read_only_when_it_is_reachable() {
        let reply = json!({"link": {"online": true}, "cameras": [{"n": 1, "label": "CAM 1", "recording": true, "write_error": ""}]});
        assert_eq!(cameras_of(&reply).map(|cameras| (cameras.len(), cameras[0].recording)), Some((1, true)));
        assert!(cameras_of(&json!({"link": {"online": false}, "cameras": []})).is_none());
        assert_eq!(cameras_of_answer(Some(Ok(wbs_plugin::json_reply(&reply)))).map(|cameras| cameras[0].number), Some(1));
        assert!(cameras_of_answer(None).is_none());
    }

    /// The key against the machine's own state: the audio is armed on the boundary, rolls and stops on the exact sample.
    #[test]
    fn the_key_arms_the_audio_on_the_boundary() {
        let recorder = stand_in(1.0);
        {
            let mut sprockets = lock(state());
            sprockets.mode = Mode::Off;
            sprockets.follow_mix = false;
            sprockets.now = 2_000 * RATE_SAMPLES + 11;
            sprockets.tracks[0].arm = true;
        }
        press_record(&recorder).unwrap();
        assert!(press_record(&recorder).is_err(), "one take at a time");
        let start = copy().unwrap().start();
        {
            let mut sprockets = lock(state());
            assert!(sprockets.mode == Mode::Wait);
            sprockets.gate(start - 1, (start - 1) % DAY);
            assert!(sprockets.mode == Mode::Wait);
            sprockets.gate(start, start % DAY);
            assert!(sprockets.mode == Mode::Roll);
            assert_eq!(sprockets.rolled_at, Some(start));
            sprockets.now = start + RATE_SAMPLES;
        }
        // As if the start boundary had passed.
        lock(take()).as_mut().unwrap().start_at = Instant::now();
        assert!(step(&recorder, false));
        press_stop();
        let stop = copy().unwrap().stop.unwrap();
        {
            let mut sprockets = lock(state());
            sprockets.gate(stop - 1, (stop - 1) % DAY);
            assert!(sprockets.mode == Mode::Roll);
            sprockets.gate(stop, stop % DAY);
            assert!(sprockets.mode == Mode::Off);
            sprockets.tracks[0].arm = false;
        }
        lock(take()).as_mut().unwrap().stop_at = Some(Instant::now());
        assert!(!step(&recorder, false));
        assert_eq!(*recorder.keys.borrow(), ["rec", "stop"]);
        assert_eq!(status()["running"], json!(false));

        // A stop before the boundary cancels; a stop after the audio began stops the audio on a boundary.
        let recorder = stand_in(1.0);
        lock(state()).tracks[0].arm = true;
        let start = press_record(&recorder).unwrap();
        press_stop();
        assert!(copy().unwrap().phase == Phase::Done && lock(state()).mode == Mode::Off);
        assert!(recorder.keys.borrow().is_empty(), "a cancelled take sends nothing");
        let start_again = press_record(&recorder).unwrap();
        assert!(start_again >= start);
        lock(state()).gate(start_again, start_again % DAY);
        press_stop();
        assert!(copy().unwrap().phase == Phase::Stopping && lock(state()).stop_at.is_some());
        lock(take()).as_mut().unwrap().stop_at = Some(Instant::now());
        assert!(!step(&recorder, false));
        let mut sprockets = lock(state());
        (sprockets.mode, sprockets.stop_at, sprockets.tracks[0].arm) = (Mode::Off, None, false);
        drop(sprockets);

        // The replay is read beside the take, and an alarm that it raises while a step runs stays.
        let recorder = stand_in(1.0);
        let camera = Camera { number: 1, label: "CAM 1".into(), recording: true, write_error: String::new() };
        *recorder.cameras.borrow_mut() = Some(vec![camera.clone()]);
        lock(state()).tracks[0].arm = true;
        let start = press_record(&recorder).unwrap();
        assert!(step_replay(&recorder, start, true));
        assert_eq!(status()["replay_cameras"], json!(["CAM 1"]));
        lock(take()).as_mut().unwrap().start_at = Instant::now();
        assert!(step(&recorder, false));
        *recorder.cameras.borrow_mut() = Some(vec![Camera { recording: false, ..camera }]);
        assert!(step(&Meanwhile(&recorder, start), true));
        let alarms = copy().unwrap().alarms;
        assert!(alarms.contains(&"replay camera CAM 1 stopped".to_string()), "{alarms:?}");
        *lock(take()) = None;
        assert!(!step_replay(&recorder, start, false), "no take: the replay's thread ends");
        let mut sprockets = lock(state());
        (sprockets.mode, sprockets.start_at, sprockets.tracks[0].arm) = (Mode::Off, None, false);
    }

    /// A recorder during whose answer the replay's thread runs once.
    struct Meanwhile<'a>(&'a StandIn, u64);

    impl Recorder for Meanwhile<'_> {
        fn read(&self) -> Result<Video, String> {
            step_replay(self.0, self.1, false);
            self.0.read()
        }
        fn key(&self, key: &str) -> Result<Video, String> {
            self.0.key(key)
        }
        fn cameras(&self) -> Option<Vec<Camera>> {
            self.0.cameras()
        }
    }
}

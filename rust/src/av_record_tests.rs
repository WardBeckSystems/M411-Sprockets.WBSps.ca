// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The tests of av_record.rs, in their own file so that both stay readable.

use super::*;
use std::cell::RefCell;

/// A video recorder that answers from a value and keeps the keys it was sent.
struct StandIn {
    video: RefCell<Video>,
    keys: RefCell<Vec<String>>,
    cameras: RefCell<Option<Vec<Camera>>>,
    /// The time left on the replay's disk, in minutes; negative when unknown.
    replay_disk_left_minutes: std::cell::Cell<f64>,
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
    fn replay(&self) -> Option<Replay> {
        self.cameras.borrow().clone().map(|cameras| Replay { cameras, disk_left_minutes: self.replay_disk_left_minutes.get() })
    }
}

fn stand_in(command_milliseconds: f64) -> StandIn {
    let video = Video { online: true, frames_per_second: 25.0, format: "mkv".into(), readable_while_recording: true, disk_free_megabytes: 100_000.0, command_milliseconds, ..Default::default() };
    StandIn { video: RefCell::new(video), keys: RefCell::new(Vec::new()), cameras: RefCell::new(None), replay_disk_left_minutes: std::cell::Cell::new(-1.0) }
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
    Audio { rolling: true, rolled_at: Some(take.start), open_file: Some("/audio/take.wav".into()), open_identifier: Some(Uuid::nil()), write_error: String::new(), free_seconds: Some(10_000.0) }
}

/// The video as it looks `seconds` into the take, one second behind the clock in its length.
fn video_at(recorder: &StandIn, seconds: u64) -> Result<Video, String> {
    let mut video = recorder.read().unwrap();
    video.duration_milliseconds = (seconds * 1000).saturating_sub(1000) as f64;
    Ok(video)
}

/// The metadata of a take still leads to its audio after the audio got another name in another folder.
#[test]
fn a_renamed_audio_file_is_found_from_the_metadata() {
    let folder = crate::identity::tests::Folder::new("metadata");
    let (wave, identifier, _) = crate::engine::record_take(&folder.0.join("bin"), 480);
    let recorder = stand_in(3.0);
    let mut take = started(&recorder, Instant::now());
    let audio = Audio { open_file: Some(wave.to_string_lossy().into_owned()), open_identifier: Some(identifier), ..audio(&take) };
    take.watch(&audio, &video_at(&recorder, 2), take.start_at + Duration::from_secs(2));
    take.write_metadata();
    let metadata: Value = serde_json::from_str(&std::fs::read_to_string(format!("{}.av.json", wave.display())).unwrap()).unwrap();
    let renamed = folder.0.join("scene 4.wav");
    std::fs::rename(&wave, &renamed).unwrap();
    let reference = Uuid::parse_str(metadata["audio_uuid"].as_str().unwrap()).unwrap();
    assert_eq!(crate::find(reference, std::slice::from_ref(&folder.0)), [renamed]);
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
    // A reply with no disk time (an older X751) is "unknown", not "low".
    assert_eq!(replay_of_answer(Some(Ok(wbs_plugin::json_reply(&reply)))).map(|replay| (replay.cameras[0].number, replay.disk_left_minutes)), Some((1, -1.0)));
    let timed = json!({"link": {"online": true}, "cameras": [], "disk_left_min": 42.5});
    assert_eq!(replay_of(&timed).map(|replay| replay.disk_left_minutes), Some(42.5));
    assert!(replay_of_answer(None).is_none());
}

/// The replay's disk raises the alarm one time, only while the take records, and only when the take has a camera of
/// the replay; a time the replay does not know is left alone.
#[test]
fn a_low_replay_disk_raises_an_alarm() {
    let recorder = stand_in(1.0);
    let camera = Camera { number: 1, label: "CAM 1".into(), recording: true, write_error: String::new() };
    let mut take = started(&recorder, Instant::now());
    take.watch_replay_disk(3.0);
    assert!(take.alarms.is_empty(), "no camera of the replay is in the take: {:?}", take.alarms);
    take.note_replay_cameras(Some(vec![camera]));
    for minutes in [-1.0, 10.0, 600.0] {
        take.watch_replay_disk(minutes);
    }
    assert!(take.alarms.is_empty(), "{:?}", take.alarms);
    let mut waiting = take.clone();
    waiting.phase = Phase::Waiting;
    waiting.watch_replay_disk(3.0);
    assert!(waiting.alarms.is_empty(), "{:?}", waiting.alarms);
    take.watch_replay_disk(9.9);
    take.watch_replay_disk(0.0);
    assert_eq!(take.alarms, ["replay disk low"]);
}

/// The replay's own thread checks its disk at each later reading: no alarm while the time is unknown, one when it is low.
/// A part of `the_key_arms_the_audio_on_the_boundary`, which holds the take that this reads.
fn the_replay_disk_is_checked_at_each_later_reading(recorder: &StandIn, start: u64) {
    assert!(step_replay(recorder, start, false));
    assert_eq!(status()["alarms"], json!([]));
    recorder.replay_disk_left_minutes.set(2.0);
    assert!(step_replay(recorder, start, false));
    assert_eq!(status()["alarms"], json!(["replay disk low"]));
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
    the_replay_disk_is_checked_at_each_later_reading(&recorder, start);
    *recorder.cameras.borrow_mut() = Some(vec![Camera { recording: false, ..camera }]);
    assert!(step(&Meanwhile(&recorder, start), true));
    let alarms = copy().unwrap().alarms;
    assert!(alarms.contains(&"replay camera CAM 1 stopped".to_string()) && alarms.contains(&"replay disk low".to_string()), "{alarms:?}");
    *lock(take()) = None;
    assert!(!step_replay(&recorder, start, false), "no take: the replay's thread ends");
    let mut sprockets = lock(state());
    (sprockets.mode, sprockets.start_at, sprockets.tracks[0].arm) = (Mode::Off, None, false);
    drop(sprockets);

    the_key_runs_its_threads_over_the_routes();
}

/// The X757 recorder and the replay as routes of the plugin registry. Why: `key` reaches them only there.
#[derive(Default)]
struct RouteStandIn {
    keys: Mutex<Vec<String>>,
    replay_reads: std::sync::atomic::AtomicUsize,
}

impl wbs_plugin::Plugin for RouteStandIn {
    fn name(&self) -> &'static str {
        "route-stand-in"
    }
    fn get(&self, path: &str, _query: &str) -> Option<wbs_plugin::RouteResult> {
        match path {
            "/api/x-record" => Some(Ok(wbs_plugin::json_reply(&json!({"link": {"online": true}, "readable_while_recording": true})))),
            "/api/x-iso" => {
                self.replay_reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Some(Ok(wbs_plugin::json_reply(&json!({"link": {"online": true}, "cameras": [{"n": 1, "label": "CAM 1", "recording": true}]}))))
            }
            _ => None,
        }
    }
    fn post(&self, path: &str, body: &str) -> Option<wbs_plugin::RouteResult> {
        if path != "/api/x-record" {
            return None;
        }
        let key = serde_json::from_str::<Value>(body).ok()?["key"].as_str()?.to_string();
        let recording = key == "rec";
        lock(&self.keys).push(key);
        Some(Ok(wbs_plugin::json_reply(&json!({"link": {"online": true}, "recording": recording}))))
    }
}

/// Waits some seconds at most for a condition that a thread of the take makes true.
fn wait_for(what: &str, condition: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !condition() {
        assert!(Instant::now() < deadline, "no {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// `key` itself: its two threads send the video keys and read the replay over the routes. A part of the test above,
/// because both use the one take of this process.
fn the_key_runs_its_threads_over_the_routes() {
    let routes: &'static RouteStandIn = Box::leak(Box::default());
    wbs_plugin::register(routes);
    lock(state()).tracks[0].arm = true;
    key(true).unwrap();
    wait_for("video start", || *lock(&routes.keys) == ["rec"]);
    wait_for("replay camera", || status()["replay_cameras"] == json!(["CAM 1"]));
    wait_for("second reading of the replay", || routes.replay_reads.load(std::sync::atomic::Ordering::SeqCst) >= 2);
    key(false).unwrap();
    wait_for("video stop", || *lock(&routes.keys) == ["rec", "stop"]);
    wait_for("end of the take", || status()["running"] == json!(false));
    let mut sprockets = lock(state());
    (sprockets.mode, sprockets.start_at, sprockets.stop_at, sprockets.tracks[0].arm) = (Mode::Off, None, None, false);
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
    fn replay(&self) -> Option<Replay> {
        self.0.replay()
    }
}

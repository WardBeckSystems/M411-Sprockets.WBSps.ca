// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The blocks of the audio thread in a run that is the same each time: each sample of the record head, of the play head
//! and of the files, compared with `tests/golden/recorded-blocks.json` (XTM (Ward-Beck XTM console) issue 301).
//!
//! The test gives the clock and the timecode. Each run is in a process of its own, because the machine and its flows are
//! one for the process.
//!
//! A meant change of the sound: `WBS_GOLDEN_BLESS=1 cargo test -p wbs-sprockets recorded`, then commit the file.

use super::super::outbox::{give_back, ROOM};
use super::*;
use serde_json::{json, Map, Value};
use std::sync::mpsc::Receiver;
use wbs_pass_proof::{Noise, Recording, TestClock};
use wbs_rackio::opener::Desk;

/// The samples of one pass: 5 milliseconds at 48 kHz.
const STEP_FRAMES: usize = 240;
/// Set in the process that `in_its_own_process` starts.
const CHILD: &str = "WBS_SPROCKETS_RECORDING_TEST_CHILD";

/// Runs `body` in a new process of this test program that runs the test `name` of the engine only, with its settings in
/// a folder of its own.
pub(super) fn in_its_own_process(name: &str, body: fn()) {
    if std::env::var_os(CHILD).is_some() {
        return body();
    }
    let folder = std::env::temp_dir().join(format!("{}-{}", name.replace("::", "-"), std::process::id()));
    std::fs::create_dir_all(&folder).expect("the folder of the test");
    let output = std::process::Command::new(std::env::current_exe().expect("this program"))
        .args([&format!("engine::{name}"), "--exact", "--nocapture"])
        .env(CHILD, "1")
        .env("HOME", &folder)
        .env("XDG_STATE_HOME", &folder)
        .env("XDG_CONFIG_HOME", &folder)
        .output()
        .expect("the child process runs");
    let _ = std::fs::remove_dir_all(&folder);
    let text = String::from_utf8_lossy(&output.stdout).into_owned() + &String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success() && text.contains("1 passed"), "{text}");
}

/// Makes a machine on the clock of the test, and gives what goes to its writer thread. No thread opens its inputs: the test
/// does the looks.
pub(super) fn recorder() -> (Recorder, Receiver<Command>) {
    let (sender, commands) = std::sync::mpsc::sync_channel(ROOM);
    (Recorder::new(sender, TestClock::now, Opener::new(MOST_TRACKS)), commands)
}

/// The machine with its sources, driven by the test.
struct Booth {
    recorder: Recorder,
    desk: Arc<Desk>,
    clerk: TrackClerk,
    commands: Receiver<Command>,
    voice: Noise,
    music: Noise,
    recording: Recording,
    /// The timecode of the next pass.
    time: u64,
    pass: usize,
    /// The files that were opened and closed, and the sum of the bytes of each.
    files: Vec<Value>,
}

impl Booth {
    /// Makes the machine as new, at half a second before a cut of the files, and the flows "test-voice" and "test-music".
    fn new() -> Booth {
        *lock(state()) = Sprockets::fresh();
        TestClock::start_again();
        let (voice, music) = (Noise::new("test-voice", 1, 0.3), Noise::new("test-music", 2, 0.2));
        let (recorder, commands) = recorder();
        let desk = recorder.opener.desk();
        let mut recording = Recording::new(FLOW);
        recording.follow();
        Booth { recorder, desk, clerk: TrackClerk::default(), commands, voice, music, recording, time: DAY * 20_000 + CHUNK * 7 - RATE_SAMPLES / 2, pass: 0, files: Vec::new() }
    }

    /// Does one look of the opener thread.
    fn look(&mut self) {
        self.desk.look(TestClock::now(), &mut self.clerk);
    }

    /// Changes the machine as the routes do, and lets the threads take the change.
    fn change(&mut self, change: impl FnOnce(&mut Sprockets)) {
        {
            let mut sprockets = lock(state());
            change(&mut sprockets);
            sprockets.dirty = true;
        }
        self.recorder.reopen();
        self.look();
        self.recorder.reopen();
        // A new flow of the play head is made now, not in the next pass: its place is then the recording's from the start.
        let track_count = lock(state()).tracks.len();
        self.recorder.film.follow_width(track_count);
        self.recording.follow();
    }

    /// Does `passes` recorded passes. The sources rest one pass in seven and give its samples on the next, when they run.
    fn run(&mut self, passes: usize, runs: bool) {
        for _pass in 0..passes {
            TestClock::advance(Duration::from_millis(5));
            self.pass += 1;
            if runs && !self.pass.is_multiple_of(7) {
                let frame_count = if self.pass % 7 == 1 { 2 * STEP_FRAMES } else { STEP_FRAMES };
                self.voice.write(frame_count);
                self.music.write(frame_count);
            }
            // The clock owes one block more in each eleventh pass.
            let frame_count = if self.pass.is_multiple_of(11) { 2 * STEP_FRAMES } else { STEP_FRAMES };
            self.recorder.reopen();
            self.recorder.run_samples(self.time, frame_count, Follow::On);
            self.time += frame_count as u64;
            self.recording.take();
            self.take_commands();
            self.look();
        }
    }

    /// Takes what went to the writer thread.
    fn take_commands(&mut self) {
        for command in self.commands.try_iter() {
            match command {
                Command::Open { id, sidecar, .. } => self.files.push(json!({"id": id, "tracks": sidecar["tracks"].as_array().map(Vec::len), "bytes": 0, "digest": 0xcbf2_9ce4_8422_2325u64, "closed": false})),
                Command::Data { id, bytes } => {
                    let file = file_of(&mut self.files, id);
                    let before = file["digest"].as_u64().expect("the digest");
                    file["digest"] = json!(bytes.iter().fold(before, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3)));
                    file["bytes"] = json!(file["bytes"].as_u64().expect("the count") + bytes.len() as u64);
                    give_back(bytes);
                }
                Command::Close { id } => file_of(&mut self.files, id)["closed"] = json!(true),
            }
        }
    }

    /// Gives what was written until now, and what GET /api/sprockets tells of the tracks and the film.
    fn result(&self) -> Value {
        let status = crate::status();
        // As text: no reading of numbers can change it.
        json!({"flows": self.recording.digests(), "files": json!(self.files).to_string(), "tracks": status["tracks"].to_string(), "film": status["film"].to_string(), "timecode": status["tc"], "state": status["state"], "error": status["error"]})
    }
}

/// Gives the file with the number `id`.
fn file_of(files: &mut [Value], id: u64) -> &mut Value {
    files.iter_mut().find(|file| file["id"] == json!(id)).expect("a file is opened before it gets data")
}

/// Runs the machine through its changes and compares each part with the golden file.
fn the_run_is_the_recorded_one() {
    let mut results = Map::new();
    let mut booth = Booth::new();
    booth.change(|_| {});
    booth.run(20, true);
    results.insert("no input".into(), booth.result());

    booth.change(|sprockets| {
        (sprockets.tracks[0].flow, sprockets.tracks[1].flow, sprockets.tracks[2].flow) = ("test-voice".into(), "test-music".into(), "test-music".into());
        (sprockets.tracks[1].channel, sprockets.tracks[1].gain_decibels, sprockets.tracks[1].low_decibels, sprockets.tracks[1].high_decibels) = (2, 6.0, 3.0, -4.0);
        (sprockets.tracks[2].scratch, sprockets.tracks[2].gap_decibels) = (true, 2.0);
    });
    booth.run(60, true);
    results.insert("three tracks".into(), booth.result());

    // The files are cut in this part, and the old one goes on for its tail.
    booth.change(|sprockets| {
        (sprockets.tracks[0].arm, sprockets.tracks[1].arm) = (true, true);
        sprockets.mode = Mode::Roll;
    });
    booth.run(300, true);
    results.insert("captured".into(), booth.result());

    booth.change(|sprockets| {
        sprockets.tracks[2].arm = true;
        sprockets.film.offset_perforations = 3;
        sprockets.frame_rate = "25".into();
    });
    booth.run(30, true);
    booth.run(30, false);
    booth.run(30, true);
    booth.change(|sprockets| sprockets.mode = Mode::Off);
    booth.run(10, true);
    results.insert("another track, a rest, the end".into(), booth.result());

    // The writer makes its flow again, wider; the machine gets other tracks, one with no flow of that name.
    let before = std::mem::replace(&mut booth.music, Noise::new("test-music", 4, 0.2));
    before.flow.close();
    booth.run(5, true);
    booth.change(|sprockets| {
        sprockets.tracks.truncate(4);
        sprockets.tracks[3].flow = "test-missing".into();
    });
    booth.run(60, true);
    results.insert("made again".into(), booth.result());

    booth.recording.write_file();
    let golden = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/recorded-blocks.json");
    Recording::check(&golden, &Value::Object(results));
}

#[test]
fn the_recorded_blocks_are_the_same() {
    in_its_own_process("recording_tests::the_recorded_blocks_are_the_same", the_run_is_the_recorded_one);
}

/// The same run on a thread that says that it is an audio thread. Why: wbs_mxl leaves its file work to another thread then,
/// and that must not change a sample.
#[test]
fn an_audio_thread_records_the_same_blocks() {
    in_its_own_process("recording_tests::an_audio_thread_records_the_same_blocks", || {
        wbs_rackio::real_time::declare_audio_thread();
        the_run_is_the_recorded_one();
    });
}

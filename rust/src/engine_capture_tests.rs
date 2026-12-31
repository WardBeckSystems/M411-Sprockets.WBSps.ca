// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! A capture whose sources go away and return: no sample of the file is lost or moved, and a warm pass allocates nothing
//! and opens no file (XTM (Ward-Beck XTM console) issue 301).
//!
//! Each sample of a source says which sample of the timecode it is, so the file shows where each one came to.

use super::super::outbox::give_back;
use super::recording_tests::{in_its_own_process, recorder};
use super::*;
use std::ops::RangeInclusive;
use std::sync::mpsc::Receiver;
use wbs_pass_proof::{watch, Counting, Found, Noise, TestClock};
use wbs_rackio::opener::Desk;

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The samples of one pass: 5 milliseconds at 48 kHz.
const STEP_FRAMES: usize = 240;
/// The sample at which the captures start. No file is cut soon after it.
const START: u64 = DAY * 20_000 + RATE_SAMPLES;
/// The samples after which the values of a source come again. Why: a prime number, so no step of the run hides a move.
const TURN: u64 = 4093;

/// Gives the value of a source at sample `time`: never silence.
fn value_at(time: u64) -> f64 {
    (time % TURN + 1) as f64 / 8192.0
}

/// Makes the flow `id` and its first ring.
fn source(id: &str) -> Noise {
    Noise::new(id, 1, 0.0)
}

/// The machine in a capture of two tracks: "test-steady" runs all the time, "test-guest" goes away and returns.
struct Capture {
    recorder: Recorder,
    desk: Arc<Desk>,
    clerk: TrackClerk,
    commands: Receiver<Command>,
    steady: Noise,
    guest: Option<Noise>,
    /// The bytes of the file.
    file: Vec<u8>,
    /// The number of files that were opened.
    files: usize,
}

impl Capture {
    /// Starts the capture at `START`, with both sources open.
    fn start() -> Capture {
        *lock(state()) = Sprockets::fresh();
        TestClock::start_again();
        let (steady, guest) = (source("test-steady"), Some(source("test-guest")));
        let (mut recorder, commands) = recorder();
        recorder.time = START;
        {
            let mut sprockets = lock(state());
            for (track, flow) in sprockets.tracks.iter_mut().zip(["test-steady", "test-guest"]) {
                (track.flow, track.arm) = (flow.into(), true);
            }
            sprockets.mode = Mode::Roll;
        }
        let desk = recorder.opener.desk();
        let mut capture = Capture { recorder, desk, clerk: TrackClerk::default(), commands, steady, guest, file: Vec::with_capacity(1 << 22), files: 0 };
        capture.recorder.reopen();
        capture.look();
        capture
    }

    /// Does one look of the opener thread.
    fn look(&mut self) {
        self.desk.look(TestClock::now(), &mut self.clerk);
    }

    /// The sources that run write `frame_count` samples from sample `time`.
    fn write(&self, time: u64, frame_count: usize) {
        let block: Vec<f64> = (time..time + frame_count as u64).map(value_at).collect();
        for flow in [Some(&self.steady), self.guest.as_ref()].into_iter().flatten().map(|source| &source.flow) {
            wbs_mxl::write_planar(flow, std::slice::from_ref(&block));
        }
    }

    /// Does one pass of `frame_count` samples, then the look of the opener thread.
    fn pass(&mut self, frame_count: usize) {
        self.recorder.reopen();
        self.recorder.run_samples(self.recorder.time, frame_count, Follow::On);
        self.take_commands();
        self.look();
    }

    /// Does `passes` passes. Each source writes its samples of the pass first.
    fn run(&mut self, passes: usize) {
        for _pass in 0..passes {
            TestClock::advance(PASS_PERIOD);
            self.write(self.recorder.time, STEP_FRAMES);
            self.pass(STEP_FRAMES);
        }
    }

    fn take_commands(&mut self) {
        for command in self.commands.try_iter() {
            match command {
                Command::Open { .. } => self.files += 1,
                Command::Data { bytes, .. } => {
                    self.file.extend(&bytes);
                    give_back(bytes);
                }
                Command::Close { .. } => {}
            }
        }
    }

    /// The guest ends and closes its flow.
    fn close_guest(&mut self) {
        self.guest.take().expect("the guest").flow.close();
    }

    /// Gives where track `track_index` of the file is silent, in passes from the start of the capture.
    ///
    /// It fails for a sample that is not silent and is not `delay` samples after its time, and for a file that is not as
    /// long as the capture.
    fn silent_passes(&self, track_index: usize, delay: u64) -> Vec<RangeInclusive<usize>> {
        assert_eq!(self.files, 1, "one file from start to end");
        let frame_count = (self.recorder.time - START) as usize;
        assert_eq!(self.file.len(), frame_count * 2 * 3, "each sample of the capture is in the file");
        let mut silent: Vec<RangeInclusive<usize>> = Vec::new();
        for (sample_index, frame) in self.file.chunks_exact(6).enumerate() {
            let bytes = &frame[3 * track_index..];
            let value = f64::from(i32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0])) / 8_388_607.0;
            let pass = sample_index / STEP_FRAMES;
            if value != 0.0 {
                let wanted = value_at(START + sample_index as u64 - delay);
                assert!((value - wanted).abs() < 1e-5, "track {track_index}, sample {sample_index}: {value} and not {wanted}");
                assert!(silent.last().is_none_or(|last| *last.end() < pass), "pass {pass} is silent in part");
            } else if silent.last().is_none_or(|last| *last.end() + 1 < pass) {
                silent.push(pass..=pass);
            } else {
                let start = silent.pop().map_or(pass, |last| *last.start());
                silent.push(start..=pass);
            }
        }
        silent
    }
}

/// Runs `body` as the test `name` of this file, in a process of its own.
fn alone(name: &str, body: fn()) {
    in_its_own_process(&format!("capture_tests::{name}"), body);
}

/// The guest closes its flow and makes it again under the same name, 40 passes later.
#[test]
fn a_source_that_returns_is_recorded_again() {
    alone("a_source_that_returns_is_recorded_again", || {
        let mut capture = Capture::start();
        capture.run(20);
        capture.close_guest();
        capture.run(40);
        capture.guest = Some(source("test-guest"));
        capture.run(100);
        assert_eq!(capture.silent_passes(0, 0), [], "the other track");
        // The opener thread looks each 100 milliseconds, 20 passes, in the first second.
        let silent = capture.silent_passes(1, 0);
        assert!(silent.len() == 1 && *silent[0].start() == 20 && *silent[0].end() < 60 + 20, "{silent:?}");
    });
}

/// The guest makes its flow again between two passes: only the pass that finds it is silent.
#[test]
fn a_source_that_is_made_again_at_once_loses_one_pass() {
    alone("a_source_that_is_made_again_at_once_loses_one_pass", || {
        let mut capture = Capture::start();
        for _time in 0..3 {
            capture.run(20);
            capture.guest = Some(source("test-guest"));
        }
        capture.run(20);
        assert_eq!(capture.silent_passes(0, 0), [], "the other track");
        assert_eq!(capture.silent_passes(1, 0), [20..=20, 40..=40, 60..=60]);
    });
}

/// The guest was away for longer than a second, and the audio thread stalls for half a second while it is back.
#[test]
fn a_stall_of_the_audio_thread_loses_nothing() {
    alone("a_stall_of_the_audio_thread_loses_nothing", || {
        let mut capture = Capture::start();
        capture.run(10);
        capture.close_guest();
        capture.run(300);
        capture.guest = Some(source("test-guest"));
        capture.run(210);
        let stall = RATE as usize / 2;
        TestClock::advance(Duration::from_millis(500));
        capture.write(capture.recorder.time, stall);
        capture.pass(stall);
        capture.run(20);
        assert_eq!(capture.silent_passes(0, 0), [], "the other track");
        let silent = capture.silent_passes(1, 0);
        assert!(silent.len() == 1 && *silent[0].start() == 10 && *silent[0].end() < 310 + 200, "{silent:?}");
    });
}

/// The sources run one pass ahead, so one pass waits in each input when the guest closes its flow. It is recorded too.
#[test]
fn the_last_samples_of_a_source_that_goes_away_are_recorded() {
    alone("the_last_samples_of_a_source_that_goes_away_are_recorded", || {
        let mut capture = Capture::start();
        // The first pass takes the readers. What is written after it waits one pass from now on.
        capture.run(1);
        capture.write(START + STEP_FRAMES as u64, STEP_FRAMES);
        for _pass in 0..10 {
            TestClock::advance(PASS_PERIOD);
            capture.write(capture.recorder.time + STEP_FRAMES as u64, STEP_FRAMES);
            capture.pass(STEP_FRAMES);
        }
        capture.close_guest();
        for _pass in 0..10 {
            TestClock::advance(PASS_PERIOD);
            capture.write(capture.recorder.time + STEP_FRAMES as u64, STEP_FRAMES);
            capture.pass(STEP_FRAMES);
        }
        // 11 passes were heard before the close, and pass 11 is what waited.
        assert_eq!(capture.silent_passes(1, 0), [12..=20]);
        assert_eq!(capture.silent_passes(0, 0), []);
    });
}

/// Longer than a second of real time, with a guest that goes and returns, and with the pass of the real clock.
#[test]
fn a_warm_pass_allocates_nothing_and_opens_no_file() {
    alone("a_warm_pass_allocates_nothing_and_opens_no_file", || {
        let mut capture = Capture::start();
        capture.run(50);
        let check = |capture: &mut Capture, passes: usize, when: &str| {
            for pass in 0..passes {
                TestClock::advance(PASS_PERIOD);
                capture.write(capture.recorder.time, STEP_FRAMES);
                let found = watch(|| {
                    capture.recorder.reopen();
                    capture.recorder.run_samples(capture.recorder.time, STEP_FRAMES, Follow::On);
                });
                assert_eq!(found, Found::NOTHING, "{when}, pass {pass}");
                capture.take_commands();
                capture.look();
            }
        };
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(1200) {
            check(&mut capture, 20, "in a capture");
        }
        capture.close_guest();
        check(&mut capture, 250, "with a source that went away");
        capture.guest = Some(source("test-guest"));
        check(&mut capture, 250, "with a source that returned");
        assert!(lock(state()).tracks[1].peak > 0.0, "the source is heard again");
        lock(state()).mode = Mode::Off;
        capture.run(1);
        check(&mut capture, 100, "with no capture");
        capture.recorder.pass(); // the real clock owes all of the test until now
        for pass in 0..100 {
            std::thread::sleep(Duration::from_millis(1));
            let found = watch(|| {
                capture.recorder.pass();
            });
            assert_eq!(found, Found::NOTHING, "the pass of the thread, {pass}");
        }
    });
}

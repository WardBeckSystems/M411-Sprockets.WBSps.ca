// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! A source that goes away and returns in the middle of a capture: no sample of the file is lost or moved
//! (XTM (Ward-Beck XTM console) issue 301).
//!
//! Each sample of a source says which sample of the timecode it is, so the file shows where each one came to.

use super::recording_tests::in_its_own_process;
use super::*;
use std::ops::Range;
use std::sync::mpsc::Receiver;
use wbs_pass_proof::{Noise, TestClock};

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
        let (sender, commands) = std::sync::mpsc::channel();
        let mut recorder = Recorder::new(sender);
        recorder.time = START;
        {
            let mut sprockets = lock(state());
            for (track, flow) in sprockets.tracks.iter_mut().zip(["test-steady", "test-guest"]) {
                (track.flow, track.arm) = (flow.into(), true);
            }
            sprockets.mode = Mode::Roll;
        }
        recorder.reopen();
        Capture { recorder, commands, steady, guest, file: Vec::new(), files: 0 }
    }

    /// Does `passes` passes. Each source writes its samples of the pass first.
    fn run(&mut self, passes: usize) {
        for _pass in 0..passes {
            TestClock::advance(PASS_PERIOD);
            let start = self.recorder.time;
            let block: Vec<f64> = (start..start + STEP_FRAMES as u64).map(value_at).collect();
            for flow in [Some(&self.steady), self.guest.as_ref()].into_iter().flatten().map(|source| &source.flow) {
                wbs_mxl::write_planar(flow, std::slice::from_ref(&block));
            }
            self.recorder.reopen();
            self.recorder.run_samples(start, STEP_FRAMES, Follow::On);
            self.take_commands();
        }
    }

    fn take_commands(&mut self) {
        for command in self.commands.try_iter() {
            match command {
                Command::Open { .. } => self.files += 1,
                Command::Data { bytes, .. } => self.file.extend(bytes),
                Command::Close { .. } => {}
            }
        }
    }

    /// Gives where track `track_index` of the file is silent, in passes from the start of the capture.
    ///
    /// It fails for a sample that is not silent and is not at its place, and for a file that is not as long as the capture.
    fn silent_passes(&self, track_index: usize) -> Vec<Range<usize>> {
        assert_eq!(self.files, 1, "one file from start to end");
        let frame_count = (self.recorder.time - START) as usize;
        assert_eq!(self.file.len(), frame_count * 2 * 3, "each sample of the capture is in the file");
        let mut silent: Vec<Range<usize>> = Vec::new();
        for (sample_index, frame) in self.file.chunks_exact(6).enumerate() {
            let bytes = &frame[3 * track_index..];
            let value = f64::from(i32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0])) / 8_388_607.0;
            let pass = sample_index / STEP_FRAMES;
            if value != 0.0 {
                let wanted = value_at(START + sample_index as u64);
                assert!((value - wanted).abs() < 1e-5, "track {track_index}, sample {sample_index}: {value} and not {wanted}");
                assert!(silent.last().is_none_or(|last| last.end <= pass), "pass {pass} is silent in part");
            } else if silent.last().is_some_and(|last| last.end >= pass) {
                silent.last_mut().expect("a silence").end = pass + 1;
            } else {
                silent.push(pass..pass + 1);
            }
        }
        silent
    }
}

/// The guest closes its flow and makes it again under the same name, 40 passes later.
#[test]
fn a_source_that_returns_is_recorded_again() {
    in_its_own_process("capture_tests::a_source_that_returns_is_recorded_again", || {
        let mut capture = Capture::start();
        capture.run(20);
        capture.guest.take().expect("the guest").flow.close();
        capture.run(40);
        capture.guest = Some(source("test-guest"));
        capture.recorder.tries.now(); // the second between two looks is over
        capture.run(100);
        assert_eq!(capture.silent_passes(0), [], "the other track");
        // The pass that finds the new flow starts at its head.
        assert_eq!(capture.silent_passes(1), [20..61]);
    });
}

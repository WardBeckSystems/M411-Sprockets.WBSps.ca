// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The audio thread of SPROCKETS: it reads the inputs, applies GAIN, the equaliser trims and SCRATCH, writes the record
//! head flow, runs the FILM from the RECORD head to the PLAY head, and cuts the capture into files.
//!
//! Why a separate file: the audio loop is the largest job of the crate. lib.rs starts `worker`.

use super::broadcast_wave::{header_of, Command, Told};
use super::dsp::{Biquad, Scratch, Shape};
use super::identity::new_identifier;
use super::input::{Input, TrackClerk};
use super::outbox::{empty_block, Outbox};
use super::timecode::{date_of, moment_of, timecode_zone_offset, local_zone_offset, timecode_label, wall, Follow, Pace, RECORD_FRAME_RATE};
use super::{lock, state, FileRow, Mode, Sprockets, CHUNK, DAY, FILM_CHANNELS, FILM_FLOW, FILM_RING_SECONDS, FLOW, GAP_DECIBELS, MOST_CATCH_UP, MOST_TRACKS, OVERLAP, RATE_SAMPLES, RATE, Track, TRACKS};
use std::path::PathBuf;
use std::sync::mpsc::SyncSender;
use std::sync::Arc;
use std::time::{Duration, Instant};
use wbs_mxl::{engine, MxlFlow};
use wbs_rackio::block_loop::{self, BlockWorker, Every};
use wbs_rackio::opener::Opener;
use wbs_rackio::{Buffers, RING_SECONDS};

// ── the engine ───────────────────────────────────────────────────────────────────────────────────────────────────────

/// The time between two passes of the audio thread.
const PASS_PERIOD: Duration = Duration::from_millis(5);

/// A file that is being written: its id, the tracks it holds (by index), when it ends (the tail of an overlap), and its row in `files`.
struct Recording {
    id: u64,
    tracks: Vec<usize>,
    end: Option<u64>,
    /// Finds its row in `files`. Why not the path: the writer thread can give the file another name.
    identifier: uuid::Uuid,
    buffer: Vec<u8>,
}

/// Opens a file at sample `start_sample` for the `tracks` and adds its row to `files`. Why: a capture starts or a cut occurs.
fn open_file(sprockets: &mut Sprockets, commands: &mut Outbox, id: u64, start_sample: u64, tracks: Vec<usize>) -> Recording {
    let offset = timecode_zone_offset((start_sample / RATE_SAMPLES) as i64);
    let samples_of_day = ((start_sample as i64 + offset * RATE_SAMPLES as i64).rem_euclid(DAY as i64)) as u64;
    let timecode = timecode_label(samples_of_day, RECORD_FRAME_RATE);
    // The name and the day folder use the clock of this machine. The timecode in the file is UTC (Coordinated Universal Time).
    let local_offset = local_zone_offset((start_sample / RATE_SAMPLES) as i64);
    let date = date_of(start_sample, local_offset);
    let local_samples_of_day = ((start_sample as i64 + local_offset * RATE_SAMPLES as i64).rem_euclid(DAY as i64)) as u64;
    let names: Vec<String> = tracks.iter().map(|&track_index| {
        let track = &sprockets.tracks[track_index];
        let source = if track.label.is_empty() { track.flow.clone() } else { track.label.clone() };
        format!("TRK{} {}{}", track_index + 1, source, if track.channel == 0 { String::new() } else { format!(" ch{}", track.channel) })
    }).collect();
    // The name is the local time of day. The bext and iXML of the file have `TC UTC 100`.
    let clock = format!("{:02}-{:02}-{:02}", local_samples_of_day / RATE_SAMPLES / 3600, (local_samples_of_day / RATE_SAMPLES / 60) % 60, (local_samples_of_day / RATE_SAMPLES) % 60);
    let mut path = PathBuf::from(&sprockets.folder).join(&date).join(format!("{date} {clock}.wav"));
    let mut copy = 2;
    while path.exists() || sprockets.files.iter().any(|file| file.path == path.to_string_lossy()) {
        path = PathBuf::from(&sprockets.folder).join(&date).join(format!("{date} {clock} ({copy}).wav"));
        copy += 1;
    }
    let identifier = new_identifier(start_sample);
    // The writer thread puts the sidecar on the disk.
    let sidecar = super::mix_follow::sidecar(sprockets, &path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(), &timecode, start_sample, &tracks, &identifier);
    let header = header_of(&names, samples_of_day, &date, &timecode, RECORD_FRAME_RATE, &identifier, Told::Captured(&sidecar["capture_context"], &moment_of(start_sample, local_offset)));
    sprockets.files.push_front(FileRow { identifier, audio_checksum: None, read_only: None, path: path.to_string_lossy().into_owned(), timecode, tracks: tracks.len(), samples: 0, open: true });
    sprockets.files.truncate(12);
    commands.send(Command::Open { id, identifier, path, header, sidecar });
    Recording { id, tracks, end: None, identifier, buffer: empty_block() }
}

/// Sends the last data of a file, closes it and marks its row closed.
fn close_file(sprockets: &mut Sprockets, commands: &mut Outbox, recording: &mut Recording) {
    if !recording.buffer.is_empty() {
        commands.send(Command::Data { id: recording.id, bytes: std::mem::take(&mut recording.buffer) });
    }
    commands.send(Command::Close { id: recording.id });
    if let Some(file) = sprockets.files.iter_mut().find(|file| file.identifier == recording.identifier) {
        file.open = false;
    }
}

/// Makes and registers an MXL (Media eXchange Layer) output flow of `channel_count` channels.
fn output_flow(flow_id: &str, label: &str, channel_count: usize) -> Arc<MxlFlow> {
    let mxl_engine = engine();
    let flow = Arc::new(MxlFlow::new(&mxl_engine.shared_memory_base_folder(), &mxl_engine.domain_id(), flow_id, label, RATE, channel_count, RATE as usize * RING_SECONDS, 256, "rack"));
    wbs_mxl::register_flow(flow.clone());
    flow
}

/// Makes the flow of the record head, `track_count` tracks wide.
fn record_flow(track_count: usize) -> Arc<MxlFlow> {
    output_flow(FLOW, &format!("SPROCKETS record head (M411 ×{track_count})"), track_count)
}

/// Makes the flow of the play head, `channel_count` tracks wide.
fn play_flow(channel_count: usize) -> Arc<MxlFlow> {
    output_flow(FILM_FLOW, &format!("SPROCKETS play head ({channel_count} tracks)"), channel_count)
}

/// What one track keeps from pass to pass: its input, SCRATCH and the three equaliser trims.
struct TrackChain {
    input: Input,
    scratch_filter: Scratch,
    equalisers: [Biquad; 3],
}

impl TrackChain {
    /// Makes a track with no input and its filters at rest.
    fn new() -> TrackChain {
        TrackChain { input: Input::default(), scratch_filter: Scratch::new(), equalisers: [Biquad::default(); 3] }
    }

    /// Makes the samples of the track in `track_output`, which is silent: the input, GAIN, the equaliser trims, then
    /// SCRATCH. Sets the meters.
    fn run(&mut self, track: &mut Track, track_output: &mut [f64]) {
        let (channel, gain, scratch) = (track.channel, 10f64.powf(track.gain_decibels / 20.0), track.scratch);
        self.equalisers[0].tune(Shape::Low, 100.0, 0.7, track.low_decibels);
        self.equalisers[1].tune(Shape::High, 5000.0, 0.7, track.high_decibels);
        let gap = track.gap_decibels;
        self.equalisers[2].tune(Shape::Peak, 20000.0 - 10000.0 * gap / GAP_DECIBELS, 2.0, gap);
        self.input.take(channel, &mut track.inputs, track_output);
        let (mut peak, mut square_sum) = (0.0f64, 0.0f64);
        for sample in track_output.iter_mut() {
            let [low_shelf, high_shelf, gap_peak] = &mut self.equalisers;
            let equalised = gap_peak.run(high_shelf.run(low_shelf.run(*sample * gain)));
            let scratched = self.scratch_filter.run(equalised);
            *sample = if scratch { scratched } else { equalised };
            peak = peak.max(sample.abs());
            square_sum += *sample * *sample;
        }
        track.peak = peak;
        track.rms = (square_sum / track_output.len() as f64).sqrt();
    }
}

/// The FILM: what is on the loop, where the RECORD head is, and the flow of the PLAY head.
struct FilmHeads {
    out: Arc<MxlFlow>,
    channels: usize,
    loop_length: usize,
    film: Vec<Vec<f32>>,
    write: usize,
    /// The block that the PLAY head reads.
    play: Buffers<f64>,
}

impl FilmHeads {
    /// Makes an empty film with FILM_CHANNELS tracks.
    fn new() -> FilmHeads {
        let channels = FILM_CHANNELS;
        let out = play_flow(channels);
        let loop_length = FILM_RING_SECONDS * RATE as usize;
        FilmHeads { out, channels, loop_length, film: vec![vec![0.0; loop_length]; channels], write: 0, play: Buffers::new(channels) }
    }

    /// The RECORD head puts each channel on the film. The PLAY head reads it back after the offset, into its flow.
    fn run(&mut self, sprockets: &mut Sprockets, track_outputs: &[Vec<f64>], sample_count: usize) {
        let (samples_per_perforation, offset) = (sprockets.film.samples_per_perforation(&sprockets.frame_rate), sprockets.film.offset_perforations as f64);
        let delay = ((offset * samples_per_perforation).round() as usize).min(self.loop_length - MOST_CATCH_UP.min(self.loop_length / 2));
        self.follow_width(track_outputs.len().max(1));
        sprockets.film.tracks = self.channels;
        sprockets.film.input_peaks.clear();
        sprockets.film.input_peaks.extend(track_outputs.iter().map(|value| value.iter().fold(0.0f64, |most, sample| most.max(sample.abs()))));
        self.advance(track_outputs, delay, sample_count, &mut sprockets.film.output_peaks);
        sprockets.film.perforations_run += sample_count as f64 / samples_per_perforation;
        wbs_mxl::write_planar(&self.out, self.play.first(self.channels));
    }

    /// N tracks: the heads are as wide as the amplifiers. A new width makes a new film (and a new PLAY flow).
    fn follow_width(&mut self, want: usize) {
        if want != self.channels {
            self.channels = want;
            self.film = vec![vec![0.0; self.loop_length]; self.channels];
            self.out = play_flow(self.channels);
            wbs_log::information("sprockets", &format!("FILM: {}-track heads", self.channels));
        }
    }

    /// Moves the film `sample_count` samples. The PLAY head reads into `play`, and `output_peaks` gets the peak of each
    /// channel.
    fn advance(&mut self, track_outputs: &[Vec<f64>], delay: usize, sample_count: usize, output_peaks: &mut Vec<f64>) {
        let play = self.play.silent(self.channels, sample_count);
        output_peaks.clear();
        output_peaks.resize(self.channels, 0.0);
        for sample_index in 0..sample_count {
            let write_position = (self.write + sample_index) % self.loop_length;
            let read_position = (write_position + self.loop_length - delay) % self.loop_length;
            for channel_index in 0..self.channels {
                self.film[channel_index][write_position] = track_outputs.get(channel_index).map_or(0.0, |value| value[sample_index]) as f32;
                let value = self.film[channel_index][read_position] as f64;
                play[channel_index][sample_index] = value;
                output_peaks[channel_index] = output_peaks[channel_index].max(value.abs());
            }
        }
        self.write = (self.write + sample_count) % self.loop_length;
    }
}

/// The files of the capture: the one that is written, the tail of the overlap, and the id of the next one.
struct Takes {
    commands: Outbox,
    current: Option<Recording>,
    tail: Option<Recording>,
    next_id: u64,
}

impl Takes {
    /// Opens, cuts and closes the files at sample `sample_time`: IN and OUT, the 10-minute cuts, a change of the armed
    /// tracks, the end of the tail.
    fn cut(&mut self, sprockets: &mut Sprockets, sample_time: u64, samples_of_day: u64, armed: &[usize]) {
        let roll = sprockets.mode == Mode::Roll && !armed.is_empty();
        if !roll {
            if let Some(mut recording) = self.current.take() { close_file(sprockets, &mut self.commands, &mut recording); }
        } else if self.current.as_ref().is_none_or(|recording| samples_of_day.is_multiple_of(CHUNK) || recording.tracks != armed) {
            // Cut: the old file continues for one second. The new file starts here.
            if let Some(mut recording) = self.tail.take() { close_file(sprockets, &mut self.commands, &mut recording); }
            if let Some(mut recording) = self.current.take() {
                recording.end = Some(sample_time + OVERLAP);
                self.tail = Some(recording);
            }
            self.current = Some(open_file(sprockets, &mut self.commands, self.next_id, sample_time, armed.to_vec()));
            self.next_id += 1;
        }
        if self.tail.as_ref().is_some_and(|recording| recording.end.is_some_and(|end| sample_time >= end)) {
            let mut recording = self.tail.take().unwrap();
            close_file(sprockets, &mut self.commands, &mut recording);
        }
    }

    /// Adds sample `sample_index` of each recorded track to the buffer of each open file, in 24 bits. A track that is
    /// not there any more gives silence. Why: the tail of an overlap still names the tracks from before the number of
    /// tracks went down.
    fn add_sample(&mut self, track_outputs: &[Vec<f64>], sample_index: usize) {
        for recording in [self.current.as_mut(), self.tail.as_mut()].into_iter().flatten() {
            for &track_index in &recording.tracks {
                let sample = track_outputs.get(track_index).and_then(|output| output.get(sample_index)).copied().unwrap_or(0.0);
                let value = (sample.clamp(-1.0, 1.0) * 8_388_607.0).round() as i32;
                recording.buffer.extend_from_slice(&value.to_le_bytes()[..3]);
            }
        }
    }

    /// Sends what each open file got in this pass to the writer thread and counts it.
    fn send(&mut self, sprockets: &mut Sprockets) {
        for recording in [self.current.as_mut(), self.tail.as_mut()].into_iter().flatten() {
            let frames = (recording.buffer.len() / (3 * recording.tracks.len().max(1))) as u64;
            if let Some(file) = sprockets.files.iter_mut().find(|file| file.identifier == recording.identifier) {
                file.samples += frames;
            }
            if !recording.buffer.is_empty() {
                self.commands.send(Command::Data { id: recording.id, bytes: std::mem::replace(&mut recording.buffer, empty_block()) });
            }
        }
        self.commands.send_kept();
    }
}

/// What the audio thread keeps from one pass to the next.
///
/// Why: `pass` (wbs_rackio `BlockWorker`) does one pass and comes back, so a test can drive the engine one pass at a time.
struct Recorder {
    /// The time now. A test gives its own.
    now: fn() -> Instant,
    /// The thread that opens and closes the inputs, one place for each track that the machine can have.
    opener: Opener,
    /// The flow of the record head.
    out: Arc<MxlFlow>,
    film: FilmHeads,
    tracks: Vec<TrackChain>,
    /// The steady (monotonic) clock counts from here.
    epoch: Instant,
    /// The timecode of the next sample.
    time: u64,
    pace: Pace,
    /// Follows the settings each second, also with no change.
    tries: Every,
    /// The zone offset of the timecode, in seconds.
    offset: i64,
    takes: Takes,
    /// The block of each track.
    track_outputs: Buffers<f64>,
    /// The indexes of the armed tracks.
    armed: Vec<usize>,
}

impl Recorder {
    /// Makes the two output flows and the tracks, none of them open yet.
    fn new(commands: SyncSender<Command>, now: fn() -> Instant, opener: Opener) -> Recorder {
        let out = record_flow(TRACKS);
        wbs_log::information("sprockets", &format!("SPROCKETS: M411 tracks; files cut every {} min, {} s overlap", CHUNK / RATE_SAMPLES / 60, OVERLAP / RATE_SAMPLES));
        let film = FilmHeads::new();
        let tracks = (0..TRACKS).map(|_| TrackChain::new()).collect();
        let epoch = Instant::now();
        let time = wall();
        let pace = Pace::new(steady(epoch), time);
        let offset = timecode_zone_offset((time / RATE_SAMPLES) as i64);
        let takes = Takes { commands: Outbox::new(commands), current: None, tail: None, next_id: 1 };
        {
            // Room for the meters of the film, so that the audio thread allocates nothing.
            let film_state = &mut lock(state()).film;
            film_state.input_peaks.reserve(MOST_TRACKS);
            film_state.output_peaks.reserve(MOST_TRACKS);
        }
        Recorder { now, opener, out, film, tracks, epoch, time, pace, tries: Every::new(Duration::from_secs(1)), offset, takes, track_outputs: Buffers::new(TRACKS), armed: Vec::with_capacity(MOST_TRACKS) }
    }

    /// Follows the settings, asks for the flows that were made again, and takes the inputs that were opened since the last
    /// pass.
    fn reopen(&mut self) {
        let now = (self.now)();
        self.follow_settings(now);
        let Recorder { opener, tracks, .. } = self;
        for (track_index, chain) in tracks.iter_mut().enumerate() {
            chain.input.release_replaced(track_index, opener, now);
        }
        opener.meet(|track_index, reader| match tracks.get_mut(track_index) {
            Some(chain) => chain.input.take_opened(reader),
            None => Some(reader),
        });
    }

    /// The flow of each track and the zone offset, each second or after a change.
    fn follow_settings(&mut self, now: Instant) {
        let mut sprockets = lock(state());
        if sprockets.dirty {
            self.tries.now();
        }
        if !self.tries.due(now) {
            return;
        }
        self.offset = timecode_zone_offset((self.time / RATE_SAMPLES) as i64);
        self.follow_track_count(&sprockets, now);
        for (track_index, (chain, track)) in self.tracks.iter_mut().zip(&sprockets.tracks).enumerate() {
            chain.input.follow(track_index, &track.flow, &mut self.opener, now);
        }
        // The clerk writes the errors after a change, and looks for the name of the input of the machine.
        let has_no_name = !sprockets.film.input.is_empty() && sprockets.film.input_label.is_empty();
        if std::mem::take(&mut sprockets.dirty) || has_no_name {
            self.opener.ask();
        }
    }

    /// As many amplifiers as tracks: a new number makes a new record head flow.
    fn follow_track_count(&mut self, sprockets: &Sprockets, now: Instant) {
        let track_count = sprockets.tracks.len();
        if self.tracks.len() != track_count {
            for (track_index, chain) in self.tracks.iter_mut().enumerate().skip(track_count) {
                chain.input.follow(track_index, "", &mut self.opener, now);
            }
            self.tracks.resize_with(track_count, TrackChain::new);
            self.out = record_flow(track_count);
            wbs_log::information("sprockets", &format!("SPROCKETS: {track_count} tracks, {} film", sprockets.film.format()));
        }
    }

    /// Processes `sample_count` samples that start at timecode `start_time`: the tracks, the film, then the capture.
    fn run_samples(&mut self, start_time: u64, sample_count: usize, follow: Follow) {
        self.time = start_time;
        log_follow(follow);
        let mut sprockets = lock(state());
        let track_count = self.run_tracks(&mut sprockets, sample_count);
        self.film.run(&mut sprockets, self.track_outputs.first(track_count), sample_count);
        self.capture(&mut sprockets, track_count, sample_count);
        self.time += sample_count as u64;
        sprockets.now = self.time;
        sprockets.samples_of_day = samples_of_day(self.time, self.offset);
    }

    /// The tracks: GAIN, the equaliser trims, SCRATCH, then the output flow. Gives the number of blocks in
    /// `track_outputs`.
    fn run_tracks(&mut self, sprockets: &mut Sprockets, sample_count: usize) -> usize {
        let track_count = sprockets.tracks.len().min(self.tracks.len());
        let track_outputs = self.track_outputs.silent(track_count, sample_count);
        for ((chain, track), track_output) in self.tracks.iter_mut().zip(&mut sprockets.tracks).zip(track_outputs.iter_mut()) {
            chain.run(track, track_output);
        }
        wbs_mxl::write_planar(&self.out, track_outputs);
        track_count
    }

    /// The capture, sample by sample: IN and OUT, the 10-minute cuts, a change of the armed tracks, the tail of the overlap.
    fn capture(&mut self, sprockets: &mut Sprockets, track_count: usize, sample_count: usize) {
        self.armed.clear();
        self.armed.extend(sprockets.armed());
        let track_outputs = self.track_outputs.first(track_count);
        for (sample_index, sample_time) in (self.time..self.time + sample_count as u64).enumerate() {
            let day_sample = samples_of_day(sample_time, self.offset);
            sprockets.gate(sample_time, day_sample);
            self.takes.cut(sprockets, sample_time, day_sample, &self.armed);
            self.takes.add_sample(track_outputs, sample_index);
        }
        self.takes.send(sprockets);
    }
}

impl BlockWorker for Recorder {
    /// Follows the settings and takes what was opened. The time lock comes from capture_context.rs.
    fn rewire(&mut self) {
        self.reopen();
    }

    /// Processes the samples that the clock owes (at most one second), at the timecode they start at (#39: a stall is
    /// not a clock step). Gives the time to wait before the next pass.
    fn mix_block(&mut self) -> Duration {
        if let Some((start_time, sample_count, follow)) = self.pace.pass(steady(self.epoch), wall()) {
            self.run_samples(start_time, sample_count as usize, follow);
        }
        PASS_PERIOD
    }
}

/// Gives the steady (monotonic) time since `epoch`, in samples.
fn steady(epoch: Instant) -> u64 {
    (epoch.elapsed().as_nanos() * RATE_SAMPLES as u128 / 1_000_000_000) as u64
}

/// Gives the samples since midnight of sample `time`, `offset` seconds east.
fn samples_of_day(time: u64, offset: i64) -> u64 {
    ((time as i64 + offset * RATE_SAMPLES as i64).rem_euclid(DAY as i64)) as u64
}

/// Tells the log when the timecode did not just run on.
fn log_follow(follow: Follow) {
    let milliseconds = |samples: f64| samples * 1000.0 / RATE_SAMPLES as f64;
    match follow {
        Follow::On => {}
        Follow::Late(samples) => wbs_log::information("sprockets", &format!("late by {:.0} ms: timecode follows", milliseconds(samples as f64))),
        Follow::Slewed(samples) => wbs_log::information("sprockets", &format!("clock drifted {:+.1} ms: timecode follows", milliseconds(samples as f64))),
        Follow::Stepped(samples) => wbs_log::warn("sprockets", &format!("clock stepped {:+.1} ms: timecode follows", milliseconds(samples as f64))),
    }
}

/// The audio loop: each 5 milliseconds it processes the samples that the clock has made.
///
/// Why: one thread keeps the tracks, the film and the cuts in step with the MXL (Media eXchange Layer) clock. The loop
/// is the shared one of wbs_rackio, at ordinary priority as always: this thread looks at the
/// folder of the capture when it cuts a file.
pub(super) fn worker(commands: SyncSender<Command>) {
    let make = || {
        let opener = Opener::start("sprockets-open", MOST_TRACKS, TrackClerk::default());
        let recorder = Recorder::new(commands, Instant::now, opener);
        // The clock makes the first samples before the first pass.
        std::thread::sleep(PASS_PERIOD);
        recorder
    };
    block_loop::run_at_ordinary_priority(make, None);
}

/// Records `sample_count` samples of one armed track into `folder` through the real cutter and the real writer thread.
/// Gives the path, the UUID (Universally Unique Identifier) and the bytes of the audio.
#[cfg(test)]
pub(super) fn record_take(folder: &std::path::Path, sample_count: usize) -> (PathBuf, uuid::Uuid, Vec<u8>) {
    let mut sprockets = Sprockets::fresh();
    sprockets.folder = folder.to_string_lossy().into_owned();
    sprockets.tracks[0].arm = true;
    sprockets.mode = Mode::Roll;
    let (commands, received) = std::sync::mpsc::sync_channel(super::outbox::ROOM);
    let writer = std::thread::spawn(move || super::broadcast_wave::writer_with(received, &|_: &[usize]| None));
    let mut takes = Takes { commands: Outbox::new(commands), current: None, tail: None, next_id: 1 };
    let samples = vec![(0..sample_count).map(|sample_index| (sample_index as f64 / 50.0).sin() * 0.5).collect::<Vec<f64>>()];
    let start = DAY + RATE_SAMPLES;
    for sample_index in 0..sample_count {
        let sample_time = start + sample_index as u64;
        takes.cut(&mut sprockets, sample_time, sample_time % DAY, &[0]);
        takes.add_sample(&samples, sample_index);
    }
    let audio = takes.current.as_ref().map(|recording| recording.buffer.clone()).unwrap_or_default();
    takes.send(&mut sprockets);
    sprockets.mode = Mode::Off;
    takes.cut(&mut sprockets, start + sample_count as u64, RATE_SAMPLES, &[0]);
    drop(takes);
    writer.join().unwrap();
    let row = sprockets.files.pop_front().unwrap();
    assert!(!row.open);
    (row.path.into(), row.identifier, audio)
}

/// The recorded blocks of a run.
#[cfg(test)]
#[path = "engine_recording_tests.rs"]
mod recording_tests;

/// A capture whose source goes away and returns.
#[cfg(test)]
#[path = "engine_capture_tests.rs"]
mod capture_tests;

/// Drives the steps of one pass with no thread, on a machine of its own, and reads the samples that come out.
#[cfg(test)]
mod pass_tests {
    use super::*;

    /// Fewer tracks during a capture: the file with the old tracks runs out its overlap in silence, the new one goes on.
    #[test]
    fn a_capture_goes_on_when_the_number_of_tracks_goes_down() {
        let mut sprockets = Sprockets::fresh();
        sprockets.folder = std::env::temp_dir().join(format!("wbs-sprockets-fewer-{}", std::process::id())).to_string_lossy().into_owned();
        sprockets.mode = Mode::Roll;
        let (commands, received) = std::sync::mpsc::sync_channel(super::super::outbox::ROOM);
        let mut takes = Takes { commands: Outbox::new(commands), current: None, tail: None, next_id: 1 };
        let block = |track_count: usize| vec![vec![0.5; 1]; track_count];
        takes.cut(&mut sprockets, DAY + 1, 1, &[0, 7]);
        takes.add_sample(&block(8), 0);
        sprockets.tracks.truncate(4);
        takes.cut(&mut sprockets, DAY + 2, 2, &[0]);
        takes.add_sample(&block(4), 0);
        takes.send(&mut sprockets);
        let lengths: Vec<(u64, usize)> = received.try_iter().filter_map(|command| if let Command::Data { id, bytes } = command { Some((id, bytes.len())) } else { None }).collect();
        assert_eq!(lengths, vec![(2, 3), (1, 12)], "one track in the new file, two in the old one");
        let _ = std::fs::remove_dir_all(&sprockets.folder);
    }

    /// One block of an armed track comes out on the record head flow, one perforation later on the play head flow, and
    /// in the file of the capture as 24-bit samples.
    #[test]
    fn one_block_goes_to_the_record_head_the_film_and_the_file() {
        // The rings of a test are in a folder of its own (wbs_log::test_folder), not in one that two programs share.
        std::env::remove_var("WBS_SHM_BASE");
        let home = engine();
        let source = Arc::new(MxlFlow::new(&home.shared_memory_base_folder(), &home.domain_id(), "sprockets-pass-input", "sprockets-pass-input", RATE, 1, 480_000, 256, "rack"));
        source.set_clock_locked(false);
        source.birth();
        wbs_mxl::register_flow(source.clone());
        let folder = std::env::temp_dir().join(format!("wbs-sprockets-pass-{}", std::process::id()));
        let mut sprockets = Sprockets::fresh();
        sprockets.folder = folder.to_string_lossy().into_owned();
        sprockets.tracks.iter_mut().for_each(|track| track.arm = false);
        sprockets.tracks[0].arm = true;
        sprockets.tracks[0].flow = source.flow_id.clone();
        sprockets.film.offset_perforations = 1;
        sprockets.mode = Mode::Roll;
        let (commands, received) = std::sync::mpsc::sync_channel(super::super::outbox::ROOM);
        let opener = Opener::new(MOST_TRACKS);
        let desk = opener.desk();
        let mut recorder = Recorder::new(commands, Instant::now, opener);
        // The outputs get their rings before the block, as a reader's want would give them one.
        for flow in [&recorder.out, &recorder.film.out] {
            flow.set_clock_locked(false);
            flow.birth();
        }
        recorder.tracks[0].input.follow(0, &source.flow_id, &mut recorder.opener, Instant::now());
        recorder.opener.meet(|_, _| None);
        desk.look(Instant::now(), &mut ());
        let Recorder { opener, tracks, .. } = &mut recorder;
        opener.meet(|track_index, reader| tracks[track_index].input.take_opened(reader));
        let block: Vec<f64> = (0..480).map(|sample_index| f64::from((sample_index + 1) as f32 / 1000.0)).collect();
        wbs_mxl::write_planar(&source, std::slice::from_ref(&block));
        recorder.time = DAY + RATE_SAMPLES;
        let track_count = recorder.run_tracks(&mut sprockets, 480);
        recorder.film.run(&mut sprockets, recorder.track_outputs.first(track_count), 480);
        recorder.capture(&mut sprockets, track_count, 480);
        let near = |got: &[f32], expected: &[f64]| got.len() == expected.len() && got.iter().zip(expected).all(|(sample, wanted)| (f64::from(*sample) - wanted).abs() < 1e-6);
        assert!(near(&recorder.out.read_planar(0, 480)[0], &block), "the record head");
        let delay = sprockets.film.samples_per_perforation(&sprockets.frame_rate).round() as usize;
        let mut late = vec![0.0; delay];
        late.extend_from_slice(&block[..480 - delay]);
        assert!(near(&recorder.film.out.read_planar(0, 480)[0], &late), "the play head, {delay} samples later");
        let mut bytes = Vec::new();
        for command in received.try_iter() {
            if let Command::Data { bytes: data, .. } = command {
                bytes.extend(data);
            }
        }
        let expected: Vec<u8> = recorder.track_outputs.first(1)[0].iter().flat_map(|sample| ((sample * 8_388_607.0).round() as i32).to_le_bytes().into_iter().take(3)).collect();
        assert_eq!(bytes, expected, "the file of the capture");
        let _ = std::fs::remove_dir_all(folder);
    }
}

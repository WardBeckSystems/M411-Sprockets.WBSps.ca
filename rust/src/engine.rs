// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The audio thread of SPROCKETS: it reads the inputs, applies GAIN, the equaliser trims and SCRATCH, writes the record
//! head flow, runs the FILM from the RECORD head to the PLAY head, and cuts the capture into files.
//!
//! Why a separate file: the audio loop is the largest job of the crate. lib.rs starts `worker`.

use super::broadcast_wave::{broadcast_wave_header, Command};
use super::dsp::{Biquad, Scratch, Shape};
use super::timecode::{date_of, timecode_zone_offset, local_zone_offset, timecode_label, wall, Follow, Pace, RECORD_FRAME_RATE};
use super::{lock, state, FileRow, Mode, Sprockets, CHUNK, DAY, FILM_CHANNELS, FILM_FLOW, FILM_RING_SECONDS, FLOW, GAP_DECIBELS, MOST_CATCH_UP, OVERLAP, RATE_SAMPLES, RATE, TRACKS};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};
use wbs_mxl::{engine, MxlFlow};
use wbs_rackio::{Reader, RING_S};

// ── the engine ───────────────────────────────────────────────────────────────────────────────────────────────────────

/// The input of one track: its flow, its reader and the read position.
#[derive(Default)]
struct In {
    source: String,
    reader: Option<Reader>,
    cursor: usize,
}

impl In {
    /// Gives `sample_count` samples of channel `channel` (0: the mono sum): as many as the flow has, and silence for the rest.
    /// `peaks` gets the peak of each channel (the meters of the input).
    fn take(&mut self, sample_count: usize, channel: usize, peaks: &mut Vec<f64>) -> Vec<f64> {
        let mut out = vec![0.0; sample_count];
        let Some(reader) = &self.reader else { peaks.clear(); return out };
        peaks.resize(reader.channels().min(wbs_rackio::MAX_CHANNELS), 0.0);
        let Some(head) = reader.head() else {
            self.reader = None;
            return out;
        };
        let ring_length = reader.len().max(1);
        let mut available = (head + ring_length - self.cursor) % ring_length;
        if available > MOST_CATCH_UP {
            self.cursor = (head + ring_length - MOST_CATCH_UP) % ring_length;
            available = MOST_CATCH_UP;
        }
        let available = available.min(sample_count);
        if available == 0 {
            return out;
        }
        let channels = reader.read(self.cursor, available);
        self.cursor = (self.cursor + available) % ring_length;
        for (peak, channel_samples) in peaks.iter_mut().zip(&channels) {
            *peak = channel_samples.iter().take(available).fold(0.0f64, |most, sample| most.max((*sample as f64).abs()));
        }
        // A short read goes at the end: the newest samples are now.
        let start = sample_count - available;
        if channel == 0 {
            let scale = 1.0 / channels.len().max(1) as f64;
            for channel_samples in &channels {
                for (sample_index, sample) in channel_samples.iter().take(available).enumerate() {
                    out[start + sample_index] += *sample as f64 * scale;
                }
            }
        } else if let Some(channel_samples) = channels.get(channel - 1) {
            for (sample_index, sample) in channel_samples.iter().take(available).enumerate() {
                out[start + sample_index] = *sample as f64;
            }
        }
        out
    }
}

/// A file that is being written: its id, the tracks it holds (by index), when it ends (the tail of an overlap), and its row in `files`.
struct Recording {
    id: u64,
    tracks: Vec<usize>,
    end: Option<u64>,
    path: String,
    buffer: Vec<u8>,
}

/// Opens a file at sample `start_sample` for the `tracks` and adds its row to `files`. Why: a capture starts or a cut occurs.
fn open_file(sprockets: &mut Sprockets, commands: &Sender<Command>, id: u64, start_sample: u64, tracks: Vec<usize>) -> Recording {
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
    let (header, size_at) = broadcast_wave_header(&names, samples_of_day, &date, &timecode, RECORD_FRAME_RATE);
    super::mix_follow::write_sidecar(&path, &super::mix_follow::sidecar(sprockets, &path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(), &timecode, start_sample, &tracks));
    let _ = commands.send(Command::Open { id, path: path.clone(), header, size_at });
    let path_text = path.to_string_lossy().into_owned();
    sprockets.files.push_front(FileRow { path: path_text.clone(), timecode, tracks: tracks.len(), samples: 0, open: true });
    sprockets.files.truncate(12);
    Recording { id, tracks, end: None, path: path_text, buffer: Vec::new() }
}

/// Sends the last data of a file, closes it and marks its row closed.
fn close_file(sprockets: &mut Sprockets, commands: &Sender<Command>, recording: &mut Recording) {
    if !recording.buffer.is_empty() {
        let _ = commands.send(Command::Data { id: recording.id, bytes: std::mem::take(&mut recording.buffer) });
    }
    let _ = commands.send(Command::Close { id: recording.id });
    if let Some(file) = sprockets.files.iter_mut().find(|file| file.path == recording.path) {
        file.open = false;
    }
}

/// The audio loop: each 5 milliseconds it processes the samples that the clock has made.
///
/// Why: one thread keeps the tracks, the film and the cuts in step with the MXL (Media eXchange Layer) clock.
pub(super) fn worker(commands: Sender<Command>) {
    let out = {
        let mxl_engine = engine();
        let flow = Arc::new(MxlFlow::new(&mxl_engine.shm_base_dir(), &mxl_engine.domain_id(), FLOW, "SPROCKETS record head (M411 ×8)", RATE, TRACKS, RATE as usize * RING_S, 256, "rack"));
        wbs_mxl::register_flow(flow.clone());
        flow
    };
    let record_flow = |track_count: usize| {
        let mxl_engine = engine();
        let flow = Arc::new(MxlFlow::new(&mxl_engine.shm_base_dir(), &mxl_engine.domain_id(), FLOW, &format!("SPROCKETS record head (M411 ×{track_count})"), RATE, track_count, RATE as usize * RING_S, 256, "rack"));
        wbs_mxl::register_flow(flow.clone());
        flow
    };
    let mut out = out;
    wbs_log::info("sprockets", &format!("SPROCKETS: M411 tracks; files cut every {} min, {} s overlap", CHUNK / RATE_SAMPLES / 60, OVERLAP / RATE_SAMPLES));
    let film_flow = |channel: usize| {
        let mxl_engine = engine();
        let flow = Arc::new(MxlFlow::new(&mxl_engine.shm_base_dir(), &mxl_engine.domain_id(), FILM_FLOW, &format!("SPROCKETS play head ({channel} tracks)"), RATE, channel, RATE as usize * RING_S, 256, "rack"));
        wbs_mxl::register_flow(flow.clone());
        flow
    };
    let mut film_channels = FILM_CHANNELS;
    let mut film_out = film_flow(film_channels);
    let film_length = FILM_RING_SECONDS * RATE as usize;
    let mut film: Vec<Vec<f32>> = vec![vec![0.0; film_length]; film_channels];
    let mut film_write = 0usize;
    let mut inputs: Vec<In> = (0..TRACKS).map(|_| In::default()).collect();
    let mut scratch_filters: Vec<Scratch> = vec![Scratch::new(); TRACKS];
    let mut equalisers: Vec<[Biquad; 3]> = vec![[Biquad::default(); 3]; TRACKS];
    let epoch = Instant::now();
    let steady = || (epoch.elapsed().as_nanos() * RATE_SAMPLES as u128 / 1_000_000_000) as u64;
    let mut time = wall();
    let mut pace = Pace::new(steady(), time);
    let mut tries = Instant::now() - Duration::from_secs(10);
    let mut asked = Instant::now() - Duration::from_secs(60);
    let mut offset = timecode_zone_offset((time / RATE_SAMPLES) as i64);
    let (mut current, mut tail): (Option<Recording>, Option<Recording>) = (None, None);
    let mut next_id = 1u64;
    loop {
        std::thread::sleep(Duration::from_millis(5));
        // The receivers and the zone offset (each second, or after a change), and the NTP (Network Time Protocol) lock (each 10 seconds).
        {
            let mut sprockets = lock(state());
            if sprockets.dirty || tries.elapsed() >= Duration::from_secs(1) {
                sprockets.dirty = false;
                tries = Instant::now();
                offset = timecode_zone_offset((time / RATE_SAMPLES) as i64);
                let mut errors = Vec::new();
                // As many amplifiers as tracks.
                let track_count = sprockets.tracks.len();
                if inputs.len() != track_count {
                    inputs.resize_with(track_count, In::default);
                    scratch_filters.resize(track_count, Scratch::new());
                    equalisers.resize(track_count, [Biquad::default(); 3]);
                    out = record_flow(track_count);
                    wbs_log::info("sprockets", &format!("SPROCKETS: {track_count} tracks, {} film", sprockets.film.format()));
                }
                for (track_index, input) in inputs.iter_mut().enumerate() {
                    let want = sprockets.tracks[track_index].flow.clone();
                    if input.source != want {
                        *input = In { source: want.clone(), ..In::default() };
                    }
                    if !want.is_empty() && input.reader.is_none() {
                        match Reader::open(&want) {
                            Some(reader) => {
                                input.cursor = reader.head().unwrap_or(0);
                                if reader.rate() != RATE {
                                    errors.push(format!("TRK {}: {} Hz (SPROCKETS runs at {RATE})", track_index + 1, reader.rate()));
                                }
                                sprockets.tracks[track_index].label = reader.label();
                                input.reader = Some(reader);
                            }
                            None => errors.push(format!("TRK {}: {want} not found", track_index + 1)),
                        }
                    }
                }
                // The input of the machine: its name.
                if !sprockets.film.input.is_empty() && sprockets.film.input_label.is_empty() {
                    if let Some(reader) = Reader::open(&sprockets.film.input) { sprockets.film.input_label = reader.label(); }
                }
                // Keep the errors of the writer. Replace the errors of the receivers.
                sprockets.errors.retain(|error| !error.starts_with("TRK ") && !error.starts_with("FILM: "));
                sprockets.errors.extend(errors);
            }
        }
        if asked.elapsed() >= Duration::from_secs(10) {
            asked = Instant::now();
            let time_status = wbs_plugin::services::ntp().status();
            let synced = time_status.get("synchronized").and_then(Value::as_bool).unwrap_or(false);
            let offset = time_status.pointer("/status/offset").or_else(|| time_status.get("offset")).and_then(Value::as_str).unwrap_or_default().to_string();
            let mut sprockets = lock(state());
            sprockets.synced = synced;
            sprockets.time_protocol_offset = offset;
        }
        // The samples owed (at most one second), and the timecode they start at (#39: a stall is not a clock step).
        let Some((start_time, sample_count, follow)) = pace.pass(steady(), wall()) else { continue };
        time = start_time;
        let sample_count = sample_count as usize;
        match follow {
            Follow::On => {}
            Follow::Late(samples) => wbs_log::info("sprockets", &format!("late by {:.0} ms: timecode follows", samples as f64 * 1000.0 / RATE_SAMPLES as f64)),
            Follow::Slewed(samples) => wbs_log::info("sprockets", &format!("clock drifted {:+.1} ms: timecode follows", samples as f64 * 1000.0 / RATE_SAMPLES as f64)),
            Follow::Stepped(samples) => wbs_log::warn("sprockets", &format!("clock stepped {:+.1} ms: timecode follows", samples as f64 * 1000.0 / RATE_SAMPLES as f64)),
        }

        let mut sprockets = lock(state());
        // The tracks: GAIN, the equaliser trims, SCRATCH, then the output flow.
        let track_count = sprockets.tracks.len().min(inputs.len());
        let mut track_outputs: Vec<Vec<f64>> = Vec::with_capacity(track_count);
        for track_index in 0..track_count {
            let (channel, gain, scratch) = (sprockets.tracks[track_index].channel, 10f64.powf(sprockets.tracks[track_index].gain_decibels / 20.0), sprockets.tracks[track_index].scratch);
            equalisers[track_index][0].tune(Shape::Low, 100.0, 0.7, sprockets.tracks[track_index].low_decibels);
            equalisers[track_index][1].tune(Shape::High, 5000.0, 0.7, sprockets.tracks[track_index].high_decibels);
            let gap = sprockets.tracks[track_index].gap_decibels;
            equalisers[track_index][2].tune(Shape::Peak, 20000.0 - 10000.0 * gap / GAP_DECIBELS, 2.0, gap);
            let mut peaks = std::mem::take(&mut sprockets.tracks[track_index].inputs);
            let mut track_output = inputs[track_index].take(sample_count, channel, &mut peaks);
            sprockets.tracks[track_index].inputs = peaks;
            let (mut peak, mut square_sum) = (0.0f64, 0.0f64);
            for sample in track_output.iter_mut() {
                let [low_shelf, high_shelf, gap_peak] = &mut equalisers[track_index];
                let equalised = gap_peak.run(high_shelf.run(low_shelf.run(*sample * gain)));
                let scratched = scratch_filters[track_index].run(equalised);
                *sample = if scratch { scratched } else { equalised };
                peak = peak.max(sample.abs());
                square_sum += *sample * *sample;
            }
            sprockets.tracks[track_index].peak = peak;
            sprockets.tracks[track_index].rms = (square_sum / sample_count as f64).sqrt();
            track_outputs.push(track_output);
        }
        wbs_mxl::write_planar(&out, &track_outputs);
        // The FILM: the RECORD head puts each channel on the film. The PLAY head reads it back after the offset.
        {
            let (samples_per_perforation, offset) = (sprockets.film.samples_per_perforation(&sprockets.frame_rate), sprockets.film.offset_perforations as f64);
            let delay = ((offset * samples_per_perforation).round() as usize).min(film_length - MOST_CATCH_UP.min(film_length / 2));
            // N tracks: the heads are as wide as the amplifiers. A new width makes a new film (and a new PLAY flow).
            let want = track_count.max(1);
            if want != film_channels {
                film_channels = want;
                film = vec![vec![0.0; film_length]; film_channels];
                film_out = film_flow(film_channels);
                wbs_log::info("sprockets", &format!("FILM: {film_channels}-track heads"));
            }
            sprockets.film.tracks = film_channels;
            sprockets.film.input_peaks = track_outputs.iter().map(|value| value.iter().fold(0.0f64, |most, sample| most.max(sample.abs()))).collect();
            let track_samples = &track_outputs;
            let mut play = vec![vec![0.0f64; sample_count]; film_channels];
            let mut output_peaks = vec![0.0f64; film_channels];
            for sample_index in 0..sample_count {
                let write_position = (film_write + sample_index) % film_length;
                let read_position = (write_position + film_length - delay) % film_length;
                for channel_index in 0..film_channels {
                    film[channel_index][write_position] = track_samples.get(channel_index).map_or(0.0, |value| value[sample_index]) as f32;
                    let value = film[channel_index][read_position] as f64;
                    play[channel_index][sample_index] = value;
                    output_peaks[channel_index] = output_peaks[channel_index].max(value.abs());
                }
            }
            film_write = (film_write + sample_count) % film_length;
            sprockets.film.output_peaks = output_peaks;
            sprockets.film.perforations_run += sample_count as f64 / samples_per_perforation;
            wbs_mxl::write_planar(&film_out, &play);
        }

        // The capture, sample by sample: IN and OUT, the 10-minute cuts, a change of the armed tracks, the tail of the overlap.
        let armed = sprockets.armed();
        for (sample_index, sample_time) in (time..time + sample_count as u64).enumerate() {
            let samples_of_day = ((sample_time as i64 + offset * RATE_SAMPLES as i64).rem_euclid(DAY as i64)) as u64;
            if sprockets.mode == Mode::Wait && Some(samples_of_day) == sprockets.timecode_in {
                sprockets.mode = Mode::Roll;
                wbs_log::info("sprockets", &format!("IN {}", timecode_label(samples_of_day, &sprockets.frame_rate)));
            }
            if sprockets.mode == Mode::Roll && Some(samples_of_day) == sprockets.timecode_out {
                sprockets.mode = Mode::Off;
                wbs_log::info("sprockets", &format!("OUT {}", timecode_label(samples_of_day, &sprockets.frame_rate)));
            }
            let roll = sprockets.mode == Mode::Roll && !armed.is_empty();
            if !roll {
                if let Some(mut recording) = current.take() { close_file(&mut sprockets, &commands, &mut recording); }
            } else if current.as_ref().is_none_or(|recording| samples_of_day.is_multiple_of(CHUNK) || recording.tracks != armed) {
                // Cut: the old file continues for one second. The new file starts here.
                if let Some(mut recording) = tail.take() { close_file(&mut sprockets, &commands, &mut recording); }
                if let Some(mut recording) = current.take() {
                    recording.end = Some(sample_time + OVERLAP);
                    tail = Some(recording);
                }
                current = Some(open_file(&mut sprockets, &commands, next_id, sample_time, armed.clone()));
                next_id += 1;
            }
            if tail.as_ref().is_some_and(|recording| recording.end.is_some_and(|end| sample_time >= end)) {
                let mut recording = tail.take().unwrap();
                close_file(&mut sprockets, &commands, &mut recording);
            }
            for recording in [current.as_mut(), tail.as_mut()].into_iter().flatten() {
                for &track_index in &recording.tracks {
                    let value = (track_outputs[track_index][sample_index].clamp(-1.0, 1.0) * 8_388_607.0).round() as i32;
                    recording.buffer.extend_from_slice(&value.to_le_bytes()[..3]);
                }
            }
        }
        for recording in [current.as_mut(), tail.as_mut()].into_iter().flatten() {
            let frames = (recording.buffer.len() / (3 * recording.tracks.len().max(1))) as u64;
            if let Some(file) = sprockets.files.iter_mut().find(|file| file.path == recording.path) {
                file.samples += frames;
            }
            if !recording.buffer.is_empty() {
                let _ = commands.send(Command::Data { id: recording.id, bytes: std::mem::take(&mut recording.buffer) });
            }
        }
        time += sample_count as u64;
        sprockets.now = time;
        sprockets.samples_of_day = ((time as i64 + offset * RATE_SAMPLES as i64).rem_euclid(DAY as i64)) as u64;
    }
}

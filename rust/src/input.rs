// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The inputs of the tracks: what the audio thread reads from, and the work around the opening on the opener thread
//! (wbs_rackio opener.rs), so that a pass opens no file and allocates nothing (XTM (Ward-Beck XTM console) issue 301).
//!
//! Why a recorder is stricter than a mixer: what comes between the opening of a flow and the next pass is recorded, and so
//! are the last frames of a flow that goes away. Each sample stays at its place in the timecode.

use super::{lock, state, MOST_CATCH_UP, RATE};
use std::time::Instant;
use wbs_rackio::opener::{Clerk, Opener, Tried};
use wbs_rackio::{HeldReader, Reader, MAXIMUM_BLOCK, MAXIMUM_CHANNELS};

/// The input of one track. The opener has the name of its flow.
#[derive(Default)]
pub(super) struct Input {
    reader: Option<HeldReader>,
    /// The reader came since the last block.
    is_new: bool,
    /// The flow was let go, and the new one is asked for. The reader stays for the frames that wait in it.
    is_leaving: bool,
    /// The samples of the last block.
    previous_count: usize,
}

impl Input {
    /// Asks for the flow `want` when `place` has another one now. The old reader goes back.
    pub fn follow(&mut self, place: usize, want: &str, opener: &mut Opener, now: Instant) {
        if opener.source(place) != want {
            self.let_go(opener);
            opener.want(place, want, now);
        }
    }

    /// Gives the reader back to the opener thread, which closes it.
    fn let_go(&mut self, opener: &mut Opener) {
        self.is_leaving = false;
        if let Some(reader) = self.reader.take() {
            opener.give_back(reader);
        }
    }

    /// Asks for the new flow when the writer let this one go, and gives the old reader back once nothing waits in it.
    pub fn release_replaced(&mut self, place: usize, opener: &mut Opener, now: Instant) {
        let Some(reader) = self.reader.as_ref().filter(|reader| reader.is_let_go()) else { return };
        let is_empty = reader.rest() == 0;
        if !self.is_leaving {
            opener.want_again(place, now);
            self.is_leaving = true;
        }
        if is_empty {
            self.let_go(opener);
        }
    }

    /// Takes a reader that the opener thread opened. Gives the one before it.
    pub fn take_opened(&mut self, reader: HeldReader) -> Option<HeldReader> {
        (self.is_new, self.is_leaving) = (true, false);
        self.reader.replace(reader)
    }

    /// Reads channel `channel` (0: the mono sum) into `out`, which is silent: as many samples as the flow has, at the end.
    /// `peaks` gets the peak of each channel (the meters of the input).
    pub fn take(&mut self, channel: usize, peaks: &mut Vec<f64>, out: &mut [f64]) {
        let previous_count = std::mem::replace(&mut self.previous_count, out.len());
        let Some(reader) = &mut self.reader else { return peaks.clear() };
        if std::mem::take(&mut self.is_new) {
            reader.start_where_opened(previous_count);
        }
        peaks.resize(reader.reader().channels().min(MAXIMUM_CHANNELS), 0.0);
        let waiting = reader.available_up_to(MOST_CATCH_UP).unwrap_or_else(|| reader.rest().min(MOST_CATCH_UP));
        let available = waiting.min(out.len());
        if available == 0 {
            return;
        }
        peaks.fill(0.0);
        // A short read goes at the end: the newest samples are now. After a stall there is more than one block.
        let start = out.len() - available;
        for part in out[start..].chunks_mut(MAXIMUM_BLOCK) {
            add_channel(reader.read(part.len(), part.len()), channel, peaks, part);
        }
    }
}

/// Adds channel `channel` (0: the mono sum) of `channels` to `out` and raises the `peaks` to the most of each channel.
fn add_channel(channels: &[Vec<f32>], channel: usize, peaks: &mut [f64], out: &mut [f64]) {
    for (peak, samples) in peaks.iter_mut().zip(channels) {
        *peak = samples.iter().fold(*peak, |most, sample| most.max(f64::from(*sample).abs()));
    }
    let (chosen, scale) = match channel {
        0 => (channels, 1.0 / channels.len().max(1) as f64),
        number => (channels.get(number - 1..number).unwrap_or_default(), 1.0),
    };
    for samples in chosen {
        for (sum, sample) in out.iter_mut().zip(samples) {
            *sum += f64::from(*sample) * scale;
        }
    }
}

/// The clerk of the opener thread: it notes the names of the inputs and what is wrong with them.
#[derive(Default)]
pub(super) struct TrackClerk {
    /// The open flows that do not run at the rate of the machine: the place, the flow and the text.
    wrong_rates: Vec<(usize, String, String)>,
}

impl Clerk for TrackClerk {
    fn settle(&mut self, tried: &mut [Tried]) {
        for entry in tried.iter_mut().filter(|entry| entry.is_new) {
            self.settle_track(entry);
        }
        name_the_machine_input();
        let mut sprockets = lock(state());
        self.wrong_rates.retain(|(place, flow, _)| sprockets.tracks.get(*place).is_some_and(|track| track.flow == *flow));
        let missing = tried.iter().filter(|entry| !entry.problem.is_empty()).map(|entry| (entry.place, entry.problem.clone()));
        let mut problems: Vec<(usize, String)> = self.wrong_rates.iter().map(|(place, _, text)| (*place, text.clone())).chain(missing).collect();
        problems.sort();
        // Keep the errors of the writer. Replace the errors of the receivers.
        sprockets.errors.retain(|error| !error.starts_with("TRK ") && !error.starts_with("FILM: "));
        sprockets.errors.extend(problems.into_iter().map(|(_, text)| text));
    }
}

impl TrackClerk {
    /// Notes the name of a flow that was opened, and what is wrong with it. A flow at another rate is recorded all the same.
    fn settle_track(&mut self, entry: &mut Tried) {
        let track_number = entry.place + 1;
        self.wrong_rates.retain(|(place, ..)| *place != entry.place);
        let Some(reader) = &entry.reader else {
            entry.problem = format!("TRK {track_number}: {} not found", entry.source);
            return;
        };
        entry.problem.clear();
        if reader.rate() != RATE {
            self.wrong_rates.push((entry.place, entry.source.clone(), format!("TRK {track_number}: {} Hz (SPROCKETS runs at {RATE})", reader.rate())));
        }
        let (label, channel_count) = (reader.label(), reader.channels().min(MAXIMUM_CHANNELS));
        if let Some(track) = lock(state()).tracks.get_mut(entry.place).filter(|track| track.flow == entry.source) {
            track.label = label;
            // Room for the meters, so that the audio thread allocates nothing.
            let room = channel_count.saturating_sub(track.inputs.len());
            track.inputs.reserve(room);
        }
    }
}

/// Notes the name of the one input of the machine, when it has none yet.
fn name_the_machine_input() {
    let input = {
        let film = &lock(state()).film;
        if film.input.is_empty() || !film.input_label.is_empty() {
            return;
        }
        film.input.clone()
    };
    let Some(reader) = Reader::open(&input) else { return };
    let film = &mut lock(state()).film;
    if film.input == input {
        film.input_label = reader.label();
    }
}

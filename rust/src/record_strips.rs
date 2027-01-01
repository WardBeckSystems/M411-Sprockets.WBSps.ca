// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! RECORD STRIPS (XTM (Ward-Beck XTM console) #430): each FADERS strip with a source takes its own armed tracks, so
//! that the recording can be played back onto the same strips (REPLAY).
//!
//! - A mono strip takes one track (channel 1 of its flow), a stereo strip two (channels 1 and 2): what the strip itself
//!   takes of its flow. FOLLOW MIX is not enough for this: it leaves out a strip that is off or that only feeds a SUB,
//!   and each of its tracks is the mono sum of a flow.
//! - GAIN is 0 and the three equaliser trims are out: the track is the raw flow, before the SENSITIVITY of the strip.
//! - Each track knows its strip and its side (1: mono or left, 2: right). The sidecar of a file has them (`strip`,
//!   `side`), so a later change of the sources does not lose the way back.
//! - The strips come from FADERS through the registry of wbs_rackio (`manifest::anc_snapshot`, the entry `faders`): a
//!   module does not call another module.
//! - The machine has at most `MOST_TRACKS` tracks. The strips that get none are named (`strips_left_out` of the status).
//! - FOLLOW MIX goes off: the tracks are picked now, and a capture must not put the mix over them.
//!
//! Why a separate file: lib.rs is the machine; this is one way to set its tracks.

use super::{Sprockets, Track, MOST_TRACKS};
use serde_json::Value;

/// One FADERS strip with a source.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct StripSource {
    /// The number of the strip, 1 … 128.
    pub number: usize,
    pub flow: String,
    pub label: String,
    pub stereo: bool,
}

/// Reads the strips from the registry's snapshot (`{"faders": {"strips": [{"strip", "flow", "label", "stereo"}]}}`).
/// An entry without a number or a flow is left out.
pub(super) fn strips_of(snapshot: &Value) -> Vec<StripSource> {
    let listed = snapshot["faders"]["strips"].as_array().map(Vec::as_slice).unwrap_or_default();
    listed
        .iter()
        .filter_map(|entry| {
            let number = entry["strip"].as_u64().filter(|number| *number > 0)? as usize;
            let flow = entry["flow"].as_str().filter(|flow| !flow.is_empty())?.to_string();
            Some(StripSource { number, flow, label: entry["label"].as_str().unwrap_or_default().to_string(), stereo: entry["stereo"].as_bool().unwrap_or(false) })
        })
        .collect()
}

/// The key `record_strips` of a POST, when it is there and on: the strips of FADERS take the tracks.
///
/// # Errors
/// What [`record_strips`] refuses.
pub(super) fn apply(sprockets: &mut Sprockets, changes: &serde_json::Map<String, Value>) -> Result<(), String> {
    if !changes.get("record_strips").is_some_and(wbs_values::is_switched_on) {
        return Ok(());
    }
    let strips = strips_of(&wbs_rackio::manifest::anc_snapshot());
    let set = record_strips(sprockets, &strips)?;
    wbs_log::information("sprockets", &format!("RECORD STRIPS: {set} tracks, {} strips left out", sprockets.strips_left_out.len()));
    Ok(())
}

/// Puts each strip of `strips` on its own armed tracks, in the order of the strips. Gives how many tracks it set, and
/// keeps the strips that got no track in `strips_left_out`. A stereo strip is never cut in two: it gets both tracks or
/// none. With no strip it is an error and changes nothing; so is a call while the machine rolls.
pub(super) fn record_strips(sprockets: &mut Sprockets, strips: &[StripSource]) -> Result<usize, String> {
    if sprockets.mode == super::Mode::Roll {
        return Err("record_strips: stop the capture first (the tracks of a running take do not change)".into());
    }
    if strips.is_empty() {
        return Err("record_strips: FADERS has no strip with a source".into());
    }
    let mut wanted: Vec<(&StripSource, usize)> = Vec::new();
    let mut left_out = Vec::new();
    for strip in strips {
        let sides = if strip.stereo { 2 } else { 1 };
        if wanted.len() + sides > MOST_TRACKS {
            left_out.push(strip.number);
            continue;
        }
        wanted.extend((1..=sides).map(|side| (strip, side)));
    }
    let blank = Track { flow: String::new(), label: String::new(), channel: 0, gain_decibels: 0.0, low_decibels: 0.0, high_decibels: 0.0, gap_decibels: 0.0, scratch: false, arm: false, peak: 0.0, rms: 0.0, inputs: Vec::new(), strip: 0, side: 0 };
    sprockets.tracks.resize(wanted.len().max(sprockets.tracks.len()).clamp(1, MOST_TRACKS), blank.clone());
    sprockets.film.tracks = sprockets.tracks.len();
    for (track_index, track) in sprockets.tracks.iter_mut().enumerate() {
        *track = match wanted.get(track_index) {
            Some((strip, side)) => Track { flow: strip.flow.clone(), label: track_label(strip, *side), channel: *side, arm: true, strip: strip.number, side: *side, ..blank.clone() },
            // A track past the strips keeps what it has, but it does not record.
            None => Track { arm: false, ..track.clone() },
        };
    }
    sprockets.follow_mix = false;
    sprockets.strips_left_out = left_out;
    sprockets.dirty = true;
    Ok(wanted.len())
}

/// Gives the name of the track of one side of a strip: the name of its source, with L or R for a stereo strip.
fn track_label(strip: &StripSource, side: usize) -> String {
    let name = if strip.label.is_empty() { format!("STRIP {}", strip.number) } else { strip.label.clone() };
    if strip.stereo { format!("{name} {}", if side == 1 { "L" } else { "R" }) } else { name }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn strip(number: usize, stereo: bool) -> StripSource {
        StripSource { number, flow: format!("wbs-mic-{number}"), label: format!("MIC {number}"), stereo }
    }

    /// What a track of the machine holds, as far as RECORD STRIPS sets it.
    fn set(sprockets: &Sprockets) -> Vec<(String, usize, usize, usize, bool)> {
        sprockets.tracks.iter().map(|track| (track.flow.clone(), track.channel, track.strip, track.side, track.arm)).collect()
    }

    #[test]
    fn a_mono_strip_takes_one_track_and_a_stereo_strip_two() {
        let mut sprockets = Sprockets::fresh();
        sprockets.tracks.truncate(2);
        (sprockets.tracks[0].gain_decibels, sprockets.tracks[0].low_decibels, sprockets.tracks[0].scratch) = (6.0, 2.0, true);
        assert_eq!(record_strips(&mut sprockets, &[strip(3, false), strip(5, true)]), Ok(3));
        assert_eq!(set(&sprockets), vec![("wbs-mic-3".to_string(), 1, 3, 1, true), ("wbs-mic-5".into(), 1, 5, 1, true), ("wbs-mic-5".into(), 2, 5, 2, true)]);
        let first = &sprockets.tracks[0];
        assert_eq!((first.gain_decibels, first.low_decibels, first.high_decibels, first.gap_decibels, first.scratch), (0.0, 0.0, 0.0, 0.0, false), "GAIN 0, the trims out");
        assert_eq!((sprockets.tracks[1].label.as_str(), sprockets.tracks[2].label.as_str(), first.label.as_str()), ("MIC 5 L", "MIC 5 R", "MIC 3"));
        assert_eq!((sprockets.film.tracks, sprockets.follow_mix, sprockets.dirty), (3, false, true));
        assert!(sprockets.strips_left_out.is_empty());
    }

    /// A strip that is off, or that only feeds a SUB, is in the list of FADERS as any other: it has a source.
    #[test]
    fn the_strips_are_read_from_the_registry_with_no_look_at_their_routes() {
        let snapshot = json!({"faders": {"strips": [{"strip": 2, "flow": "wbs-sub-only", "label": "DRUMS", "stereo": true}, {"strip": 9, "flow": "wbs-off"}, {"strip": 0, "flow": "wbs-bad"}, {"strip": 4, "flow": ""}]}, "other": {"tc": true}});
        assert_eq!(strips_of(&snapshot), vec![StripSource { number: 2, flow: "wbs-sub-only".into(), label: "DRUMS".into(), stereo: true }, StripSource { number: 9, flow: "wbs-off".into(), label: String::new(), stereo: false }]);
        assert!(strips_of(&json!({})).is_empty(), "no FADERS in this Audio Tap");
    }

    #[test]
    fn the_strips_past_the_most_tracks_are_named_and_a_stereo_strip_is_not_cut() {
        let mut sprockets = Sprockets::fresh();
        // 63 mono strips, then a stereo strip (it does not fit), then a mono strip (it takes the last track), then one more.
        let mut strips: Vec<StripSource> = (1..=MOST_TRACKS - 1).map(|number| strip(number, false)).collect();
        strips.extend([strip(100, true), strip(101, false), strip(102, false)]);
        assert_eq!(record_strips(&mut sprockets, &strips), Ok(MOST_TRACKS));
        assert_eq!(sprockets.tracks.len(), MOST_TRACKS);
        assert_eq!(sprockets.strips_left_out, vec![100, 102]);
        assert_eq!((sprockets.tracks[MOST_TRACKS - 1].strip, sprockets.tracks[MOST_TRACKS - 1].side), (101, 1));
    }

    #[test]
    fn a_track_past_the_strips_does_not_record_and_no_strip_is_an_error() {
        let mut sprockets = Sprockets::fresh();
        (sprockets.tracks[1].flow, sprockets.tracks[1].arm, sprockets.tracks[1].strip, sprockets.tracks[1].side) = ("wbs-old".into(), true, 7, 1);
        let before = set(&sprockets);
        assert!(record_strips(&mut sprockets, &[]).is_err());
        assert_eq!(set(&sprockets), before, "an error changes nothing");
        assert_eq!(record_strips(&mut sprockets, &[strip(1, false)]), Ok(1));
        assert_eq!(set(&sprockets)[1], ("wbs-old".to_string(), 0, 7, 1, false));
        sprockets.mode = crate::Mode::Roll;
        assert!(record_strips(&mut sprockets, &[strip(2, false)]).is_err(), "not while a take rolls");
    }

    /// The sidecar of a file names the strip and the side of each track, and null for a track of no strip.
    #[test]
    fn the_sidecar_names_the_strip_and_the_side() {
        let mut sprockets = Sprockets::fresh();
        record_strips(&mut sprockets, &[strip(5, true)]).unwrap();
        (sprockets.tracks[2].flow, sprockets.tracks[2].arm) = ("wbs-other".into(), true);
        let sidecar = crate::mix_follow::sidecar(&sprockets, "take.wav", "01:00:00:00", 0, &[0, 1, 2], &uuid::Uuid::nil());
        assert_eq!((sidecar["tracks"][0]["strip"].clone(), sidecar["tracks"][0]["side"].clone()), (json!(5), json!(1)));
        assert_eq!((sidecar["tracks"][1]["strip"].clone(), sidecar["tracks"][1]["side"].clone()), (json!(5), json!(2)));
        assert_eq!((sidecar["tracks"][2]["strip"].clone(), sidecar["tracks"][2]["side"].clone()), (json!(null), json!(null)));
    }
}

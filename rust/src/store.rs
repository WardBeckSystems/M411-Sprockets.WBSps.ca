// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The settings of SPROCKETS in sprockets.json beside the log.
//!
//! Why a separate file: the file format is one job, apart from the state and the API (Application Programming Interface). lib.rs calls `save` after each
//! POST and `restore` at the start.

use super::folders::RECENT;
use super::timecode::{timecode_label, timecode_parse};
use super::{lock, state, FRAME_RATES, GAP_DECIBELS, MOST_TRACKS, TRIM_DECIBELS};
use serde_json::{json, Value};
use std::path::PathBuf;

/// Gives the path of sprockets.json (beside the log).
fn file() -> PathBuf {
    wbs_log::log_path().with_file_name("sprockets.json")
}

/// Writes the settings to sprockets.json. Tests do not write.
pub(super) fn save() {
    if cfg!(test) {
        return;
    }
    let sprockets = lock(state());
    let saved = json!({
        "tracks": sprockets.tracks.iter().map(|track| json!({"flow": track.flow, "ch": track.channel, "gain_db": track.gain_decibels, "lo_db": track.low_decibels, "hi_db": track.high_decibels, "gap_db": track.gap_decibels, "scratch": track.scratch, "arm": track.arm, "strip": track.strip, "side": track.side})).collect::<Vec<_>>(),
        "in": sprockets.timecode_in.map(|samples_of_day| timecode_label(samples_of_day, &sprockets.frame_rate)), "out": sprockets.timecode_out.map(|samples_of_day| timecode_label(samples_of_day, &sprockets.frame_rate)),
        "fps": sprockets.frame_rate, "follow_mix": sprockets.follow_mix, "folder": sprockets.folder, "recent": sprockets.recent,
        "film": {"input": sprockets.film.input, "offset_perfs": sprockets.film.offset_perforations},
        "declared": super::declaration::saved(),
    });
    drop(sprockets);
    if let Err(error) = std::fs::write(file(), serde_json::to_string_pretty(&saved).unwrap_or_default()) {
        wbs_log::warn("sprockets", &format!("could not save {}: {error}", file().display()));
    }
}

/// Reads the settings back from sprockets.json: the rack as it was left.
///
/// Why: a restart keeps the tracks, IN, OUT, the rate, the folders and the film. A restart never switches capture on.
pub(super) fn restore() {
    let Ok(text) = std::fs::read_to_string(file()) else { return };
    let Ok(saved) = serde_json::from_str::<Value>(&text) else { return };
    super::declaration::restore(&saved["declared"]);
    let mut sprockets = lock(state());
    if let Some(follow) = saved.get("follow_mix").and_then(Value::as_bool) { sprockets.follow_mix = follow; }
    if let Some(text) = saved.get("fps").and_then(Value::as_str).filter(|text| FRAME_RATES.contains(text)) { sprockets.frame_rate = text.to_string(); }
    if let Some(text) = saved.get("folder").and_then(Value::as_str).filter(|text| !text.is_empty()) { sprockets.folder = text.to_string(); }
    if let Some(recent) = saved.get("recent").and_then(Value::as_array) {
        sprockets.recent = recent.iter().filter_map(Value::as_str).filter(|text| !text.is_empty()).take(RECENT).map(str::to_string).collect();
    }
    if let Some(film) = saved.get("film") {
        if let Some(value) = film.get("input").and_then(Value::as_str) { sprockets.film.input = value.to_string(); }
        if let Some(value) = film.get("offset_perfs").and_then(Value::as_u64) { sprockets.film.offset_perforations = value as u32; }
    }
    let frame_rate = sprockets.frame_rate.clone();
    sprockets.timecode_in = saved.get("in").and_then(Value::as_str).and_then(|label| timecode_parse(label, &frame_rate).ok());
    sprockets.timecode_out = saved.get("out").and_then(Value::as_str).and_then(|label| timecode_parse(label, &frame_rate).ok());
    if let Some(Value::Array(saved_tracks)) = saved.get("tracks") {
        let blank = sprockets.tracks[0].clone();
        sprockets.tracks.resize(saved_tracks.len().clamp(1, MOST_TRACKS), blank);
        sprockets.film.tracks = sprockets.tracks.len();
        for (track_index, track) in saved_tracks.iter().take(MOST_TRACKS).enumerate() {
            let track_state = &mut sprockets.tracks[track_index];
            track_state.flow = track.get("flow").and_then(Value::as_str).unwrap_or_default().to_string();
            track_state.channel = track.get("ch").and_then(Value::as_u64).unwrap_or(0) as usize;
            track_state.gain_decibels = track.get("gain_db").and_then(Value::as_f64).unwrap_or(0.0).clamp(-20.0, 20.0);
            let trim = |key: &str| track.get(key).and_then(Value::as_f64).unwrap_or(0.0).clamp(-TRIM_DECIBELS, TRIM_DECIBELS);
            (track_state.low_decibels, track_state.high_decibels, track_state.gap_decibels) = (trim("lo_db"), trim("hi_db"), trim("gap_db").clamp(0.0, GAP_DECIBELS));
            track_state.scratch = track.get("scratch").and_then(Value::as_bool).unwrap_or(false);
            track_state.arm = track.get("arm").and_then(Value::as_bool).unwrap_or(false);
            // The strip that the track records (record_strips.rs). An older file has none.
            track_state.strip = track.get("strip").and_then(Value::as_u64).unwrap_or(0) as usize;
            track_state.side = if track_state.strip > 0 { track.get("side").and_then(Value::as_u64).unwrap_or(1).clamp(1, 2) as usize } else { 0 };
        }
    }
}

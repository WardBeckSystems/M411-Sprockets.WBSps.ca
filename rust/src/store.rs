// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The settings of SPROCKETS in sprockets.json beside the log.
//!
//! Why a separate file: the file format is one job, apart from the state and the API. lib.rs calls `save` after each
//! POST and `restore` at the start.

use super::folders::RECENT;
use super::timecode::{tc_label, tc_parse};
use super::{lock, state, FPS, GAP_DB, MAX_TRACKS, TRIM_DB};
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
    let g = lock(state());
    let v = json!({
        "tracks": g.tracks.iter().map(|t| json!({"flow": t.flow, "ch": t.ch, "gain_db": t.gain_db, "lo_db": t.lo_db, "hi_db": t.hi_db, "gap_db": t.gap_db, "scratch": t.scratch, "arm": t.arm})).collect::<Vec<_>>(),
        "in": g.tc_in.map(|s| tc_label(s, &g.fps)), "out": g.tc_out.map(|s| tc_label(s, &g.fps)),
        "fps": g.fps, "folder": g.folder, "recent": g.recent,
        "film": {"input": g.film.input, "offset_perfs": g.film.offset_perfs},
    });
    drop(g);
    if let Err(e) = std::fs::write(file(), serde_json::to_string_pretty(&v).unwrap_or_default()) {
        wbs_log::warn("sprockets", &format!("could not save {}: {e}", file().display()));
    }
}

/// Reads the settings back from sprockets.json: the rack as it was left.
///
/// Why: a restart keeps the tracks, IN, OUT, the rate, the folders and the film. A restart never switches capture on.
pub(super) fn restore() {
    let Ok(text) = std::fs::read_to_string(file()) else { return };
    let Ok(v) = serde_json::from_str::<Value>(&text) else { return };
    let mut g = lock(state());
    if let Some(f) = v.get("fps").and_then(Value::as_str).filter(|f| FPS.contains(f)) { g.fps = f.to_string(); }
    if let Some(f) = v.get("folder").and_then(Value::as_str).filter(|f| !f.is_empty()) { g.folder = f.to_string(); }
    if let Some(r) = v.get("recent").and_then(Value::as_array) {
        g.recent = r.iter().filter_map(Value::as_str).filter(|f| !f.is_empty()).take(RECENT).map(str::to_string).collect();
    }
    if let Some(f) = v.get("film") {
        if let Some(x) = f.get("input").and_then(Value::as_str) { g.film.input = x.to_string(); }
        if let Some(x) = f.get("offset_perfs").and_then(Value::as_u64) { g.film.offset_perfs = x as u32; }
    }
    let fps = g.fps.clone();
    g.tc_in = v.get("in").and_then(Value::as_str).and_then(|s| tc_parse(s, &fps).ok());
    g.tc_out = v.get("out").and_then(Value::as_str).and_then(|s| tc_parse(s, &fps).ok());
    if let Some(Value::Array(ts)) = v.get("tracks") {
        let blank = g.tracks[0].clone();
        g.tracks.resize(ts.len().clamp(1, MAX_TRACKS), blank);
        g.film.tracks = g.tracks.len();
        for (i, t) in ts.iter().take(MAX_TRACKS).enumerate() {
            let tr = &mut g.tracks[i];
            tr.flow = t.get("flow").and_then(Value::as_str).unwrap_or_default().to_string();
            tr.ch = t.get("ch").and_then(Value::as_u64).unwrap_or(0) as usize;
            tr.gain_db = t.get("gain_db").and_then(Value::as_f64).unwrap_or(0.0).clamp(-20.0, 20.0);
            let trim = |k: &str| t.get(k).and_then(Value::as_f64).unwrap_or(0.0).clamp(-TRIM_DB, TRIM_DB);
            (tr.lo_db, tr.hi_db, tr.gap_db) = (trim("lo_db"), trim("hi_db"), trim("gap_db").clamp(0.0, GAP_DB));
            tr.scratch = t.get("scratch").and_then(Value::as_bool).unwrap_or(false);
            tr.arm = t.get("arm").and_then(Value::as_bool).unwrap_or(false);
        }
    }
}

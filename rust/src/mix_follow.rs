// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! What SPROCKETS records by default, and the sidecar of each file.
//!
//! Why: the user asked for it (user, 2026-12-22: "I want to be able to see ... all the channels that make up the master M1 M2", "this is what should be
//! routed to the sprockets by defaults", "the things and where they are in space ... in time ... with a full SDP and ANC data on what is in there and what
//! is made of as a side car when recording").
//!
//! - `follow_mix`: with it on (the default) and no track picked by hand, a capture records the masters M1 and M2 and every source that sums into them,
//!   one track each, from `wbs_rackio::manifest`. A track picked by hand is never overwritten, unless FOLLOW MIX is switched on again.
//! - The sidecar: each recorded file `<name>.wav` gets `<name>.wav.json` beside it: the start (time code and samples), the tracks, the masters with every
//!   source (its SDP (Session Description Protocol), its place in space (pan) and time (delay)) and the ANC (ancillary) data that rides with the mix.
//!   Its `asset` names the recording by its UUID (Universally Unique Identifier), so that a renamed file is still found (identity.rs).

use super::capture_context::{self, Facts};
use super::{Sprockets, Track, MOST_TRACKS};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use uuid::Uuid;
use wbs_rackio::manifest::{anc_snapshot, manifest_json, snapshot, source_sdp, MixSource};

/// Gives the flows to record, in order: each master's own flow, then the sources of the masters, each once. Each is `(flow, label)`.
pub(super) fn default_flows() -> Vec<(String, String)> {
    let mut flows: Vec<(String, String)> = Vec::new();
    let mut add = |flow: &str, label: String| {
        if !flow.is_empty() && !flows.iter().any(|(existing, _)| existing == flow) {
            flows.push((flow.to_string(), label));
        }
    };
    let masters = snapshot();
    for manifest in &masters {
        add(&manifest.flow, format!("{} {}", manifest.master, manifest.label));
    }
    for manifest in &masters {
        for source in &manifest.sources {
            add(&source.flow, source.label.clone());
        }
    }
    flows.truncate(MOST_TRACKS);
    flows
}

/// Puts the default flows on the tracks, armed, each the mono sum of its flow. Gives how many tracks it set.
///
/// Why: `follow_mix`. It sets nothing when there is nothing to follow.
pub(super) fn follow_mix(sprockets: &mut Sprockets) -> usize {
    let flows = default_flows();
    if flows.is_empty() {
        return 0;
    }
    let blank = Track { flow: String::new(), label: String::new(), channel: 0, gain_decibels: 0.0, low_decibels: 0.0, high_decibels: 0.0, gap_decibels: 0.0, scratch: false, arm: false, peak: 0.0, rms: 0.0, inputs: Vec::new(), strip: 0, side: 0 };
    sprockets.tracks.resize(flows.len().max(sprockets.tracks.len()).clamp(1, MOST_TRACKS), blank);
    sprockets.film.tracks = sprockets.tracks.len();
    for (track_index, track) in sprockets.tracks.iter_mut().enumerate() {
        match flows.get(track_index) {
            Some((flow, label)) => (track.flow, track.label, track.channel, track.arm, track.strip, track.side) = (flow.clone(), label.clone(), 0, true, 0, 0),
            None => track.arm = false,
        }
    }
    sprockets.dirty = true;
    flows.len()
}

/// True when no track has a flow: nothing was picked by hand.
pub(super) fn tracks_are_blank(sprockets: &Sprockets) -> bool {
    sprockets.tracks.iter().all(|track| track.flow.is_empty())
}

/// Gives the sidecar of a file as JSON (JavaScript Object Notation).
pub(super) fn sidecar(sprockets: &Sprockets, file_name: &str, timecode: &str, start_sample: u64, tracks: &[usize], identifier: &Uuid) -> Value {
    let masters = snapshot();
    let find_source = |flow: &str| -> Option<MixSource> { masters.iter().flat_map(|manifest| manifest.sources.iter()).find(|source| source.flow == flow).cloned() };
    let recorded: Vec<Value> = tracks
        .iter()
        .map(|&track_index| {
            let track = &sprockets.tracks[track_index];
            let source = find_source(&track.flow).or_else(|| {
                masters.iter().find(|manifest| manifest.flow == track.flow).map(|manifest| MixSource {
                    flow: manifest.flow.clone(), label: manifest.label.clone(), owner: manifest.master.clone(), view: String::new(), level_decibels: 0.0, channels: 2, rate_hertz: 48_000, pan: None, delay_samples: None,
                })
            });
            // `strip` and `side`: the FADERS strip that the track records (record_strips.rs); null for another track.
            json!({
                "n": track_index + 1, "flow": track.flow, "label": track.label, "channel": track.channel, "gain_db": track.gain_decibels, "scratch": track.scratch,
                "strip": (track.strip > 0).then_some(track.strip), "side": (track.strip > 0).then_some(track.side),
                "member_of": masters.iter().filter(|manifest| manifest.sources.iter().any(|candidate| candidate.flow == track.flow)).map(|manifest| manifest.master.clone()).collect::<Vec<_>>(),
                "is_master": masters.iter().find(|manifest| manifest.flow == track.flow).map(|manifest| manifest.master.clone()),
                "pan": source.as_ref().and_then(|found| found.pan), "delay_samples": source.as_ref().and_then(|found| found.delay_samples),
                "sdp": source.as_ref().map(source_sdp),
            })
        })
        .collect();
    let context = capture_context::context(&Facts::of(sprockets, tracks));
    json!({
        "schema": "wbs-sprockets-sidecar/1",
        "file": file_name,
        "asset": {"uuid": identifier.to_string(), "audio_sha256": null},
        "start": {"timecode_utc": timecode, "timecode_rate": sprockets.frame_rate, "sample_since_unix_epoch": start_sample, "rate_hertz": super::RATE},
        "tracks": recorded,
        "masters": manifest_json(&masters),
        "anc": anc_snapshot(),
        "follow_mix": sprockets.follow_mix,
        // The same as in the file (capture_context.rs). The writer thread adds the changes.
        "capture_context": context,
        "capture_context_changes": [],
    })
}

/// Gives the path of the sidecar of the file at `path`.
fn sidecar_path(path: &Path) -> PathBuf {
    let mut text = path.as_os_str().to_owned();
    text.push(".json");
    text.into()
}

/// Puts the checksum of the closed file at `path` in its sidecar. Why: the writer thread calls it at the close. A sidecar
/// that is gone, or that is of another recording, stays as it is: the file itself has the checksum too.
pub(super) fn seal_sidecar(path: &Path, identifier: &Uuid, checksum: &str) {
    change_sidecar(path, identifier, |content| content["asset"]["audio_sha256"] = json!(checksum));
}

/// Changes the sidecar of the file at `path`. A sidecar that is gone, or that is of another recording, stays as it is.
pub(super) fn change_sidecar(path: &Path, identifier: &Uuid, change: impl FnOnce(&mut Value)) {
    let sidecar = sidecar_path(path);
    let Some(mut content) = std::fs::read_to_string(&sidecar).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()) else { return };
    if content["asset"]["uuid"] != json!(identifier.to_string()) {
        return;
    }
    change(&mut content);
    // Beside it, then over it: a crash leaves the old sidecar or the new one, never half of one.
    let new = sidecar.with_extension("json.new");
    let written = std::fs::write(&new, serde_json::to_string_pretty(&content).unwrap_or_default()).and_then(|_| std::fs::rename(&new, &sidecar));
    if let Err(error) = written {
        wbs_log::warn("sprockets", &format!("could not write the sidecar {}: {error}", sidecar.display()));
    }
}

/// Writes the sidecar of the file at `path` beside it (`<name>.wav.json`). Why: the writer thread calls it when a file opens, and derive.rs for each file it makes. A failure is told in the log only.
pub(super) fn write_sidecar(path: &Path, sidecar_json: &Value) {
    let sidecar = sidecar_path(path);
    if let Err(error) = std::fs::write(&sidecar, serde_json::to_string_pretty(sidecar_json).unwrap_or_default()) {
        wbs_log::warn("sprockets", &format!("could not write the sidecar {}: {error}", sidecar.display()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wbs_rackio::manifest::{register, MixManifest};

    #[test]
    fn the_default_flows_are_the_masters_then_their_sources_each_once() {
        let source = |flow: &str| MixSource { flow: flow.into(), label: flow.into(), owner: "M457".into(), view: "premix".into(), level_decibels: 0.0, channels: 1, rate_hertz: 48_000, pan: None, delay_samples: None };
        register("sprockets-test", move || vec![
            MixManifest { master: "T1".into(), flow: "t1-out".into(), label: "ONE".into(), sources: vec![source("mic"), source("line")] },
            MixManifest { master: "T2".into(), flow: "t2-out".into(), label: "TWO".into(), sources: vec![source("mic")] },
        ]);
        let flows: Vec<String> = default_flows().into_iter().map(|(flow, _)| flow).collect();
        let at = |name: &str| flows.iter().position(|flow| flow == name).unwrap();
        assert!(at("t1-out") < at("mic") && at("t2-out") < at("mic") && at("mic") < at("line"));
        assert_eq!(flows.iter().filter(|flow| *flow == "mic").count(), 1);
    }

    #[test]
    fn a_recorded_file_gets_a_sidecar_with_sdp_place_time_and_anc() {
        use wbs_rackio::manifest::{register_places, Placed};
        let source = MixSource { flow: "side-mic".into(), label: "SIDE MIC".into(), owner: "FADERS".into(), view: "faders".into(), level_decibels: -3.0, channels: 1, rate_hertz: 48_000, pan: None, delay_samples: None };
        register("sidecar-test", move || vec![MixManifest { master: "S1".into(), flow: "s1-out".into(), label: "S ONE".into(), sources: vec![source.clone()] }]);
        register_places("sidecar-test", || vec![Placed { flow: "side-mic".into(), across: 0.25, ahead: 0.5, delay_seconds: Some(0.02) }]);
        wbs_rackio::manifest::register_anc("sidecar-test", || json!({"tc": true}));
        let mut sprockets = Sprockets::fresh();
        sprockets.tracks[0].flow = "side-mic".into();
        sprockets.tracks[0].arm = true;
        let sidecar_json = sidecar(&sprockets, "take.wav", "01:02:03:04", 123, &[0], &Uuid::nil());
        let track = &sidecar_json["tracks"][0];
        assert_eq!(track["member_of"], json!(["S1"]));
        assert_eq!(track["pan"], json!(0.25));
        assert_eq!(track["delay_samples"], json!(960));
        assert!(track["sdp"].as_str().unwrap().contains("a=x-wbs-mxl-flow:side-mic"));
        assert_eq!(sidecar_json["anc"]["sidecar-test"]["tc"], json!(true));
        let folder = std::env::temp_dir().join(format!("wbs-sidecar-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let wave = folder.join("take.wav");
        write_sidecar(&wave, &sidecar_json);
        let read_back: Value = serde_json::from_str(&std::fs::read_to_string(folder.join("take.wav.json")).unwrap()).unwrap();
        assert_eq!(read_back["schema"], json!("wbs-sprockets-sidecar/1"));
        let _ = std::fs::remove_dir_all(&folder);
    }
}

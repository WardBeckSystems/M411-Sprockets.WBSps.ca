// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The plugin of SPROCKETS for the Tap host: the /api/sprockets route, the devices, the signal path and the parameters.
//!
//! Why a separate file: the host contract (wbs_plugin) is one job, apart from the machine. lib.rs re-exports `plug`.

use wbs_plugin::reply::loads_object;
use wbs_plugin::{json_reply, Plugin, RouteResult};

/// The SPROCKETS plugin. Why: the host calls it for /api/sprockets and the devices list.
struct SprocketsPlugin;

impl Plugin for SprocketsPlugin {
    wbs_plugin::endpoints!();
    fn name(&self) -> &'static str {
        "sprockets"
    }

    /// Why: the host writes the start of each other POST in its log, and a declaration can have the name of a person in it.
    fn quiet_post(&self, path: &str, _body: &str) -> bool {
        path == "/api/sprockets/declaration"
    }

    fn devices(&self) -> Vec<wbs_plugin::Device> {
        crate::devices()
    }

    fn get(&self, path: &str, query: &str) -> Option<RouteResult> {
        match path {
            "/api/sprockets" => Some(Ok(json_reply(&crate::status()))),
            "/api/sprockets/asset" => Some(crate::asset(query).map(|reply| json_reply(&reply))),
            "/api/sprockets/declaration" => Some(Ok(json_reply(&crate::declarations()))),
            "/api/sprockets/replay" => Some(crate::replay(query).map(|reply| json_reply(&reply))),
            // what each master is made of, every source with its SDP, place in space and time, and the ANC (ancillary) data (the flux capacitor's list)
            "/api/mixmanifest" => Some(Ok(json_reply(&serde_json::json!({"masters": wbs_rackio::manifest::manifest_json(&wbs_rackio::manifest::snapshot()), "anc": wbs_rackio::manifest::anc_snapshot()})))),
            _ => None,
        }
    }

    fn post(&self, path: &str, body: &str) -> Option<RouteResult> {
        match path {
            "/api/sprockets" => Some(loads_object(body).and_then(|changes| crate::post(&changes)).map(|reply| json_reply(&reply))),
            "/api/sprockets/asset" => Some(loads_object(body).and_then(|request| crate::derive(&request)).map(|reply| json_reply(&reply))),
            "/api/sprockets/declaration" => Some(loads_object(body).and_then(|changes| crate::declare(&changes)).map(|reply| json_reply(&reply))),
            _ => None,
        }
    }
}

/// The application, as it declares itself (wbs_plugin::shape): its name, model, domain and the MXL (Media eXchange Layer) flows it makes.
///
/// Why: the SDP (Session Description Protocol) and the NMOS (Networked Media Open Specifications) senders tag each flow with its app, its domain and the domain's shape.
pub static APP: wbs_plugin::shape::App = wbs_plugin::shape::App { name: "SPROCKETS", model: "M411", domain: wbs_plugin::shape::Domain::Playout, flows: &["wbs-sprockets"] };

/// Plugs the M411 tracks into the host: the route, the signal path and the parameters. It starts the machine 3 s later.
///
/// Why: the Tap host calls it at its start.
pub fn plug() {
    wbs_plugin::shape::declare(&APP);
    wbs_plugin::register(&SprocketsPlugin);
    wbs_plugin::path::provide(hop);
    wbs_plugin::params::declare(params());
    // The M411 tracks receive again after the MXL engine is up.
    wbs_plugin::spawn_named("sprockets-start", || {
        std::thread::sleep(std::time::Duration::from_secs(3));
        crate::start();
    });
}

/// Gives the signal path of the heads of SPROCKETS (wbs_plugin::path): the input and the settings of each M411 track,
/// then the record head or the play head.
///
/// Why: the path view shows what a flow went through.
fn hop(flow: &str) -> Option<wbs_plugin::path::Hop> {
    use wbs_plugin::path::Hop;
    let play = match flow {
        crate::FLOW => false,
        crate::FILM_FLOW => true,
        _ => return None,
    };
    let status = crate::status();
    let mut hop = Hop::new();
    let mut tracks = Vec::new();
    for (track_index, track) in status["tracks"].as_array().into_iter().flatten().enumerate() {
        let flow_name = track["flow"].as_str().unwrap_or("");
        if flow_name.is_empty() {
            continue;
        }
        hop = hop.flow(flow_name);
        let mut summary = format!("M411 track {} (channel {}): gain {:+.1} dB", track_index + 1, track["ch"].as_u64().unwrap_or(0), track["gain_db"].as_f64().unwrap_or(0.0));
        for (key, name) in [("lo_db", "LF"), ("hi_db", "HF")] {
            let decibels = track[key].as_f64().unwrap_or(0.0);
            if decibels != 0.0 {
                summary.push_str(&format!(", {name} {decibels:+.1} dB"));
            }
        }
        if track["scratch"].as_bool().unwrap_or(false) {
            summary.push_str(", SCRATCH filter in");
        }
        if track["arm"].as_bool().unwrap_or(false) {
            summary.push_str(", armed");
        }
        tracks.push(summary);
    }
    if !tracks.is_empty() {
        hop = hop.step(tracks.join("; "));
    }
    // The play head reads the last seconds of what the record head took, from a loop in memory (engine.rs): it is a
    // confidence head, not a player of the files. The film is its origin. The record head with no track set waits for
    // one by design (idle). Why: the signal map, XTM (Ward-Beck XTM console) #25; the words, XTM #430.
    Some(if play {
        hop.origin("mag film: the SPROCKETS record head").step("Read back off the play head from a loop in memory, a few perforations after the record head (the BWF files on the disk are not played)")
    } else if tracks.is_empty() {
        hop.step("SPROCKETS record head: the M411 tracks, one channel each").idle()
    } else {
        hop.step("SPROCKETS record head: the M411 tracks, one channel each")
    })
}

/// Gives the parameters of SPROCKETS for the registry: CAPTURE, the frame rate, IN and OUT, and the first eight M411
/// tracks (sprockets/<n>/…). A machine with more than eight tracks keeps the others on /api/sprockets only.
///
/// Why: the registry (`wbs_plugin::params`) gives them to IS-07, IS-12, the API (Application Programming Interface) card and LOGIC.
pub fn params() -> Vec<wbs_plugin::params::Parameter> {
    use wbs_plugin::params::Parameter;
    const MODULE: &str = "sprockets";
    const API_PATH: &str = "/api/sprockets";
    let mut parameters = vec![
        Parameter::boolean(MODULE, "sprockets/capture", "SPROCKETS · CAPTURE").read(API_PATH, "/capture").write(API_PATH, r#"{"capture": $v}"#),
        Parameter::options(MODULE, "sprockets/fps", "SPROCKETS · FPS", &crate::FRAME_RATES).read(API_PATH, "/fps").write(API_PATH, r#"{"fps": $v}"#),
        Parameter::boolean(MODULE, "sprockets/av", "SPROCKETS · A/V REC").read(API_PATH, "/av/running").write(API_PATH, r#"{"av": $v}"#),
        Parameter::boolean(MODULE, "sprockets/av_alarm", "SPROCKETS · A/V ALARM").read(API_PATH, "/av/alarm"),
        Parameter::text(MODULE, "sprockets/in", "SPROCKETS · IN").read(API_PATH, "/in").write(API_PATH, r#"{"in": $v}"#),
        Parameter::text(MODULE, "sprockets/out", "SPROCKETS · OUT").read(API_PATH, "/out").write(API_PATH, r#"{"out": $v}"#),
    ];
    for track_number in 1..=crate::TRACKS {
        let (path, label, pointer) = (format!("sprockets/{track_number}"), format!("M411 TRACK {track_number}"), format!("/tracks/{}", track_number - 1));
        let body = |key: &str| format!(r#"{{"track": {{"n": {track_number}, "{key}": $v}}}}"#);
        parameters.push(Parameter::number(MODULE, format!("{path}/gain"), format!("{label} · GAIN"), -20.0, 20.0, "dB", 0.5).read(API_PATH, format!("{pointer}/gain_db")).write(API_PATH, body("gain_db")));
        parameters.push(Parameter::boolean(MODULE, format!("{path}/arm"), format!("{label} · ARM")).read(API_PATH, format!("{pointer}/arm")).write(API_PATH, body("arm")));
        parameters.push(Parameter::boolean(MODULE, format!("{path}/scratch"), format!("{label} · SCRATCH")).read(API_PATH, format!("{pointer}/scratch")).write(API_PATH, body("scratch")));
        parameters.push(Parameter::text(MODULE, format!("{path}/input"), format!("{label} · INPUT")).read(API_PATH, format!("{pointer}/flow")).write(API_PATH, body("flow")));
    }
    parameters
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_parameter_reads_a_value_and_its_body_parses() {
        let status = crate::status();
        let tracks = status["tracks"].as_array().map(|app| app.len()).unwrap_or(0);
        for parameter in super::params() {
            let (_, pointer) = parameter.get.as_ref().unwrap();
            // A machine with fewer than eight tracks reads nothing for the others.
            let beyond = pointer.strip_prefix("/tracks/").and_then(|rest| rest.split('/').next()).and_then(|index| index.parse::<usize>().ok()).is_some_and(|index| index >= tracks);
            assert!(beyond || status.pointer(pointer).is_some(), "{} reads nothing at {pointer}", parameter.path);
            let probe = match &parameter.kind {
                wbs_plugin::params::Kind::Enum(options) => serde_json::json!(options[0]),
                wbs_plugin::params::Kind::Text => serde_json::json!(""),
                _ => serde_json::json!(0),
            };
            if parameter.set.is_some() {
                parameter.body(&probe).unwrap_or_else(|error| panic!("{error}"));
            }
        }
    }

    /// Track 1 given a flow joins the record head's path; given none it leaves it. Why: the SDP contract
    /// (host/tests/sdp_paths.rs): the path follows what is added to the machine and what is taken from it.
    #[test]
    fn the_path_follows_what_is_added_and_taken() {
        use wbs_plugin::path::Input;
        let post = |changes: serde_json::Value| crate::post(changes.as_object().unwrap()).unwrap();
        let input = Input::Flow("wbs-path-test-sprockets".into());
        assert!(super::hop("wbs-not-sprockets").is_none());
        post(serde_json::json!({"track": {"n": 1, "flow": ""}}));
        assert!(!super::hop(crate::FLOW).unwrap().inputs.contains(&input));
        post(serde_json::json!({"track": {"n": 1, "flow": "wbs-path-test-sprockets", "gain_db": 3}}));
        let hop = super::hop(crate::FLOW).unwrap();
        assert!(hop.inputs.contains(&input), "a track added: its flow feeds the record head");
        assert!(hop.steps.iter().any(|step| step.contains("M411 track 1 ")), "{:?}", hop.steps);
        post(serde_json::json!({"track": {"n": 1, "flow": ""}}));
        let hop = super::hop(crate::FLOW).unwrap();
        assert!(!hop.inputs.contains(&input), "the track taken: its flow is gone");
        assert!(!hop.steps.iter().any(|step| step.contains("M411 track 1 ")), "{:?}", hop.steps);
    }

    /// The route makes a new file only from a recording that is named; the work itself is tested in derive_tests.rs.
    #[test]
    fn the_asset_route_refuses_a_request_with_no_recording() {
        use wbs_plugin::Plugin;
        for body in ["{}", r#"{"uuid": "../take.wav", "make": "export"}"#, r#"{"uuid": "00000000-0000-0000-0000-000000000000", "make": "overwrite"}"#] {
            assert!(super::SprocketsPlugin.post("/api/sprockets/asset", body).unwrap().is_err(), "{body}");
        }
        assert!(super::SprocketsPlugin.post("/api/sprockets/other", "{}").is_none());
    }

    #[test]
    fn declares_itself() {
        wbs_plugin::shape::declare(&super::APP);
        let app = wbs_plugin::shape::app_of("wbs-sprockets-play").expect("wbs-sprockets-play has its app");
        assert_eq!((app.name, app.domain), ("SPROCKETS", wbs_plugin::shape::Domain::Playout));
    }
}

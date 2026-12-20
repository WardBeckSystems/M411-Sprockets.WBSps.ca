// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The plugin of SPROCKETS for the Tap host: the /api/sprockets route, the devices, the signal path and the parameters.
//!
//! Why a separate file: the host contract (wbs_plugin) is one job, apart from the machine. lib.rs re-exports `plug`.

use wbs_plugin::reply::loads_obj;
use wbs_plugin::{json_reply, Plugin, RouteResult};

/// The SPROCKETS plugin. Why: the host calls it for /api/sprockets and the devices list.
struct SprocketsPlugin;

impl Plugin for SprocketsPlugin {
    wbs_plugin::endpoints!();
    fn name(&self) -> &'static str {
        "sprockets"
    }

    fn devices(&self) -> Vec<wbs_plugin::Device> {
        crate::devices()
    }

    fn get(&self, path: &str, _query: &str) -> Option<RouteResult> {
        match path {
            "/api/sprockets" => Some(Ok(json_reply(&crate::status()))),
            _ => None,
        }
    }

    fn post(&self, path: &str, body: &str) -> Option<RouteResult> {
        match path {
            "/api/sprockets" => Some(loads_obj(body).and_then(|d| crate::post(&d)).map(|v| json_reply(&v))),
            _ => None,
        }
    }
}

/// The application, as it declares itself (wbs_plugin::shape): its name, model, domain and the MXL flows it makes.
///
/// Why: the SDP and the NMOS senders tag each flow with its app, its domain and the domain's shape.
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
    let st = crate::status();
    let mut h = Hop::new();
    let mut tracks = Vec::new();
    for (k, t) in st["tracks"].as_array().into_iter().flatten().enumerate() {
        let f = t["flow"].as_str().unwrap_or("");
        if f.is_empty() {
            continue;
        }
        h = h.flow(f);
        let mut s = format!("M411 track {} (channel {}): gain {:+.1} dB", k + 1, t["ch"].as_u64().unwrap_or(0), t["gain_db"].as_f64().unwrap_or(0.0));
        for (key, name) in [("lo_db", "LF"), ("hi_db", "HF")] {
            let v = t[key].as_f64().unwrap_or(0.0);
            if v != 0.0 {
                s.push_str(&format!(", {name} {v:+.1} dB"));
            }
        }
        if t["scratch"].as_bool().unwrap_or(false) {
            s.push_str(", SCRATCH filter in");
        }
        if t["arm"].as_bool().unwrap_or(false) {
            s.push_str(", armed");
        }
        tracks.push(s);
    }
    if !tracks.is_empty() {
        h = h.step(tracks.join("; "));
    }
    // The play head reads the mag film off the disk, so the film is its origin. The record head with no track set
    // waits for one by design (idle). Why: the signal map, XTM #25.
    Some(if play {
        h.origin("mag film: SPROCKETS BWF files").step("Recorded to the mag film (BWF files, time-stamped with house timecode), played back off the play head")
    } else if tracks.is_empty() {
        h.step("SPROCKETS record head: the M411 tracks, one channel each").idle()
    } else {
        h.step("SPROCKETS record head: the M411 tracks, one channel each")
    })
}

/// Gives the parameters of SPROCKETS for the registry: CAPTURE, the frame rate, IN and OUT, and the first eight M411
/// tracks (sprockets/<n>/…). A machine with more than eight tracks keeps the others on /api/sprockets only.
///
/// Why: the registry (wbs_plugin::params) gives them to IS-07, IS-12, the API card and LOGIC.
pub fn params() -> Vec<wbs_plugin::params::Param> {
    use wbs_plugin::params::Param;
    const M: &str = "sprockets";
    const A: &str = "/api/sprockets";
    let mut v = vec![
        Param::boolean(M, "sprockets/capture", "SPROCKETS · CAPTURE").read(A, "/capture").write(A, r#"{"capture": $v}"#),
        Param::options(M, "sprockets/fps", "SPROCKETS · FPS", &crate::FPS).read(A, "/fps").write(A, r#"{"fps": $v}"#),
        Param::text(M, "sprockets/in", "SPROCKETS · IN").read(A, "/in").write(A, r#"{"in": $v}"#),
        Param::text(M, "sprockets/out", "SPROCKETS · OUT").read(A, "/out").write(A, r#"{"out": $v}"#),
    ];
    for n in 1..=crate::TRACKS {
        let (p, l, r) = (format!("sprockets/{n}"), format!("M411 TRACK {n}"), format!("/tracks/{}", n - 1));
        let b = |k: &str| format!(r#"{{"track": {{"n": {n}, "{k}": $v}}}}"#);
        v.push(Param::number(M, format!("{p}/gain"), format!("{l} · GAIN"), -20.0, 20.0, "dB", 0.5).read(A, format!("{r}/gain_db")).write(A, b("gain_db")));
        v.push(Param::boolean(M, format!("{p}/arm"), format!("{l} · ARM")).read(A, format!("{r}/arm")).write(A, b("arm")));
        v.push(Param::boolean(M, format!("{p}/scratch"), format!("{l} · SCRATCH")).read(A, format!("{r}/scratch")).write(A, b("scratch")));
        v.push(Param::text(M, format!("{p}/input"), format!("{l} · INPUT")).read(A, format!("{r}/flow")).write(A, b("flow")));
    }
    v
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_parameter_reads_a_value_and_its_body_parses() {
        let st = crate::status();
        let tracks = st["tracks"].as_array().map(|a| a.len()).unwrap_or(0);
        for p in super::params() {
            let (_, ptr) = p.get.as_ref().unwrap();
            // A machine with fewer than eight tracks reads nothing for the others.
            let beyond = ptr.strip_prefix("/tracks/").and_then(|r| r.split('/').next()).and_then(|i| i.parse::<usize>().ok()).is_some_and(|i| i >= tracks);
            assert!(beyond || st.pointer(ptr).is_some(), "{} reads nothing at {ptr}", p.path);
            let probe = match &p.kind {
                wbs_plugin::params::Kind::Enum(o) => serde_json::json!(o[0]),
                wbs_plugin::params::Kind::Text => serde_json::json!(""),
                _ => serde_json::json!(0),
            };
            p.body(&probe).unwrap_or_else(|e| panic!("{e}"));
        }
    }

    /// Track 1 given a flow joins the record head's path; given none it leaves it. Why: the SDP contract
    /// (host/tests/sdp_paths.rs): the path follows what is added to the machine and what is taken from it.
    #[test]
    fn the_path_follows_what_is_added_and_taken() {
        use wbs_plugin::path::Input;
        let post = |v: serde_json::Value| crate::post(v.as_object().unwrap()).unwrap();
        let f = Input::Flow("wbs-path-test-sprockets".into());
        assert!(super::hop("wbs-not-sprockets").is_none());
        post(serde_json::json!({"track": {"n": 1, "flow": ""}}));
        assert!(!super::hop(crate::FLOW).unwrap().inputs.contains(&f));
        post(serde_json::json!({"track": {"n": 1, "flow": "wbs-path-test-sprockets", "gain_db": 3}}));
        let h = super::hop(crate::FLOW).unwrap();
        assert!(h.inputs.contains(&f), "a track added: its flow feeds the record head");
        assert!(h.steps.iter().any(|s| s.contains("M411 track 1 ")), "{:?}", h.steps);
        post(serde_json::json!({"track": {"n": 1, "flow": ""}}));
        let h = super::hop(crate::FLOW).unwrap();
        assert!(!h.inputs.contains(&f), "the track taken: its flow is gone");
        assert!(!h.steps.iter().any(|s| s.contains("M411 track 1 ")), "{:?}", h.steps);
    }

    #[test]
    fn declares_itself() {
        wbs_plugin::shape::declare(&super::APP);
        let a = wbs_plugin::shape::app_of("wbs-sprockets-play").expect("wbs-sprockets-play has its app");
        assert_eq!((a.name, a.domain), ("SPROCKETS", wbs_plugin::shape::Domain::Playout));
    }
}

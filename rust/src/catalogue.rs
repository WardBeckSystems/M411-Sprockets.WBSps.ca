// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! Tells the asset catalogue of the Audio Tap of each new file that was made from a recording
//! (WardBeckSystems/WBSps.ca-Site-building-tools#150): the catalogue reads the source in the file and keeps the relation, so
//! that everything that was made from a recording is found from it.
//!
//! The file is finished before this, and names its source itself. So a catalogue that is not there never fails an export: it is
//! told in the answer and in the log, and the file can be registered later.
//!
//! It also tells the catalogue of each take at its close (`register_take`, WardBeckSystems/WBSps.ca-Site-building-tools#154):
//! the catalogue keeps the asset with its place, and writes into the asset ledger that the take is sealed. The catalogue knows
//! by the name of the client that SPROCKETS told it, and not a person.

use serde_json::{json, Value};
use wbs_plugin::Reply;

/// The route of the asset catalogue.
const CATALOGUE: &str = "/api/catalogue";
/// The name by which the catalogue knows who told it.
const CLIENT: &str = "sprockets";

/// Registers each file of the answer `made`, and puts `in_catalogue` beside it, with the reason in `not_in_catalogue`.
pub fn register(made: &mut Value) {
    let files = match made.get_mut("files") {
        Some(Value::Array(files)) => files.iter_mut().collect(),
        _ => vec![made],
    };
    for file in files {
        let kept = register_file(&file["path"]);
        if let Err(reason) = &kept {
            wbs_log::warn("sprockets", &format!("{} is not in the catalogue: {reason}", file["path"].as_str().unwrap_or_default()));
        }
        file["in_catalogue"] = json!(kept.is_ok());
        file["not_in_catalogue"] = json!(kept.err());
    }
}

/// Registers a take that the writer closed, on a thread of its own, and gives that thread.
///
/// Why a thread: the catalogue reads the file and waits for its database, and the writer thread has the next file to write.
/// A catalogue that is not there or refuses is told in the log: the take is whole on the disk, and can be registered later
/// (`POST /api/catalogue/unregistered`).
pub fn register_take(path: &std::path::Path) -> Option<std::thread::JoinHandle<()>> {
    let path = path.to_path_buf();
    let tell = move || {
        if let Err(reason) = register_file(&json!(path)) {
            wbs_log::warn("sprockets", &format!("{} is not in the catalogue: {reason}", path.display()));
        }
    };
    std::thread::Builder::new().name("sprockets-catalogue".into()).spawn(tell).map_err(|error| wbs_log::warn("sprockets", &format!("the catalogue is not told of a take: {error}"))).ok()
}

fn register_file(path: &Value) -> Result<(), String> {
    let post = || wbs_plugin::route_post(CATALOGUE, &json!({"action": "register", "path": path}).to_string());
    let reply = wbs_plugin::rewindle::as_client(wbs_plugin::rewindle::Who::named(CLIENT), post);
    match reply {
        None => Err("the catalogue does not run".into()),
        Some(Err(reason)) => Err(reason),
        Some(Ok(Reply::Json(200, _))) => Ok(()),
        Some(Ok(Reply::Json(_, body))) => {
            let body: Value = serde_json::from_slice(&body).unwrap_or_default();
            Err(body["error"].as_str().unwrap_or("the catalogue refuses the file").to_string())
        }
        Some(Ok(_)) => Err("the answer of the catalogue has another form".into()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;
    use wbs_plugin::{Plugin, RouteResult};

    /// A catalogue that keeps the paths, and refuses one of them.
    pub(crate) struct Catalogue;
    pub(crate) static PATHS: Mutex<Vec<String>> = Mutex::new(Vec::new());

    /// Gives the paths of this test that the catalogue was told. Another test closes takes at the same time.
    fn told() -> Vec<String> {
        PATHS.lock().unwrap().iter().filter(|path| path.starts_with("/bin/")).cloned().collect()
    }

    impl Plugin for Catalogue {
        fn name(&self) -> &'static str {
            "catalogue"
        }

        fn post(&self, path: &str, body: &str) -> Option<RouteResult> {
            // A path with "no catalogue" is not answered, as when the catalogue does not run: another test registers this one.
            let body: Value = (path == CATALOGUE && !body.contains("no catalogue")).then(|| serde_json::from_str(body).unwrap())?;
            assert_eq!(body["action"], "register");
            let file = body["path"].as_str().unwrap().to_string();
            let is_refused = file.contains("refused");
            assert_eq!(wbs_plugin::rewindle::client().name, CLIENT, "the catalogue knows who told it");
            PATHS.lock().unwrap().push(file);
            Some(Ok(if is_refused { Reply::Json(409, br#"{"error": "other audio"}"#.to_vec()) } else { Reply::Json(200, b"{}".to_vec()) }))
        }
    }

    #[test]
    fn each_new_file_goes_to_the_catalogue_and_a_refusal_fails_nothing() {
        wbs_plugin::register(&Catalogue);
        let mut nobody = json!({"path": "/bin/no catalogue.wav"});
        register(&mut nobody);
        assert_eq!(nobody, json!({"path": "/bin/no catalogue.wav", "in_catalogue": false, "not_in_catalogue": "the catalogue does not run"}));
        let mut alone = json!({"path": "/bin/take export.wav"});
        register(&mut alone);
        assert_eq!(alone, json!({"path": "/bin/take export.wav", "in_catalogue": true, "not_in_catalogue": null}));
        let mut set = json!({"files": [{"path": "/bin/one.flac"}, {"path": "/bin/refused.flac"}]});
        register(&mut set);
        assert_eq!(set["files"][0]["in_catalogue"], true);
        assert_eq!(set["files"][1], json!({"path": "/bin/refused.flac", "in_catalogue": false, "not_in_catalogue": "other audio"}));
        assert_eq!(told(), ["/bin/take export.wav", "/bin/one.flac", "/bin/refused.flac"]);
        // A take at its close: on another thread, and a refusal ends nothing.
        for take in ["/bin/take.wav", "/bin/refused take.wav"] {
            register_take(std::path::Path::new(take)).unwrap().join().unwrap();
        }
        assert_eq!(told()[3..], ["/bin/take.wav", "/bin/refused take.wav"]);
    }
}

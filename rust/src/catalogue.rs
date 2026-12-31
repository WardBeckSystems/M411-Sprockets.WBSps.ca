// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! Tells the asset catalogue of the Audio Tap of each new file that was made from a recording
//! (WardBeckSystems/WBSps.ca-Site-building-tools#150): the catalogue reads the source in the file and keeps the relation, so
//! that everything that was made from a recording is found from it.
//!
//! The file is finished before this, and names its source itself. So a catalogue that is not there never fails an export: it is
//! told in the answer and in the log, and the file can be registered later.

use serde_json::{json, Value};
use wbs_plugin::Reply;

/// The route of the asset catalogue.
const CATALOGUE: &str = "/api/catalogue";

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

fn register_file(path: &Value) -> Result<(), String> {
    let reply = wbs_plugin::route_post(CATALOGUE, &json!({"action": "register", "path": path}).to_string());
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
mod tests {
    use super::*;
    use std::sync::Mutex;
    use wbs_plugin::{Plugin, RouteResult};

    /// A catalogue that keeps the paths, and refuses one of them.
    struct Catalogue;
    static PATHS: Mutex<Vec<String>> = Mutex::new(Vec::new());

    impl Plugin for Catalogue {
        fn name(&self) -> &'static str {
            "catalogue"
        }

        fn post(&self, path: &str, body: &str) -> Option<RouteResult> {
            let body: Value = (path == CATALOGUE).then(|| serde_json::from_str(body).unwrap())?;
            assert_eq!(body["action"], "register");
            let file = body["path"].as_str().unwrap().to_string();
            let is_refused = file.contains("refused");
            PATHS.lock().unwrap().push(file);
            Some(Ok(if is_refused { Reply::Json(409, br#"{"error": "other audio"}"#.to_vec()) } else { Reply::Json(200, b"{}".to_vec()) }))
        }
    }

    #[test]
    fn each_new_file_goes_to_the_catalogue_and_a_refusal_fails_nothing() {
        let mut alone = json!({"path": "/bin/take export.wav"});
        register(&mut alone);
        assert_eq!(alone, json!({"path": "/bin/take export.wav", "in_catalogue": false, "not_in_catalogue": "the catalogue does not run"}));
        wbs_plugin::register(&Catalogue);
        register(&mut alone);
        assert_eq!(alone, json!({"path": "/bin/take export.wav", "in_catalogue": true, "not_in_catalogue": null}));
        let mut set = json!({"files": [{"path": "/bin/one.flac"}, {"path": "/bin/refused.flac"}]});
        register(&mut set);
        assert_eq!(set["files"][0]["in_catalogue"], true);
        assert_eq!(set["files"][1], json!({"path": "/bin/refused.flac", "in_catalogue": false, "not_in_catalogue": "other audio"}));
        assert_eq!(*PATHS.lock().unwrap(), ["/bin/take export.wav", "/bin/one.flac", "/bin/refused.flac"]);
    }
}

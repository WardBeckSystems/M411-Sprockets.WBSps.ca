// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! What an operator declares for the recordings: the room, the operator, and for each source its microphone, the gain of
//! its microphone preamplifier and its performer (WardBeckSystems/WBSps.ca-Site-building-tools#142).
//!
//! ```text
//! GET  /api/sprockets/declaration
//! POST /api/sprockets/declaration   {room?: text | null, operator?: {name, agreed: true} | null, sources?: [
//!     {flow, channel?: 0 (the whole flow) | 1…, microphone?: {maker, model, pattern?, serial_number?} | null,
//!      preamplifier_gain_db?: number | null, performer?: {name, agreed: true} | null, picked_on?: "FADERS channel 3"}]}
//! ```
//!
//! - A key that is not given stays as it is; `null` takes the declaration back. One wrong key and nothing is changed.
//! - A declaration belongs to a source (a flow and its channel), not to a track: another source on the track must not
//!   keep the microphone of the one before.
//! - Names are personal data. A name needs `agreed: true`: the person agreed to have it in the files. Names are kept in
//!   memory only, so a restart of the Tap forgets them. The host does not log this POST (plugin.rs `quiet_post`), and
//!   `GET /api/sprockets` does not give them.
//! - The room, the microphones and the gains are kept in sprockets.json (store.rs).
//! - `picked_on` marks a microphone that a page sends from a pick on another module. It never replaces or takes back
//!   what an operator declared here.

use super::lock;
use super::timecode::{date_of, wall};
use serde_json::{json, Map, Value};
use std::sync::{Arc, Mutex, OnceLock};

/// The longest text of a declaration, in characters.
const MOST_CHARACTERS: usize = 80;
/// The most sources that have a declaration.
const MOST_SOURCES: usize = 256;
/// The range of the gain of a microphone preamplifier, in decibels.
const PREAMPLIFIER_RANGE: std::ops::RangeInclusive<f64> = -40.0..=100.0;
/// Where a declaration of this route comes from.
const OPERATOR: &str = "declared by the operator";
/// How the origin of a picked microphone starts.
const PICKED: &str = "picked on ";
/// The declarations of a source: their keys.
const SOURCE_FIELDS: [&str; 3] = ["microphone", "preamplifier_gain_db", "performer"];

/// The declarations of one source: `fields` has only what was declared, each as `{value, source, declared_at}`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Source {
    pub flow: String,
    /// 0: the whole flow. n: channel n.
    pub channel: usize,
    pub fields: Map<String, Value>,
}

impl Source {
    /// Tells if this declaration is about channel `channel` of `flow` (0: the sum of its channels).
    pub fn is_about(&self, flow: &str, channel: usize) -> bool {
        self.flow == flow && (self.channel == 0 || channel == 0 || self.channel == channel)
    }

    /// Gives the source as JSON (JavaScript Object Notation).
    pub fn json(&self) -> Value {
        let mut object = Map::new();
        object.insert("flow".into(), json!(self.flow));
        if self.channel > 0 {
            object.insert("channel".into(), json!(self.channel));
        }
        object.extend(self.fields.clone());
        Value::Object(object)
    }
}

/// Everything that is declared now. `session` has the room and the operator, in the same form as the fields of a source.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Declarations {
    pub session: Map<String, Value>,
    pub sources: Vec<Source>,
}

/// The declarations. Why an `Arc` in the lock: a reader takes a copy of the pointer and lets the lock go at once.
fn table() -> &'static Mutex<Arc<Declarations>> {
    static TABLE: OnceLock<Mutex<Arc<Declarations>>> = OnceLock::new();
    TABLE.get_or_init(Default::default)
}

/// Gives what is declared now.
pub(super) fn now() -> Arc<Declarations> {
    lock(table()).clone()
}

/// Gives the time now as text, in UTC (Coordinated Universal Time), to the second.
fn time_text() -> String {
    let samples = wall();
    let seconds = samples / super::RATE_SAMPLES % 86_400;
    format!("{}T{:02}:{:02}:{:02}Z", date_of(samples, 0), seconds / 3600, seconds / 60 % 60, seconds % 60)
}

/// Gives a declared value with where it comes from.
fn declared(value: Value, source: &str, at: &str) -> Value {
    json!({"value": value, "source": source, "declared_at": at})
}

/// Reads a text: not empty, one line, not too long.
fn text(value: &Value, what: &str) -> Result<String, String> {
    let read = value.as_str().map(str::trim).filter(|read| !read.is_empty()).ok_or(format!("{what} is a text (null takes it back)"))?;
    if read.chars().count() > MOST_CHARACTERS || read.chars().any(char::is_control) {
        return Err(format!("{what} is one line of at most {MOST_CHARACTERS} characters"));
    }
    Ok(read.to_string())
}

/// Refuses a key of `object` that is not one of `keys`. Why: a wrong key must not look like a declaration.
fn only_keys(object: &Map<String, Value>, keys: &[&str], what: &str) -> Result<(), String> {
    object.keys().find(|key| !keys.contains(&key.as_str())).map_or(Ok(()), |key| Err(format!("{key}: {what} has {}", keys.join(", "))))
}

/// Reads the name of a person: `{name, agreed: true}`.
fn person(value: &Value, what: &str) -> Result<Value, String> {
    let object = value.as_object().ok_or(format!("{what} is {{name, agreed}}"))?;
    only_keys(object, &["name", "agreed"], what)?;
    if object.get("agreed") != Some(&json!(true)) {
        return Err(format!("{what}: a name goes into the files only with \"agreed\": true, when the person agreed to it"));
    }
    text(object.get("name").unwrap_or(&Value::Null), &format!("{what} name")).map(Value::String)
}

/// Reads a microphone: the maker and the model, and the pattern and the serial number when they are known.
fn microphone(value: &Value) -> Result<Value, String> {
    let object = value.as_object().ok_or("microphone is {maker, model, pattern?, serial_number?}")?;
    only_keys(object, &["maker", "model", "pattern", "serial_number"], "a microphone")?;
    let mut read = Map::new();
    for key in ["maker", "model"] {
        read.insert(key.into(), text(object.get(key).unwrap_or(&Value::Null), key)?.into());
    }
    for key in ["pattern", "serial_number"] {
        if let Some(value) = object.get(key) {
            read.insert(key.into(), text(value, key)?.into());
        }
    }
    Ok(Value::Object(read))
}

/// Reads the value of the declaration `key`.
fn value_of(key: &str, value: &Value) -> Result<Value, String> {
    match key {
        "room" => text(value, key).map(Value::String),
        "operator" | "performer" => person(value, key),
        "microphone" => microphone(value),
        _ => value.as_f64().filter(|gain| PREAMPLIFIER_RANGE.contains(gain)).map(|gain| json!(gain)).ok_or(format!("{key} is {} … {}", PREAMPLIFIER_RANGE.start(), PREAMPLIFIER_RANGE.end())),
    }
}

/// Puts the declaration `key` of `changes` in `fields`, or takes it out (`null`). Nothing when it is not given.
fn change(fields: &mut Map<String, Value>, changes: &Map<String, Value>, key: &str, origin: &str, at: &str) -> Result<(), String> {
    let Some(value) = changes.get(key) else { return Ok(()) };
    let read = if value.is_null() { None } else { Some(value_of(key, value)?) };
    let standing = fields.get(key);
    let by_operator = standing.is_some_and(|standing| !standing["source"].as_str().unwrap_or_default().starts_with(PICKED));
    if origin.starts_with(PICKED) && by_operator {
        return Ok(());
    }
    match read {
        // The same again keeps its time: the page sends its picks at each start of a capture.
        Some(read) if standing.is_some_and(|standing| standing["value"] == read && standing["source"] == json!(origin)) => {}
        Some(read) => { fields.insert(key.into(), declared(read, origin, at)); }
        None => { fields.shift_remove(key); }
    }
    Ok(())
}

impl Declarations {
    /// Applies the POST `changes` at the time `at`. An error leaves this half changed: the caller works on a copy.
    fn apply(&mut self, changes: &Map<String, Value>, at: &str) -> Result<(), String> {
        only_keys(changes, &["room", "operator", "sources"], "a declaration")?;
        for key in ["room", "operator"] {
            change(&mut self.session, changes, key, OPERATOR, at)?;
        }
        let Some(sources) = changes.get("sources") else { return Ok(()) };
        for source in sources.as_array().ok_or("sources is a list")? {
            self.apply_source(source.as_object().ok_or("a source is {flow, …}")?, at)?;
        }
        self.sources.retain(|source| !source.fields.is_empty());
        if self.sources.len() > MOST_SOURCES {
            return Err(format!("at most {MOST_SOURCES} sources"));
        }
        Ok(())
    }

    fn apply_source(&mut self, changes: &Map<String, Value>, at: &str) -> Result<(), String> {
        only_keys(changes, &["flow", "channel", "microphone", "preamplifier_gain_db", "performer", "picked_on"], "a source")?;
        let flow = text(changes.get("flow").unwrap_or(&Value::Null), "flow")?;
        let channel = changes.get("channel").map_or(Some(0), Value::as_u64).filter(|channel| *channel <= wbs_rackio::MAXIMUM_CHANNELS as u64).ok_or("channel is 0 (the whole flow) or its number")? as usize;
        let origin = match changes.get("picked_on") {
            None => OPERATOR.to_string(),
            Some(_) if changes.contains_key("performer") || changes.contains_key("preamplifier_gain_db") => return Err("picked_on is for a microphone only".into()),
            Some(place) => format!("{PICKED}{}", text(place, "picked_on")?),
        };
        let position = self.sources.iter().position(|source| source.flow == flow && source.channel == channel).unwrap_or_else(|| {
            self.sources.push(Source { flow, channel, fields: Map::new() });
            self.sources.len() - 1
        });
        for key in SOURCE_FIELDS {
            change(&mut self.sources[position].fields, changes, key, &origin, at)?;
        }
        Ok(())
    }

    /// Gives the declarations as JSON.
    fn json(&self) -> Value {
        let mut object = self.session.clone();
        object.insert("sources".into(), self.sources.iter().map(Source::json).collect());
        Value::Object(object)
    }

    /// Gives a copy without the names of people. Why: sprockets.json keeps only this.
    fn without_names(&self) -> Declarations {
        let mut copy = self.clone();
        copy.session.shift_remove("operator");
        copy.sources.iter_mut().for_each(|source| { source.fields.shift_remove("performer"); });
        copy.sources.retain(|source| !source.fields.is_empty());
        copy
    }

    /// Reads what `without_names` gave as JSON. What is not in its form is left out.
    fn from_saved(saved: &Value) -> Declarations {
        let kept = |object: &Value, key: &str| object.get(key).filter(|field| field["source"].is_string() && field["declared_at"].is_string() && !field["value"].is_null()).map(|field| (key.to_string(), field.clone()));
        let sources = saved["sources"].as_array().into_iter().flatten().filter_map(|source| {
            let fields: Map<String, Value> = ["microphone", "preamplifier_gain_db"].iter().filter_map(|key| kept(source, key)).collect();
            (!fields.is_empty()).then_some(Source { flow: source["flow"].as_str()?.to_string(), channel: source["channel"].as_u64().unwrap_or(0) as usize, fields })
        });
        Declarations { session: kept(saved, "room").into_iter().collect(), sources: sources.take(MOST_SOURCES).collect() }
    }
}

/// Gives the declarations (GET /api/sprockets/declaration). It has the names.
pub(super) fn status() -> Value {
    now().json()
}

/// Applies one POST /api/sprockets/declaration and gives all declarations.
pub(super) fn post(changes: &Map<String, Value>) -> Result<Value, String> {
    let mut declarations = lock(table());
    let mut changed = (**declarations).clone();
    changed.apply(changes, &time_text())?;
    *declarations = Arc::new(changed);
    Ok(declarations.json())
}

/// Gives what sprockets.json keeps: everything but the names of people.
pub(super) fn saved() -> Value {
    now().without_names().json()
}

/// Takes the declarations back from sprockets.json, at the start.
pub(super) fn restore(saved: &Value) {
    *lock(table()) = Arc::new(Declarations::from_saved(saved));
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: &str = "2026-12-30T12:00:00Z";

    fn apply(declarations: &mut Declarations, changes: Value) -> Result<(), String> {
        declarations.apply(changes.as_object().unwrap(), AT)
    }

    #[test]
    fn a_name_needs_the_agreement_and_is_not_saved() {
        let mut declarations = Declarations::default();
        for refused in [json!({"name": "Test Person"}), json!({"name": "Test Person", "agreed": false}), json!("Test Person")] {
            assert!(apply(&mut declarations, json!({"sources": [{"flow": "microphone-1", "performer": refused}]})).is_err());
        }
        let mut declarations = Declarations::default();
        apply(&mut declarations, json!({"room": "Studio A", "operator": {"name": "Test Operator", "agreed": true}, "sources": [
            {"flow": "microphone-1", "preamplifier_gain_db": 42, "performer": {"name": "Test Person", "agreed": true}},
            {"flow": "microphone-2", "performer": {"name": "Second Person", "agreed": true}}]})).unwrap();
        assert_eq!(declarations.json()["sources"][0]["performer"], json!({"value": "Test Person", "source": "declared by the operator", "declared_at": AT}));
        let saved = declarations.without_names().json();
        let text = saved.to_string();
        assert!(!text.contains("Person") && !text.contains("Test Operator"), "{text}");
        let restored = Declarations::from_saved(&saved);
        assert_eq!(restored, declarations.without_names());
        assert_eq!((restored.sources.len(), &restored.session["room"]["value"]), (1, &json!("Studio A")));
        // A sprockets.json from before this has none.
        assert_eq!(Declarations::from_saved(&Value::Null), Declarations::default());
    }

    #[test]
    fn a_pick_on_a_module_gives_way_to_the_operator() {
        let mut declarations = Declarations::default();
        let pick = |model: Value| json!({"sources": [{"flow": "microphone-1", "microphone": model, "picked_on": "FADERS channel 3"}]});
        apply(&mut declarations, pick(json!({"maker": "Test Maker", "model": "ONE"}))).unwrap();
        assert_eq!(declarations.sources[0].fields["microphone"]["source"], json!("picked on FADERS channel 3"));
        apply(&mut declarations, json!({"sources": [{"flow": "microphone-1", "microphone": {"maker": "Test Maker", "model": "TWO"}}]})).unwrap();
        apply(&mut declarations, pick(json!({"maker": "Test Maker", "model": "ONE"}))).unwrap();
        apply(&mut declarations, pick(Value::Null)).unwrap();
        assert_eq!(declarations.sources[0].fields["microphone"]["value"]["model"], json!("TWO"));
        apply(&mut declarations, json!({"sources": [{"flow": "microphone-1", "microphone": null}]})).unwrap();
        assert!(declarations.sources.is_empty(), "taken back");
    }

    #[test]
    fn a_wrong_declaration_is_refused() {
        for wrong in [json!({"studio": "A"}), json!({"room": ""}), json!({"room": "A\nB"}), json!({"sources": [{"microphone": {"maker": "M", "model": "N"}}]}),
            json!({"sources": [{"flow": "f", "microphone": {"maker": "M"}}]}), json!({"sources": [{"flow": "f", "preamplifier_gain_db": 400}]}),
            json!({"sources": [{"flow": "f", "gain": 4}]}), json!({"sources": [{"flow": "f", "performer": null, "picked_on": "FADERS channel 1"}]})] {
            assert!(apply(&mut Declarations::default(), wrong.clone()).is_err(), "{wrong}");
        }
    }
}

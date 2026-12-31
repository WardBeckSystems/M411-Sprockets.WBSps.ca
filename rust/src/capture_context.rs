// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The capture context of a recording: the clock, the room, the operator, and for each track its source, its gain, the
//! modules before it, and the microphone, preamplifier gain and performer that an operator declared
//! (WardBeckSystems/WBSps.ca-Site-building-tools#142).
//!
//! Rule: declared, never guessed. Each value stands with its `source`. What is not known is left out: no empty field, no
//! "unknown".
//!
//! | Value | Known from |
//! |---|---|
//! | The clock of the timecode and its synchronization | the NTP (Network Time Protocol) client of the Tap |
//! | The input, GAIN, equaliser trims and SCRATCH of a track | the settings of SPROCKETS |
//! | The modules before the input, with their settings | the signal path of the Tap (`wbs_plugin::path`) |
//! | Room, operator, microphone, preamplifier gain, performer | declaration.rs |
//!
//! - The threads: `gatherer` asks the NTP client and walks the signal paths, on its own thread, and keeps the answers.
//!   The audio thread only puts what is kept in the header of a new file (`Facts`, `context`).
//! - The file has the values at its start, in the iXML chunk (`WARD_BECK` / `CAPTURE_CONTEXT`). A take runs for minutes and
//!   values change, so the changes go in `CAPTURE_CHANGES`, each with the sample where it was noticed (at most about a
//!   second late). The writer thread writes them while the take runs, so a take that is cut short has them too.
//! - The words of a signal path are not taken: they can have a name in them (a caller, a label) that nobody declared for
//!   this. A module is named by its model, and its settings are those of its control address.

use super::declaration::{self, Declarations, Source};
use super::{lock, state, Sprockets, Track};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use wbs_plugin::path::{control_of, Hop, Input};

/// The iXML elements of the context at the start and of the changes, inside the vendor object `WARD_BECK`.
pub(super) const CONTEXT_ELEMENT: &str = "CAPTURE_CONTEXT";
pub(super) const CHANGES_ELEMENT: &str = "CAPTURE_CHANGES";
/// The room in the header for the changes, in bytes. Why a fixed one: the audio starts after it. It holds about a
/// hundred changes; the sidecar has them, up to MOST_CHANGES.
pub(super) const CHANGES_ROOM: usize = 16_384;
/// The most changes that are kept for one file. Why: the sidecar is written again with each new one, so in a long take with
/// a knob that always turns the writer thread would have less and less time for the audio.
const MOST_CHANGES: usize = 10_000;
/// The time between two looks at the paths and between two looks at the values of a take.
pub(super) const LOOK_PERIOD: Duration = Duration::from_secs(1);
/// The time between two questions to the NTP client. Why: each one starts programs.
const CLOCK_PERIOD: Duration = Duration::from_secs(10);
/// The most modules before an input that a file names, and the most flows that are walked to find them.
const MOST_MODULES: usize = 12;
const MOST_FLOWS: usize = 256;
/// The most declared sources that one track names.
const MOST_DECLARED: usize = 16;

/// The flows before an input, the nearest first, and the modules that make them.
#[derive(Clone, Debug, Default, PartialEq)]
struct SignalPath {
    flows: Vec<String>,
    modules: Vec<Value>,
}

/// How long an answer is taken as what is so now. Why: when a module or the NTP client hangs, an old answer must not go in
/// a file as the state of its start.
const MOST_AGE: Duration = Duration::from_secs(30);

/// What the gatherer keeps. Nothing in it: not asked yet, or nobody knows.
#[derive(Default)]
struct Gathered {
    /// When it was gathered. None: never.
    at: Option<Instant>,
    clock: Map<String, Value>,
    paths: HashMap<String, SignalPath>,
}

fn gathered() -> &'static Mutex<Arc<Gathered>> {
    static GATHERED: OnceLock<Mutex<Arc<Gathered>>> = OnceLock::new();
    GATHERED.get_or_init(Default::default)
}

/// Walks from `flow` back to its sources, the nearest first. `lookup` gives the hop of a flow. A loop is walked once.
fn signal_path(flow: &str, lookup: &dyn Fn(&str) -> Option<Hop>) -> SignalPath {
    let (mut path, mut seen, mut to_visit) = (SignalPath::default(), HashSet::from([flow.to_string()]), VecDeque::from([flow.to_string()]));
    while let Some(visiting) = to_visit.pop_front() {
        let Some(hop) = lookup(&visiting) else { continue };
        path.modules.extend(module_of(&visiting, &hop));
        for input in hop.inputs {
            if let Input::Flow(before) = input {
                if seen.len() < MOST_FLOWS && seen.insert(before.clone()) {
                    path.flows.push(before.clone());
                    to_visit.push_back(before);
                }
            }
        }
    }
    path.modules.truncate(MOST_MODULES);
    path
}

/// Gives the module that makes `flow`: its model and the control addresses that set it as it is. None: not declared.
fn module_of(flow: &str, hop: &Hop) -> Option<Value> {
    let settings: Vec<&str> = hop.steps.iter().filter_map(|step| control_of(step)).collect();
    let mut module = Map::new();
    if let Some(app) = &hop.app {
        module.insert("module".into(), json!(format!("{} {}", app.model, app.name).trim()));
    }
    if !settings.is_empty() {
        module.insert("settings".into(), json!(settings));
    }
    if module.is_empty() {
        return None;
    }
    module.insert("makes".into(), json!(flow));
    Some(Value::Object(module))
}

/// Gives what the NTP client says of the clock. What it does not say is left out.
fn clock_of(status: &Value) -> Map<String, Value> {
    let mut clock = Map::new();
    if let Some(synchronized) = status["synchronized"].as_bool() {
        clock.insert("synchronized".into(), json!(synchronized));
    }
    for (key, pointer) in [("daemon", "/daemon"), ("server", "/status/server"), ("stratum", "/status/stratum"), ("offset", "/status/offset")] {
        if let Some(text) = status.pointer(pointer).and_then(Value::as_str).filter(|text| !text.is_empty()) {
            clock.insert(key.into(), json!(text));
        }
    }
    if !clock.is_empty() {
        clock.insert("source".into(), json!("the NTP (Network Time Protocol) client of the Tap"));
    }
    clock
}

/// Asks the NTP client. Its answer also lights LOCK. Why here: it starts programs, and the audio thread must not wait for them.
fn ask_clock() -> Map<String, Value> {
    let status = wbs_plugin::services::ntp().status();
    let offset = status.pointer("/status/offset").or_else(|| status.get("offset")).and_then(Value::as_str).unwrap_or_default().to_string();
    let mut sprockets = lock(state());
    sprockets.synced = status["synchronized"].as_bool().unwrap_or(false);
    sprockets.time_protocol_offset = offset;
    drop(sprockets);
    clock_of(&status)
}

/// Walks the path of the input of each armed track. The state is let go first: a lookup takes the lock of its module.
fn walk_paths() -> HashMap<String, SignalPath> {
    let flows: HashSet<String> = lock(state()).tracks.iter().filter(|track| track.arm && !track.flow.is_empty()).map(|track| track.flow.clone()).collect();
    flows.into_iter().map(|flow| (flow.clone(), signal_path(&flow, &wbs_plugin::path::hop))).collect()
}

/// The thread that gathers what the modules and the NTP client know, each second.
pub(super) fn gatherer() {
    let (mut clock, mut asked) = (Map::new(), None::<Instant>);
    loop {
        if asked.is_none_or(|asked| asked.elapsed() >= CLOCK_PERIOD) {
            asked = Some(Instant::now());
            clock = ask_clock();
        }
        let next = Arc::new(Gathered { at: Some(Instant::now()), clock: clock.clone(), paths: walk_paths() });
        *lock(gathered()) = next;
        std::thread::sleep(LOOK_PERIOD);
    }
}

/// The settings of the tracks of a file, taken under the lock of the state. Why apart from `context`: the audio thread
/// needs that lock, and the text can be made after it is let go.
pub(super) struct Facts(Vec<(usize, Option<Track>)>);

impl Facts {
    /// Takes the settings of `tracks` (indexes). A track that is gone has none.
    pub fn of(sprockets: &Sprockets, tracks: &[usize]) -> Facts {
        Facts(tracks.iter().map(|&track_index| (track_index, sprockets.tracks.get(track_index).cloned())).collect())
    }
}

/// Gives the context now of the tracks `tracks`. Why: the writer thread looks for changes with it.
pub(super) fn context_now(tracks: &[usize]) -> Option<Value> {
    let facts = Facts::of(&lock(state()), tracks);
    Some(context(&facts))
}

/// Gives the context of a file with the tracks `facts`, from what is kept now. It asks nobody and does not wait.
pub(super) fn context(facts: &Facts) -> Value {
    let kept = lock(gathered()).clone();
    let kept = if is_fresh(&kept) { kept } else { Arc::default() };
    context_from(facts, &kept, &declaration::now())
}

/// Tells if `kept` is young enough to be written as what is so now.
fn is_fresh(kept: &Gathered) -> bool {
    kept.at.is_some_and(|at| at.elapsed() < MOST_AGE)
}

fn context_from(facts: &Facts, kept: &Gathered, declarations: &Declarations) -> Value {
    let mut clock = Map::from_iter([("timecode_from".to_string(), json!("the time of day of this computer"))]);
    clock.extend(kept.clock.clone());
    let mut context = Map::from_iter([("schema".to_string(), json!("wbs-capture-context/1")), ("clock".to_string(), Value::Object(clock))]);
    context.extend(declarations.session.clone());
    let tracks = facts.0.iter().filter_map(|(track_index, track)| Some(track_context(track_index + 1, track.as_ref()?, kept, declarations)));
    context.insert("tracks".into(), tracks.collect());
    Value::Object(context)
}

/// Gives the context of one track.
fn track_context(number: usize, track: &Track, kept: &Gathered, declarations: &Declarations) -> Value {
    let mut context = Map::from_iter([("track".to_string(), json!(number))]);
    let recorder = json!({
        "gain_db": track.gain_decibels, "low_trim_db": track.low_decibels, "high_trim_db": track.high_decibels, "gap_trim_db": track.gap_decibels,
        "scratch_filter": track.scratch, "source": "the settings of SPROCKETS",
    });
    context.insert("recorder".into(), recorder);
    if track.flow.is_empty() {
        return Value::Object(context);
    }
    context.insert("input".into(), json!({"flow": track.flow, "channel": if track.channel == 0 { json!("the sum of all") } else { json!(track.channel) }, "source": "the settings of SPROCKETS"}));
    let path = kept.paths.get(&track.flow);
    if let Some(path) = path.filter(|path| !path.modules.is_empty()) {
        context.insert("path".into(), json!({"modules": path.modules, "source": "the signal path of the Tap"}));
    }
    // What is declared for the input itself; then for the flows before it, which can be many in a mix.
    let at_input = declarations.sources.iter().filter(|source| source.is_about(&track.flow, track.channel)).map(|source| source_at(source, "this input"));
    let before = path.into_iter().flat_map(|path| &path.flows).filter(|flow| **flow != track.flow).flat_map(|flow| declarations.sources.iter().filter(move |source| source.flow == *flow)).map(|source| source_at(source, "routed into this input"));
    let declared: Vec<Value> = at_input.chain(before).take(MOST_DECLARED).collect();
    if !declared.is_empty() {
        context.insert("declared".into(), json!(declared));
    }
    Value::Object(context)
}

/// Gives a declared source with where it stands before the track.
fn source_at(source: &Source, place: &str) -> Value {
    let mut object = source.json();
    object["place"] = json!(place);
    object
}

/// Gives the values of `context` that a change is looked for in, each by its path. The offset and the stratum of the clock
/// are left out: they move all the time.
fn values(context: &Value) -> BTreeMap<String, Value> {
    let mut values = BTreeMap::new();
    let mut add = |name: String, value: &Value| { values.insert(name, value.clone()); };
    for (key, value) in context.as_object().into_iter().flatten() {
        match key.as_str() {
            "schema" | "tracks" => {}
            "clock" => ["synchronized", "daemon", "server"].iter().filter_map(|part| Some((part, value.get(part)?))).for_each(|(part, value)| add(format!("clock/{part}"), value)),
            _ => add(key.clone(), value),
        }
    }
    for track in context["tracks"].as_array().into_iter().flatten() {
        let number = &track["track"];
        for (key, value) in track.as_object().into_iter().flatten() {
            match (key.as_str(), value) {
                ("track", _) => {}
                ("recorder", Value::Object(settings)) => settings.iter().for_each(|(setting, value)| add(format!("track {number}/recorder/{setting}"), value)),
                // Each module by the flow that it makes: one turned knob must not tell the whole path again.
                ("path", path) => path["modules"].as_array().into_iter().flatten().for_each(|module| add(format!("track {number}/path/{}", module["makes"].as_str().unwrap_or_default()), module)),
                _ => add(format!("track {number}/{key}"), value),
            }
        }
    }
    values
}

/// The context of a file while it is written: the values that were seen last, and each change.
pub(super) struct Followed {
    tracks: Vec<usize>,
    seen: BTreeMap<String, Value>,
    pub changes: Vec<Value>,
    looked: Instant,
}

impl Followed {
    /// Starts from the context `start` that the header has. None: the header has no context.
    pub fn new(start: &Value) -> Option<Followed> {
        let tracks = start["tracks"].as_array()?.iter().filter_map(|track| Some(track["track"].as_u64()? as usize - 1)).collect();
        Some(Followed { tracks, seen: values(start), changes: Vec::new(), looked: Instant::now() })
    }

    /// Tells if it is time to look again.
    pub fn is_due(&self) -> bool {
        self.looked.elapsed() >= LOOK_PERIOD
    }

    /// Looks for changes with `look`, `sample` samples from the start of the file. Gives true when there are new ones.
    pub fn look(&mut self, sample: u64, look: &dyn Fn(&[usize]) -> Option<Value>) -> bool {
        self.looked = Instant::now();
        if self.changes.len() > MOST_CHANGES {
            return false;
        }
        let Some(context) = look(&self.tracks) else { return false };
        let (now, before) = (values(&context), self.changes.len());
        let gone = self.seen.keys().filter(|name| !now.contains_key(*name)).map(|name| json!({"sample": sample, "what": name, "now": null}));
        let new = now.iter().filter(|(name, value)| self.seen.get(*name) != Some(value)).map(|(name, value)| json!({"sample": sample, "what": name, "now": value}));
        self.changes.extend(gone.chain(new));
        self.seen = now;
        if self.changes.len() > MOST_CHANGES {
            self.changes.truncate(MOST_CHANGES);
            self.changes.push(json!({"sample": sample, "what": "the changes from here on are not kept", "now": null}));
        }
        self.changes.len() > before
    }

    /// Gives the changes as the text for the header: the first ones that fit in CHANGES_ROOM, then how many are left out.
    pub fn text(&self) -> String {
        let mut kept = self.changes.len();
        loop {
            let mut changes = self.changes[..kept].to_vec();
            if kept < self.changes.len() {
                changes.push(json!({"left_out": self.changes.len() - kept, "all_are_in": "the sidecar beside the file"}));
            }
            let text = super::broadcast_wave::escape_xml(&Value::Array(changes).to_string());
            if text.len() <= CHANGES_ROOM {
                return text;
            }
            // Fewer by the part that is too much, and at least one.
            kept = (kept * CHANGES_ROOM / text.len()).min(kept - 1);
        }
    }
}

/// Gives a line of the bext coding history for each track: its gain, and the microphone and the preamplifier gain that are
/// declared for its input. Why: many programs show the bext chunk and not a vendor object. Names of people are not in it.
pub(super) fn coding_history(context: &Value, rate: u32) -> String {
    context["tracks"].as_array().into_iter().flatten().map(|track| {
        let mut words = vec![format!("TRK{} recorder gain {:+.1} dB", track["track"], track["recorder"]["gain_db"].as_f64().unwrap_or(0.0))];
        for declared in track["declared"].as_array().into_iter().flatten().filter(|declared| declared["place"] == json!("this input")) {
            let part = |pointer: &str| declared.pointer(pointer).and_then(Value::as_str);
            let microphone: Vec<&str> = ["maker", "model", "pattern"].iter().filter_map(|key| part(&format!("/microphone/value/{key}"))).collect();
            if !microphone.is_empty() {
                words.push(format!("microphone {}", microphone.join(" ")));
            }
            if let Some(gain) = declared["preamplifier_gain_db"]["value"].as_f64() {
                words.push(format!("preamplifier gain {gain:+.1} dB"));
            }
        }
        // The coding history is ASCII (American Standard Code for Information Interchange), and a comma ends a field in it.
        let text: String = words.join("; ").chars().map(|letter| if letter == ',' { ' ' } else if letter.is_ascii() { letter } else { '?' }).collect();
        format!("A=PCM,F={rate},W=24,M=mono,T={text}\r\n")
    }).collect()
}

#[cfg(test)]
#[path = "capture_context_tests.rs"]
mod tests;

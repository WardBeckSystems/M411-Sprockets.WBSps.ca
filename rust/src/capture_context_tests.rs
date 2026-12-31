// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The tests of capture_context.rs. The names, makers and rooms are invented.

use super::super::broadcast_wave::{escape_xml, header_of, writer_with, Command, Told};
use super::super::identity::{self, read_capture_context, tests::Folder};
use super::super::{derive, engine};
use super::*;
use std::path::{Path, PathBuf};

/// Gives a machine with one armed track that takes channel 2 of `microphone-1`, at +6 decibels.
fn machine() -> Sprockets {
    let mut sprockets = Sprockets::fresh();
    let track = &mut sprockets.tracks[0];
    (track.flow, track.channel, track.gain_decibels, track.arm) = ("microphone-1".into(), 2, 6.0, true);
    sprockets
}

fn declared(value: Value) -> Value {
    json!({"value": value, "source": "declared by the operator", "declared_at": "2026-12-30T12:00:00Z"})
}

fn declarations() -> Declarations {
    let source = |flow: &str, channel: usize, fields: Value| Source { flow: flow.into(), channel, fields: fields.as_object().unwrap().clone() };
    Declarations {
        session: json!({"room": declared(json!("Studio <A> & B"))}).as_object().unwrap().clone(),
        sources: vec![
            source("microphone-1", 2, json!({"microphone": declared(json!({"maker": "Test Maker", "model": "ONE, large", "pattern": "cardioid"})), "preamplifier_gain_db": declared(json!(42.0)), "performer": declared(json!("Test Person"))})),
            source("microphone-1", 3, json!({"performer": declared(json!("Person On Another Channel"))})),
            source("stage-box", 0, json!({"performer": declared(json!("Person Before"))})),
        ],
    }
}

/// Gives the context at the start of a file of `sprockets`.
fn start(sprockets: &Sprockets, kept: &Gathered, declarations: &Declarations) -> Value {
    context_from(&Facts::of(sprockets, &[0]), kept, declarations)
}

/// Sends a take of one track with the context `start` through the real writer thread: each part is one block of audio.
/// `finish` false: the Tap dies before the close, after a look that was due (so the audio waits for a look period).
fn write_take(folder: &Path, start: &Value, parts: usize, finish: bool, look: &super::super::broadcast_wave::Look) -> PathBuf {
    let (path, identifier) = (folder.join("take.wav"), identity::new_identifier(0));
    let header = header_of(&["TRK1".into()], 0, "2026-12-30", "00:00:00.00", "100", &identifier, Told::Captured(start, "2026-12-30T20:15:00-05:00"));
    let sidecar = json!({"asset": {"uuid": identifier.to_string()}, "tracks": [{"n": 1}], "capture_context": start, "capture_context_changes": []});
    let (commands, received) = std::sync::mpsc::channel();
    commands.send(Command::Open { id: 1, identifier, path: path.clone(), header, sidecar }).unwrap();
    let sender = std::thread::spawn(move || {
        if !finish {
            std::thread::sleep(LOOK_PERIOD + Duration::from_millis(100));
        }
        for _ in 0..parts {
            commands.send(Command::Data { id: 1, bytes: vec![1; 3 * 480] }).unwrap();
        }
        if finish {
            commands.send(Command::Close { id: 1 }).unwrap();
        }
    });
    writer_with(received, look);
    sender.join().unwrap();
    path
}

fn sidecar_of(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(format!("{}.json", path.display())).unwrap()).unwrap()
}

/// The issue's "Done when": the file alone says who, on what microphone, when and at what gain.
#[test]
fn a_file_alone_says_who_on_what_microphone_when_and_at_what_gain() {
    let folder = Folder::new("context");
    let kept = Gathered { clock: clock_of(&json!({"synchronized": true, "daemon": "chrony", "status": {"server": "192.0.2.1", "stratum": "3", "offset": "+259us"}})), ..Gathered::default() };
    let start = start(&machine(), &kept, &declarations());
    let written = write_take(&folder.0, &start, 2, true, &|_: &[usize]| None);
    // Alone: under another name and with no sidecar.
    let path = folder.0.join("alone.wav");
    std::fs::rename(&written, &path).unwrap();
    std::fs::remove_file(folder.0.join("take.wav.json")).unwrap();
    let context = read_capture_context(&path).unwrap();
    assert_eq!(context, json!({"start": start, "changes": []}));
    let track = &context["start"]["tracks"][0];
    assert_eq!(track["declared"][0]["performer"]["value"], json!("Test Person"));
    assert_eq!(track["declared"][0]["microphone"]["value"], json!({"maker": "Test Maker", "model": "ONE, large", "pattern": "cardioid"}));
    assert_eq!(track["declared"][0]["preamplifier_gain_db"], declared(json!(42.0)));
    assert_eq!((track["declared"].as_array().unwrap().len(), &track["recorder"]["gain_db"]), (1, &json!(6.0)), "the person on channel 3 is not on this track");
    assert_eq!(context["start"]["clock"]["server"], json!("192.0.2.1"));
    let details = identity::read_details(&path).unwrap();
    assert_eq!((details.date.as_str(), details.samples_of_day), ("2026-12-30", 0));
    let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
    assert!(text.contains("<LOCATION_NAME>Studio &lt;A&gt; &amp; B</LOCATION_NAME>"));
    assert!(text.contains("A=PCM,F=48000,W=24,M=mono,T=TRK1 recorder gain +6.0 dB; microphone Test Maker ONE  large cardioid; preamplifier gain +42.0 dB\r\n"));
    let identity = details.identity;
    assert_eq!(identity.stored_checksum, Some(identity::audio_checksum(&path, &identity).unwrap()), "the checksum is of the audio only");
    assert_eq!(super::super::protection::is_read_only(&path), Some(true));
}

#[test]
fn what_is_not_known_is_left_out() {
    let mut sprockets = machine();
    let known = start(&sprockets, &Gathered::default(), &Declarations::default());
    let keys = |object: &Value| object.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(keys(&known), ["schema", "clock", "tracks"]);
    assert_eq!(keys(&known["clock"]), ["timecode_from"], "the NTP client did not answer");
    assert_eq!(keys(&known["tracks"][0]), ["track", "recorder", "input"]);
    assert!(!known.to_string().contains("null"));
    sprockets.tracks[0].flow.clear();
    assert_eq!(keys(&start(&sprockets, &Gathered::default(), &declarations())["tracks"][0]), ["track", "recorder"]);
    assert_eq!(clock_of(&json!({"synchronized": null, "daemon": "", "status": {"server": null}})), Map::new());
    assert!(!is_fresh(&Gathered::default()) && is_fresh(&Gathered { at: Some(Instant::now()), ..Gathered::default() }));
    assert!(!is_fresh(&Gathered { at: Instant::now().checked_sub(MOST_AGE), ..Gathered::default() }), "a gatherer that hangs");
    let header = header_of(&["TRK1".into()], 0, "2026-12-30", "00:00:00.00", "100", &uuid::Uuid::nil(), Told::Captured(&known, ""));
    assert!(!String::from_utf8_lossy(&header.bytes).contains("LOCATION") && !String::from_utf8_lossy(&header.bytes).contains("CAPTURE_START"));
}

#[test]
fn a_value_that_changes_during_the_take_stands_with_its_sample() {
    let folder = Folder::new("changes");
    let (mut sprockets, mut declarations) = (machine(), declarations());
    let first = start(&sprockets, &Gathered::default(), &declarations);
    sprockets.tracks[0].gain_decibels = -3.0;
    declarations.session.clear();
    let second = start(&sprockets, &Gathered::default(), &declarations);
    let path = write_take(&folder.0, &first, 3, true, &|tracks: &[usize]| { assert_eq!(tracks, [0]); Some(second.clone()) });
    let context = read_capture_context(&path).unwrap();
    let expected = json!([{"sample": 1440, "what": "room", "now": null}, {"sample": 1440, "what": "track 1/recorder/gain_db", "now": -3.0}]);
    assert_eq!(context, json!({"start": first, "changes": expected}));
    assert_eq!(sidecar_of(&path)["capture_context_changes"], expected);
    // The creation date of the take, with its zone, for the asset catalogue (WardBeckSystems/WBSps.ca-Site-building-tools#176).
    assert!(String::from_utf8_lossy(&std::fs::read(&path).unwrap()).contains("<WARD_BECK><CAPTURE_START>2026-12-30T20:15:00-05:00</CAPTURE_START><CAPTURE_CONTEXT>"));
    let identity = identity::read_identity(&path).unwrap();
    assert_eq!(identity.stored_checksum, Some(identity::audio_checksum(&path, &identity).unwrap()));
}

#[test]
fn the_clock_offset_is_not_a_change_and_the_same_values_are_not_told_again() {
    let clock = |synchronized: bool, offset: &str| Gathered { clock: clock_of(&json!({"synchronized": synchronized, "status": {"offset": offset}})), ..Gathered::default() };
    let sprockets = machine();
    let context = |kept: &Gathered| start(&sprockets, kept, &Declarations::default());
    let mut followed = Followed::new(&context(&clock(true, "+1us"))).unwrap();
    assert!(!followed.look(1, &|_: &[usize]| Some(context(&clock(true, "+2us")))));
    assert!(followed.look(2, &|_: &[usize]| Some(context(&clock(false, "+2us")))));
    assert!(!followed.look(3, &|_: &[usize]| Some(context(&clock(false, "+3us")))));
    assert_eq!(followed.changes, [json!({"sample": 2, "what": "clock/synchronized", "now": false})]);
}

/// The Tap dies during the take: the file has its start and the changes until then, and so has its repaired copy.
#[test]
fn a_take_that_is_cut_short_keeps_its_context() {
    let folder = Folder::new("cut-short");
    let mut sprockets = machine();
    let first = start(&sprockets, &Gathered::default(), &declarations());
    sprockets.tracks[0].scratch = true;
    let second = start(&sprockets, &Gathered::default(), &declarations());
    let path = write_take(&folder.0, &first, 1, false, &|_: &[usize]| Some(second.clone()));
    let expected = json!({"start": first, "changes": [{"sample": 480, "what": "track 1/recorder/scratch_filter", "now": true}]});
    assert_eq!(read_capture_context(&path).unwrap(), expected);
    let identity = identity::read_identity(&path).unwrap();
    assert_eq!(identity.stored_checksum, None);
    let old = std::time::SystemTime::now() - Duration::from_secs(60);
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(old).unwrap();
    let before = std::fs::read(&path).unwrap();
    let make = |uuid: &Value, what: &str| derive::make(json!({"uuid": uuid, "make": what}).as_object().unwrap(), std::slice::from_ref(&folder.0)).unwrap();
    let repaired = make(&json!(identity.identifier.unwrap().to_string()), "repair");
    assert_eq!(read_capture_context(Path::new(repaired["path"].as_str().unwrap())).unwrap(), expected);
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let export = make(&repaired["uuid"], "export");
    let exported = std::fs::read(export["path"].as_str().unwrap()).unwrap();
    assert!(!String::from_utf8_lossy(&exported).contains("Test Person"), "an export has no names");
}

#[test]
fn more_changes_than_the_room_are_counted() {
    let mut sprockets = machine();
    let mut followed = Followed::new(&start(&sprockets, &Gathered::default(), &Declarations::default())).unwrap();
    for step in 0..500u64 {
        sprockets.tracks[0].gain_decibels = step as f64 / 2.0 - 100.0;
        followed.look(step, &|_: &[usize]| Some(start(&sprockets, &Gathered::default(), &Declarations::default())));
    }
    let text = followed.text();
    assert!(text.len() <= CHANGES_ROOM && text.len() > CHANGES_ROOM - 1_000, "{}", text.len());
    let changes: Vec<Value> = serde_json::from_str(&text).unwrap();
    assert_eq!(changes.last().unwrap()["left_out"], json!(followed.changes.len() - (changes.len() - 1)));
    // Text of more than one byte a letter: the room is in bytes.
    followed.changes = vec![json!({"now": "é<".repeat(3_000)}); 2];
    assert!(followed.text().len() <= CHANGES_ROOM);
}

/// A knob that turns for the whole of a long take does not make the sidecar larger without end.
#[test]
fn the_changes_of_a_long_take_have_a_limit() {
    let mut followed = Followed::new(&json!({"tracks": []})).unwrap();
    let mut told = 0;
    for step in 0..MOST_CHANGES as u64 + 50 {
        told += usize::from(followed.look(step, &|_: &[usize]| Some(json!({"tracks": [], "room": step}))));
    }
    assert_eq!((followed.changes.len(), told), (MOST_CHANGES + 1, MOST_CHANGES + 1));
    assert_eq!(followed.changes[MOST_CHANGES]["sample"], json!(MOST_CHANGES));
}

/// The modules before the input are named with their settings, never with the words of the path.
#[test]
fn a_path_names_the_modules_and_not_the_words() {
    let lookup = |flow: &str| match flow {
        "microphone-1" => Some(Hop { app: Some(wbs_plugin::shape::AppTag { name: "Equalizer".into(), model: "M462".into(), domain: String::new(), svg: String::new() }), ..Hop::new().flow("stage-box").flow("microphone-1").step("a word with Private Name").control("/api/racks/M462?on=true&gain_db=3") }),
        "stage-box" => Some(Hop::new().origin("a call from Private Name")),
        _ => None,
    };
    let path = signal_path("microphone-1", &lookup);
    assert_eq!(path.flows, ["stage-box"]);
    assert_eq!(path.modules, [json!({"module": "M462 Equalizer", "settings": ["/api/racks/M462?on=true&gain_db=3"], "makes": "microphone-1"})]);
    let kept = Gathered { paths: HashMap::from([("microphone-1".to_string(), path)]), ..Gathered::default() };
    let context = start(&machine(), &kept, &declarations());
    assert!(!context.to_string().contains("Private Name"));
    let declared = context["tracks"][0]["declared"].as_array().unwrap();
    let places: Vec<_> = declared.iter().map(|source| (source["performer"]["value"].as_str().unwrap(), source["place"].as_str().unwrap())).collect();
    assert_eq!(places, [("Test Person", "this input"), ("Person Before", "routed into this input")]);
    let mut turned = context.clone();
    turned["tracks"][0]["path"]["modules"][0]["settings"][0] = json!("/api/racks/M462?on=true&gain_db=4");
    let mut followed = Followed::new(&context).unwrap();
    followed.look(7, &|_: &[usize]| Some(turned.clone()));
    assert_eq!(followed.changes, [json!({"sample": 7, "what": "track 1/path/microphone-1", "now": turned["tracks"][0]["path"]["modules"][0]})]);
}

/// The real cutter puts the context in the header and the same in the sidecar.
#[test]
fn a_recorded_take_has_the_context_in_the_file_and_in_the_sidecar() {
    let folder = Folder::new("both");
    let (path, _, _) = engine::record_take(&folder.0, 480);
    let context = read_capture_context(&path).unwrap();
    assert_eq!(context["start"]["tracks"][0]["recorder"]["gain_db"], json!(0.0));
    assert_eq!(context["start"], sidecar_of(&path)["capture_context"]);
    assert_eq!(escape_xml("<&>"), "&lt;&amp;&gt;");
}

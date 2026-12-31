// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The tests of derive.rs: a recorded take is opened, edited, exported and repaired, and its own bytes stay the same.

use super::super::engine::record_take;
use super::super::identity::{asset, read_identity, tests::Folder};
use super::*;
use std::time::SystemTime;

/// Asks for a new file from recording `identifier` in `folder`.
fn ask(folder: &Path, identifier: Uuid, mut request: Value) -> Result<Value, String> {
    request["uuid"] = json!(identifier.to_string());
    make(request.as_object().unwrap(), &[folder.to_path_buf()])
}

/// Gives the audio bytes of the file at `path`.
fn audio_of(path: &Path) -> Vec<u8> {
    let details = read_details(path).unwrap();
    let start = details.audio_start() as usize;
    std::fs::read(path).unwrap()[start..start + details.audio_length() as usize].to_vec()
}

fn samples_of(audio: &[u8]) -> Vec<i32> {
    audio.chunks_exact(3).map(|sample| i32::from_le_bytes([0, sample[0], sample[1], sample[2]]) >> 8).collect()
}

/// Writes a take as a crash leaves it: no checksum, and a header that knows only the first two of its four samples.
/// It was last written `age` ago.
fn crashed_take(folder: &Path, age: Duration) -> (PathBuf, Uuid, Vec<u8>) {
    let identifier = new_identifier(0);
    let header = super::super::broadcast_wave_header(&["TRK1 A & B".into()], 96_000, "2026-12-30", "00:00:02.00", "100", &identifier);
    let (mut bytes, size_at) = (header.bytes, header.size_at as usize);
    bytes[size_at..size_at + 4].copy_from_slice(&6u32.to_le_bytes());
    let audio: Vec<u8> = (1..=12).collect();
    bytes.extend(&audio);
    // One sample that was cut in the middle.
    bytes.push(13);
    let path = folder.join("crashed.wav");
    std::fs::write(&path, bytes).unwrap();
    File::options().write(true).open(&path).unwrap().set_modified(SystemTime::now() - age).unwrap();
    (path, identifier, audio)
}

/// The "done when" of the issue.
#[test]
fn a_take_that_is_opened_edited_and_exported_keeps_its_bytes() {
    let folder = Folder::new("export");
    let (wave, identifier, audio) = record_take(&folder.0, 480);
    let before = (std::fs::read(&wave).unwrap(), std::fs::metadata(&wave).unwrap().modified().unwrap(), std::fs::read(format!("{}.json", wave.display())).unwrap());
    let reply = ask(&folder.0, identifier, json!({"make": "export", "first_sample": 100, "end_sample": 300, "gain_db": -6.0, "fade_in_samples": 10, "fade_out_samples": 20})).unwrap();
    let after = (std::fs::read(&wave).unwrap(), std::fs::metadata(&wave).unwrap().modified().unwrap(), std::fs::read(format!("{}.json", wave.display())).unwrap());
    assert!(before == after, "the source, its time and its sidecar");

    let made = PathBuf::from(reply["path"].as_str().unwrap());
    assert_eq!(made, wave.with_file_name(format!("{} export.wav", wave.file_stem().unwrap().to_string_lossy())));
    let (source, exported) = (samples_of(&audio), samples_of(&audio_of(&made)));
    assert_eq!(exported.len(), 200);
    let gain = 10f64.powf(-6.0 / 20.0);
    assert_eq!((exported[0], exported[199]), (0, 0), "the ends of the fades");
    assert_eq!(exported[5], (f64::from(source[105]) * gain * 0.5).round() as i32, "the middle of the fade in");
    assert_eq!(exported[100], (f64::from(source[200]) * gain).round() as i32);

    // The new file names its source by its identifier, in the file and beside it.
    let details = read_details(&made).unwrap();
    assert_eq!(details.identity.source, Some(identifier));
    assert_ne!(details.identity.identifier, Some(identifier));
    assert_eq!(details.samples_of_day, read_details(&wave).unwrap().samples_of_day + 100, "the timecode of its first sample");
    let sidecar: Value = serde_json::from_str(&std::fs::read_to_string(format!("{}.json", made.display())).unwrap()).unwrap();
    assert_eq!(sidecar["derived_from"]["uuid"], json!(identifier.to_string()));
    assert_eq!(sidecar["derived_from"]["recipe"]["gain_db"], json!(-6.0));
    assert_eq!(reply["read_only"], json!(true));
    let found = asset(reply["uuid"].as_str().unwrap(), true, std::slice::from_ref(&folder.0)).unwrap()["files"][0].clone();
    assert_eq!((&found["check"]["state"], &found["derived_from"], &found["read_only"]), (&json!("unchanged"), &json!(identifier.to_string()), &json!(true)));
}

#[test]
fn an_export_with_no_change_has_the_same_audio_and_never_takes_the_name_of_another_file() {
    let folder = Folder::new("same");
    // An odd number of bytes: the padding byte does not come along.
    let (_, identifier, audio) = record_take(&folder.0, 481);
    let paths: Vec<PathBuf> = (0..2).map(|_| ask(&folder.0, identifier, json!({"make": "export"})).unwrap()["path"].as_str().unwrap().into()).collect();
    assert!(paths[1].to_string_lossy().ends_with(" export (2).wav"), "{paths:?}");
    for path in &paths {
        assert_eq!(audio_of(path), audio);
        assert_eq!(read_identity(path).unwrap().stored_checksum, read_identity(&paths[0]).unwrap().stored_checksum);
    }
}

#[test]
fn a_long_export_and_a_gain_that_is_too_loud() {
    let folder = Folder::new("loud");
    let frame_count = FRAMES_AT_ONCE as usize + 100;
    let (_, identifier, audio) = record_take(&folder.0, frame_count);
    let reply = ask(&folder.0, identifier, json!({"make": "export", "gain_db": 20})).unwrap();
    let expected: Vec<i32> = samples_of(&audio).iter().map(|sample| (f64::from(*sample) * 10.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32).collect();
    assert_eq!(samples_of(&audio_of(Path::new(reply["path"].as_str().unwrap()))), expected, "across two blocks");
    assert!(reply["clipped_samples"].as_u64().unwrap() > 0, "it is told");
}

#[test]
fn a_take_cut_short_is_repaired_in_a_copy() {
    let folder = Folder::new("repair");
    let (wave, identifier, audio) = crashed_take(&folder.0, Duration::from_secs(60));
    let before = std::fs::read(&wave).unwrap();
    assert!(ask(&folder.0, identifier, json!({"make": "export"})).unwrap_err().contains("not finished"));
    let reply = ask(&folder.0, identifier, json!({"make": "repair"})).unwrap();
    assert_eq!(std::fs::read(&wave).unwrap(), before, "the broken file");
    assert_eq!(super::super::protection::is_read_only(&wave), Some(false), "its permissions too");
    let made = Path::new(reply["path"].as_str().unwrap());
    let details = read_details(made).unwrap();
    assert_eq!(audio_of(made), audio, "all four samples, not the two that the old header knows");
    assert_eq!((details.samples_of_day, details.date.as_str(), details.track_names.as_slice()), (96_000, "2026-12-30", ["TRK1 A & B".to_string()].as_slice()));
    assert_eq!(details.identity.source, Some(identifier));
    // The repaired copy is a finished recording: it can be exported, and it is not repaired again.
    let repaired = Uuid::parse_str(reply["uuid"].as_str().unwrap()).unwrap();
    assert!(ask(&folder.0, repaired, json!({"make": "export"})).is_ok());
    assert!(ask(&folder.0, repaired, json!({"make": "repair"})).unwrap_err().contains("nothing to repair"));
}

/// The names of the tracks and the format of the audio are in two places. The new file follows the audio.
#[test]
fn a_file_with_fewer_names_than_tracks_keeps_its_tracks() {
    let folder = Folder::new("names");
    let write = |name: &str, tracks: usize| {
        let identifier = new_identifier(0);
        let header = super::super::broadcast_wave_header(&vec!["ONE".to_string(); tracks], 0, "2026-12-30", "00:00:00.00", "100", &identifier);
        let mut bytes = header.bytes;
        let last = bytes.windows(7).rposition(|window| window == b"<TRACK>").unwrap();
        bytes[last..last + 7].copy_from_slice(b"<OTHER>");
        bytes.extend(vec![1u8; tracks * SAMPLE_SIZE * 2]);
        let path = folder.0.join(name);
        std::fs::write(&path, bytes).unwrap();
        File::options().write(true).open(&path).unwrap().set_modified(SystemTime::now() - Duration::from_secs(60)).unwrap();
        identifier
    };
    let made = ask(&folder.0, write("two.wav", 2), json!({"make": "repair"})).unwrap();
    let details = read_details(Path::new(made["path"].as_str().unwrap())).unwrap();
    assert_eq!((details.frame_size, details.audio_length()), (2 * SAMPLE_SIZE as u64, 4 * SAMPLE_SIZE as u64));
    assert!(ask(&folder.0, write("many.wav", super::super::MOST_TRACKS + 1), json!({"make": "repair"})).unwrap_err().contains("not 24-bit"));
}

#[test]
fn a_take_that_is_still_written_is_left_alone() {
    let folder = Folder::new("still");
    let (_, identifier, _) = crashed_take(&folder.0, Duration::from_secs(1));
    assert!(ask(&folder.0, identifier, json!({"make": "repair"})).unwrap_err().contains("still being written"));
    assert_eq!(std::fs::read_dir(&folder.0).unwrap().count(), 1);
}

/// A finished take whose header or audio another program changed.
#[test]
fn a_damaged_size_is_repaired_and_changed_audio_is_refused() {
    let folder = Folder::new("damaged");
    let (wave, identifier, audio) = record_take(&folder.0, 480);
    let size_at = read_details(&wave).unwrap().audio_start() as usize - 4;
    let mut bytes = std::fs::read(&wave).unwrap();
    std::fs::remove_file(&wave).unwrap();
    bytes[size_at..size_at + 4].copy_from_slice(&30u32.to_le_bytes());
    std::fs::write(&wave, &bytes).unwrap();
    assert!(ask(&folder.0, identifier, json!({"make": "export"})).is_err());
    let reply = ask(&folder.0, identifier, json!({"make": "repair"})).unwrap();
    assert_eq!(audio_of(Path::new(reply["path"].as_str().unwrap())), audio);
    bytes[size_at + 50] ^= 1;
    std::fs::write(&wave, &bytes).unwrap();
    assert!(ask(&folder.0, identifier, json!({"make": "repair"})).unwrap_err().contains("would hide that"));
    assert!(ask(&folder.0, identifier, json!({"make": "export"})).unwrap_err().contains("changed"));
}

#[test]
fn a_request_that_is_not_clear_is_refused_and_makes_nothing() {
    let folder = Folder::new("unclear");
    let (_, identifier, _) = record_take(&folder.0, 480);
    let count = || std::fs::read_dir(&folder.0).unwrap().flatten().flat_map(|day| std::fs::read_dir(day.path()).unwrap()).count();
    let before = count();
    for request in [
        json!({"make": "overwrite"}),
        json!({"make": "export", "gain": 3}),
        json!({"make": "export", "gain_db": 400}),
        json!({"make": "export", "first_sample": 480}),
        json!({"make": "export", "end_sample": 481}),
        json!({"make": "export", "first_sample": -1}),
        json!({"make": "export", "fade_in_samples": 300, "fade_out_samples": 300}),
        json!({"make": "export", "fade_in_samples": u64::MAX, "fade_out_samples": 1}),
    ] {
        assert!(ask(&folder.0, identifier, request.clone()).is_err(), "{request}");
    }
    assert!(ask(&folder.0, Uuid::nil(), json!({"make": "export"})).unwrap_err().contains("no such recording"));
    assert_eq!(count(), before);
}

/// The rows "SPROCKETS" of the table in docs/METADATA-IN-FILES.md of the Audio Tap: where each new file carries its metadata.
#[test]
fn each_new_file_has_its_metadata_in_these_places() {
    let folder = Folder::new("places");
    let (wave, identifier, _) = record_take(&folder.0, 480);
    let chunks = |path: &Path| {
        let (bytes, mut position, mut names) = (std::fs::read(path).unwrap(), 12, Vec::new());
        while position < bytes.len() {
            names.push(String::from_utf8(bytes[position..position + 4].to_vec()).unwrap());
            let length = u32::from_le_bytes(bytes[position + 4..position + 8].try_into().unwrap()) as usize;
            position += 8 + length + length % 2;
        }
        names
    };
    let export = ask(&folder.0, identifier, json!({"make": "export"})).unwrap();
    for path in [&wave, Path::new(export["path"].as_str().unwrap())] {
        assert_eq!(chunks(path), ["JUNK", "bext", "fmt ", "iXML", "data"], "{}", path.display());
    }
    let copy = ask(&folder.0, identifier, json!({"make": "flac"})).unwrap();
    let path = Path::new(copy["files"][0]["path"].as_str().unwrap());
    let bytes = std::fs::read(path).unwrap();
    assert!(bytes.starts_with(b"fLaC"), "no ID3 tag stands before it");
    let has = |text: &str| bytes.windows(text.len()).any(|window| window == text.as_bytes());
    for name in ["AUDIO_SHA256=", "FILE_UID=", "PARENT_UID=", "PARENT_FILENAME=", "PARENT_AUDIO_SHA256=", "RECIPE=", "DATE=", "TIME_REFERENCE=", "TRACK_NAME="] {
        assert!(has(name), "{name}");
    }
}

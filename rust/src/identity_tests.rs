// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The tests of identity.rs: a take is recorded into a folder of its own, then renamed, moved, copied and edited.

use super::super::engine::record_take;
use super::*;

/// A folder that goes away at the end of its test.
pub(crate) struct Folder(pub PathBuf);

impl Folder {
    pub(crate) fn new(name: &str) -> Folder {
        let folder = std::env::temp_dir().join(format!("wbs-sprockets-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Folder(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn sidecar_of(wave: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(format!("{}.json", wave.display())).unwrap()).unwrap()
}

/// Gives what `asset` says of the first copy after a check.
fn checked(identifier: Uuid, folder: &Path) -> Value {
    asset(&identifier.to_string(), true, &[folder.to_path_buf()]).unwrap()["files"][0]["check"].clone()
}

/// Puts another file with `bytes` in the place of the file at `path`. Why: a finished take refuses writing.
fn replace(path: &Path, bytes: Vec<u8>) {
    std::fs::remove_file(path).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// Changes one byte of the file at `path`, `offset` bytes from the first `mark` in it.
fn change_byte(path: &Path, mark: &[u8], offset: usize) {
    let mut bytes = std::fs::read(path).unwrap();
    let at = bytes.windows(mark.len()).position(|window| window == mark).unwrap() + offset;
    bytes[at] ^= 1;
    replace(path, bytes);
}

/// Writes a file as SPROCKETS made it before the identifiers: the same file with no `FILE_UID` and no checksum.
fn older_file(folder: &Path) -> PathBuf {
    let audio = [1u8, 2, 3, 4, 5, 6];
    let mut bytes = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\xBB\0\0\x80\x32\x02\0\x03\0\x18\0iXML".to_vec();
    let xml = b"<?xml version=\"1.0\"?><BWFXML><TAPE>2026-12-01</TAPE></BWFXML>";
    bytes.extend((xml.len() as u32 + 1).to_le_bytes());
    bytes.extend(xml);
    bytes.extend(b" data");
    bytes.extend((audio.len() as u32).to_le_bytes());
    bytes.extend(audio);
    let path = folder.join("older.wav");
    std::fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn the_identifier_starts_with_the_time_of_the_first_sample() {
    let (first, second) = (new_identifier(super::super::RATE_SAMPLES * 1_000), new_identifier(super::super::RATE_SAMPLES * 1_001));
    assert_eq!(first.get_version_num(), 7);
    assert!(first < second);
    assert_eq!(first.get_timestamp().unwrap().to_unix().0, 1_000);
    assert_ne!(first, new_identifier(super::super::RATE_SAMPLES * 1_000), "two files that start together");
}

#[test]
fn a_closed_take_has_its_identifier_and_the_checksum_of_its_audio() {
    let folder = Folder::new("closed");
    // An odd number of bytes: the padding byte is not audio.
    let (wave, identifier, audio) = record_take(&folder.0, 481);
    assert_eq!(audio.len() % 2, 1);
    let identity = read_identity(&wave).unwrap();
    let expected = checksum_text(Sha256::new_with_prefix(&audio));
    assert_eq!(identity.identifier, Some(identifier));
    assert_eq!(identity.stored_checksum.as_deref(), Some(expected.as_str()));
    assert_eq!(audio_checksum(&wave, &identity).unwrap(), expected, "what the disk has");
    assert_eq!(sidecar_of(&wave)["asset"], json!({"uuid": identifier.to_string(), "audio_sha256": expected}));
}

#[test]
fn a_renamed_and_moved_take_is_found_from_the_reference_in_its_sidecar() {
    let folder = Folder::new("moved");
    let (wave, _, _) = record_take(&folder.0.join("bin"), 480);
    record_take(&folder.0.join("bin"), 480);
    older_file(&folder.0);
    let reference = Uuid::parse_str(sidecar_of(&wave)["asset"]["uuid"].as_str().unwrap()).unwrap();
    assert_eq!(find(reference, std::slice::from_ref(&folder.0)), std::slice::from_ref(&wave));
    let renamed = wave.with_file_name("the interview.WAV");
    std::fs::rename(&wave, &renamed).unwrap();
    assert_eq!(find(reference, std::slice::from_ref(&folder.0)), std::slice::from_ref(&renamed));
    let moved = folder.0.join("another bin/show 12/take.wav");
    std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
    std::fs::rename(&renamed, &moved).unwrap();
    // The new bin is given twice, once inside the other: one file, not two copies.
    assert_eq!(find(reference, &[folder.0.clone(), folder.0.join("another bin")]), [moved]);
    assert_eq!(checked(reference, &folder.0)["state"], json!("unchanged"));
}

#[test]
fn a_header_edit_leaves_the_checksum_and_a_changed_sample_does_not() {
    let folder = Folder::new("edited");
    let (wave, identifier, _) = record_take(&folder.0, 480);
    let before = checked(identifier, &folder.0);
    change_byte(&wave, b"SPROCKETS", 2);
    // A tool that adds a chunk after the audio.
    let mut bytes = std::fs::read(&wave).unwrap();
    bytes.extend(b"note\x04\0\0\0abcd");
    replace(&wave, bytes);
    assert_eq!(checked(identifier, &folder.0), before);
    assert_eq!(before["state"], json!("unchanged"));
    change_byte(&wave, b"data", 100);
    let after = checked(identifier, &folder.0);
    assert_eq!(after["state"], json!("changed"));
    assert_ne!(after["audio_sha256"], before["audio_sha256"]);
}

#[test]
fn every_copy_is_given_and_a_changed_one_is_told_apart() {
    let folder = Folder::new("copies");
    let (wave, identifier, _) = record_take(&folder.0, 480);
    let copy = folder.0.join("a copy.wav");
    std::fs::copy(&wave, &copy).unwrap();
    change_byte(&copy, b"data", 50);
    let answer = asset(&identifier.to_string(), true, std::slice::from_ref(&folder.0)).unwrap();
    let states: Vec<(&str, &str)> = answer["files"].as_array().unwrap().iter().map(|file| (file["path"].as_str().unwrap(), file["check"]["state"].as_str().unwrap())).collect();
    let mut expected = vec![(wave.to_str().unwrap(), "unchanged"), (copy.to_str().unwrap(), "changed")];
    expected.sort();
    assert_eq!(states, expected);
}

#[test]
fn an_older_file_opens_with_no_identifier() {
    let folder = Folder::new("older");
    let wave = older_file(&folder.0);
    let before = std::fs::read(&wave).unwrap();
    let identity = read_identity(&wave).unwrap();
    assert_eq!((identity.identifier, &identity.stored_checksum), (None, &None));
    assert_eq!(audio_checksum(&wave, &identity).unwrap(), checksum_text(Sha256::new_with_prefix([1u8, 2, 3, 4, 5, 6])));
    assert_eq!(std::fs::read(&wave).unwrap(), before, "nothing is written to it");
}

/// Why: a crash leaves the header as it was opened, and sizes that are up to one second old.
#[test]
fn a_take_cut_short_by_a_crash_has_its_identifier_and_is_not_sealed() {
    let folder = Folder::new("crashed");
    let identifier = new_identifier(0);
    let header = super::super::broadcast_wave_header(&["ONE".into()], 0, "2026-12-30", "00:00:00.00", "100", &identifier);
    let mut bytes = header.bytes;
    let size_at = header.size_at as usize;
    bytes[size_at..size_at + 4].copy_from_slice(&6u32.to_le_bytes());
    bytes.extend([1u8, 2, 3, 4, 5, 6]);
    bytes.extend([0u8; 3000]);
    let wave = folder.0.join("crashed.wav");
    std::fs::write(&wave, bytes).unwrap();
    assert_eq!(read_identity(&wave).unwrap().stored_checksum, None);
    let check = checked(identifier, &folder.0);
    assert_eq!(check["state"], json!("not sealed"));
    assert_eq!(check["audio_sha256"], json!(checksum_text(Sha256::new_with_prefix([1u8, 2, 3, 4, 5, 6]))));
}

#[test]
fn a_size_that_the_header_cannot_say_goes_to_the_end_in_whole_frames() {
    assert_eq!(audio_length(Some(6), 100, 107, 3), 6);
    assert_eq!(audio_length(None, 100, 5_000_000_100, 6), 4_999_999_998, "above 4 gigabytes, from before RF64");
    assert_eq!(audio_length(Some(4_999_999_992), 100, 5_000_000_100, 6), 4_999_999_992, "above 4 gigabytes in RF64");
    assert_eq!(audio_length(Some(500), 100, 110, 3), 9, "cut short");
}

#[test]
fn what_is_not_a_recording_is_refused() {
    let folder = Folder::new("refused");
    let path = folder.0.join("text.wav");
    std::fs::write(&path, "this is not a wave file").unwrap();
    assert!(read_identity(&path).is_err());
    assert!(asset("../../secret", false, &[]).is_err());
    assert_eq!(asset(&Uuid::nil().to_string(), true, std::slice::from_ref(&folder.0)).unwrap()["files"], json!([]));
}

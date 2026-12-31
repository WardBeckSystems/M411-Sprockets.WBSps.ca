// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The tests of flac_copy.rs: a recording is copied to FLAC, and what comes out of another decoder is compared with it.

use super::super::derive::make;
use super::super::engine::record_take;
use super::super::identity::{asset, read_capture_context, read_details, tests::Folder};
use super::*;

/// Asks for a FLAC copy of recording `identifier` in `folder`.
fn ask(folder: &Path, identifier: Uuid, mut request: Value) -> Result<Value, String> {
    request["uuid"] = json!(identifier.to_string());
    request["make"] = json!("flac");
    make(request.as_object().unwrap(), &[folder.to_path_buf()])
}

fn checksum(audio: &[u8]) -> String {
    checksum_text(Sha256::new_with_prefix(audio))
}

/// Writes a finished recording of `audio` as SPROCKETS lays it out, in any format.
fn finished(folder: &Path, channel_count: u16, bit_depth: u16, sample_rate: u32, audio: &[u8]) -> (PathBuf, Uuid) {
    let identifier = new_identifier(0);
    let tracks: String = (1..=channel_count).map(|track| format!("<TRACK><NAME>TRK{track} A &amp; B</NAME></TRACK>")).collect();
    let mut xml = format!("<BWFXML><FILE_UID>{identifier}</FILE_UID><TRACK_LIST>{tracks}</TRACK_LIST><WARD_BECK><CAPTURE_CONTEXT>{{\"room\":\"A &amp; B\"}}</CAPTURE_CONTEXT><AUDIO_SHA256>{}</AUDIO_SHA256></WARD_BECK></BWFXML>", checksum(audio));
    if xml.len() % 2 == 1 { xml.push(' '); }
    let mut file = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0".to_vec();
    let frame_size = channel_count * bit_depth / 8;
    file.extend(channel_count.to_le_bytes());
    file.extend(sample_rate.to_le_bytes());
    file.extend((sample_rate * u32::from(frame_size)).to_le_bytes());
    file.extend(frame_size.to_le_bytes());
    file.extend(bit_depth.to_le_bytes());
    file.extend(b"iXML");
    file.extend((xml.len() as u32).to_le_bytes());
    file.extend(xml.as_bytes());
    file.extend(b"data");
    file.extend((audio.len() as u32).to_le_bytes());
    file.extend(audio);
    let path = folder.join("take.wav");
    std::fs::write(&path, file).unwrap();
    (path, identifier)
}

/// Gives samples that try the encoder: a tone, noise, silence and both ends of the range.
fn samples(channel_count: usize, frame_count: usize, bit_depth: u16) -> Vec<u8> {
    let largest = (1i32 << (bit_depth - 1)) - 1;
    let sample = |frame: usize, channel: usize| match (frame / 3000 + channel) % 4 {
        0 => ((frame as f64 * (channel + 1) as f64 / 40.0).sin() * f64::from(largest)) as i32,
        1 => ((frame * 31 + channel) as u32).wrapping_mul(2_654_435_761) as i32 >> (32 - bit_depth),
        2 => 0,
        _ => if frame.is_multiple_of(2) { largest } else { -largest - 1 },
    };
    (0..frame_count).flat_map(|frame| (0..channel_count).flat_map(move |channel| sample(frame, channel).to_le_bytes().into_iter().take(usize::from(bit_depth / 8)))).collect()
}

/// Gives the audio of the tracks `tracks` alone.
fn part_of(audio: &[u8], channel_count: usize, sample_size: usize, tracks: Range<usize>) -> Vec<u8> {
    audio.chunks_exact(channel_count * sample_size).flat_map(|frame| frame[tracks.start * sample_size..tracks.end * sample_size].to_vec()).collect()
}

#[test]
fn a_take_and_its_flac_copy_have_one_checksum_and_the_take_keeps_its_bytes() {
    let folder = Folder::new("flac");
    let (wave, identifier, audio) = record_take(&folder.0, 20_001);
    let before = (std::fs::read(&wave).unwrap(), std::fs::metadata(&wave).unwrap().modified().unwrap());
    let reply = ask(&folder.0, identifier, json!({})).unwrap();
    assert!(before == (std::fs::read(&wave).unwrap(), std::fs::metadata(&wave).unwrap().modified().unwrap()));
    let file = &reply["files"][0];
    let path = Path::new(file["path"].as_str().unwrap());
    assert_eq!((path, reply["files"].as_array().unwrap().len()), (wave.with_extension("flac").as_path(), 1));
    assert_eq!((&file["audio_sha256"], &file["read_only"]), (&json!(checksum(&audio)), &json!(true)));
    assert!(std::fs::metadata(path).unwrap().len() < before.0.len() as u64);
    // Found by its own identifier, linked to its source, and checked by decoding.
    let found = asset(file["uuid"].as_str().unwrap(), true, std::slice::from_ref(&folder.0)).unwrap()["files"][0].clone();
    assert_eq!((&found["check"]["state"], &found["derived_from"]), (&json!("unchanged"), &json!(identifier.to_string())));
    let sidecar: Value = serde_json::from_str(&std::fs::read_to_string(format!("{}.json", path.display())).unwrap()).unwrap();
    assert_eq!(sidecar["derived_from"]["uuid"], json!(identifier.to_string()));
    // A second copy takes no name that is there.
    assert!(ask(&folder.0, identifier, json!({})).unwrap()["files"][0]["path"].as_str().unwrap().ends_with(" (2).flac"));
    // No new recording is made from a FLAC copy.
    let request = json!({"uuid": file["uuid"], "make": "export"});
    assert!(make(request.as_object().unwrap(), std::slice::from_ref(&folder.0)).unwrap_err().contains("FLAC copy"));
}

#[test]
fn every_sample_is_the_same_at_16_and_24_bits_and_in_a_set_of_files() {
    for (channel_count, bit_depth, sample_rate, frame_count) in [(1, 16, 44_100, 9000), (2, 16, 48_000, 9001), (2, 24, 48_000, 20_000), (8, 24, 96_000, 13_000), (20, 24, 48_000, 13_000), (64, 16, 48_000, 5000), (2, 24, 48_000, 1)] {
        let folder = Folder::new("flac-all");
        let audio = samples(channel_count, frame_count, bit_depth);
        let (_, identifier) = finished(&folder.0, channel_count as u16, bit_depth, sample_rate, &audio);
        let reply = ask(&folder.0, identifier, json!({})).unwrap();
        let files = reply["files"].as_array().unwrap();
        assert_eq!(files.len(), channel_count.div_ceil(8));
        for (file, first) in files.iter().zip((0..channel_count).step_by(8)) {
            let tracks = first..(first + 8).min(channel_count);
            let path = Path::new(file["path"].as_str().unwrap());
            assert_eq!(checksum_of(path).unwrap(), checksum(&part_of(&audio, channel_count, usize::from(bit_depth / 8), tracks.clone())), "{channel_count} channels, {bit_depth} bits, {tracks:?}");
            let comments = comments_of(path).unwrap();
            assert_eq!(comments.all(TRACK_NAME).collect::<Vec<_>>(), tracks.clone().map(|track| format!("TRK{} A & B", track + 1)).collect::<Vec<_>>());
            assert_eq!((comments.get(SOURCE_CHECKSUM), comments.get(SOURCE_ELEMENT)), (Some(checksum(&audio).as_str()), Some(identifier.to_string().as_str())));
        }
        if channel_count == 20 {
            assert!(files[2]["path"].as_str().unwrap().ends_with("take tracks 17-20.flac"));
        }
    }
}

/// Why: a copy can go to other people, and the names in the context were declared for the recording.
#[test]
fn the_capture_context_comes_along_only_when_asked() {
    let folder = Folder::new("flac-context");
    let (wave, identifier) = finished(&folder.0, 1, 24, 48_000, &samples(1, 100, 24));
    let context = |request| read_capture_context(Path::new(ask(&folder.0, identifier, request).unwrap()["files"][0]["path"].as_str().unwrap())).unwrap();
    assert_eq!(context(json!({})), json!({}));
    assert_eq!(context(json!({"context": true})), read_capture_context(&wave).unwrap());
    assert_eq!(read_capture_context(&wave).unwrap()["start"]["room"], json!("A & B"));
}

#[test]
fn a_changed_copy_is_found_and_a_copy_that_fails_leaves_nothing() {
    let folder = Folder::new("flac-damaged");
    let (_, identifier) = finished(&folder.0, 2, 24, 48_000, &samples(2, 9000, 24));
    let reply = ask(&folder.0, identifier, json!({})).unwrap()["files"][0].clone();
    let path = PathBuf::from(reply["path"].as_str().unwrap());
    let mut bytes = std::fs::read(&path).unwrap();
    let middle = bytes.len() - 1000;
    bytes[middle] ^= 1;
    std::fs::remove_file(&path).unwrap();
    std::fs::write(&path, bytes).unwrap();
    let state = asset(reply["uuid"].as_str().unwrap(), true, std::slice::from_ref(&folder.0)).unwrap()["files"][0]["check"]["state"].clone();
    assert!(state == json!("changed") || state == json!("unreadable"), "{state}");

    let folder = Folder::new("flac-refused");
    // FLAC cannot say this sample rate, which is known only when the files exist.
    let (wave, identifier) = finished(&folder.0, 10, 16, 2_000_000, &samples(10, 100, 16));
    assert!(ask(&folder.0, identifier, json!({})).unwrap_err().contains("could not make a FLAC copy"));
    assert!(ask(&folder.0, identifier, json!({"gain_db": 3})).is_err());
    assert!(ask(&folder.0, identifier, json!({"context": "yes"})).is_err());
    assert_eq!(std::fs::read_dir(&folder.0).unwrap().flatten().map(|entry| entry.path()).collect::<Vec<_>>(), [wave.clone()]);
    // Audio that no longer has its checksum is not copied.
    let mut bytes = std::fs::read(&wave).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    std::fs::write(&wave, bytes).unwrap();
    assert!(ask(&folder.0, identifier, json!({})).unwrap_err().contains("changed"));
    assert!(read_details(&wave).is_ok());
}

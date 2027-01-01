// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The tests of replay_files.rs: files written by the real writer of SPROCKETS (broadcast_wave.rs) into a folder of
//! their own, then listed, joined and read.

use super::*;
use crate::broadcast_wave::{broadcast_wave_header, WaveWriter};
use crate::identity::tests::Folder;

/// The day of the test files, and its first sample since 1970.
const DAY_TEXT: &str = "2026-12-30";
const DAY_START: u64 = 20_817 * DAY;

/// Gives the 24-bit sample of the ramp at the sample `sample` since 1970, for the track `track`: the count of the
/// samples of the day on the first track, and its negative on the second.
fn ramp(sample: u64, track: usize) -> i32 {
    let value = ((sample - DAY_START) % 4_000_000) as i32;
    if track == 0 { value } else { -value }
}

/// What a test file is made of.
struct Made<'made> {
    name: &'made str,
    /// The first sample since 1970, and the samples of each track.
    start: u64,
    frames: u64,
    track_count: usize,
    /// The tracks of the sidecar; None: the file has no sidecar.
    sidecar_tracks: Option<Value>,
    closed: bool,
}

/// Writes a file of the ramp with the real writer, and its sidecar. Gives its path.
fn make(folder: &Path, made: &Made) -> PathBuf {
    let names: Vec<String> = (1..=made.track_count).map(|track| format!("TRK{track}")).collect();
    let identifier = crate::identity::new_identifier(made.start);
    let header = broadcast_wave_header(&names, made.start - DAY_START, DAY_TEXT, "00:00:00:00", "25", &identifier);
    let mut writer = WaveWriter::create(&folder.join(DAY_TEXT).join(made.name), &header).unwrap();
    let mut audio = Vec::new();
    for frame in 0..made.frames {
        for track in 0..made.track_count {
            audio.extend_from_slice(&ramp(made.start + frame, track).to_le_bytes()[..3]);
        }
    }
    writer.write(&audio).unwrap();
    let path = writer.path.clone();
    if let Some(tracks) = &made.sidecar_tracks {
        crate::mix_follow::write_sidecar(&path, &json!({"start": {"sample_since_unix_epoch": made.start}, "tracks": tracks}));
    }
    if made.closed {
        writer.close().unwrap();
    }
    path
}

/// The sidecar tracks of a stereo strip 5.
fn strip_five() -> Value {
    json!([{"n": 1, "flow": "wbs-band", "channel": 1, "gain_db": 0.0, "strip": 5, "side": 1}, {"n": 2, "flow": "wbs-band", "channel": 2, "gain_db": 3.0, "strip": 5, "side": 2}])
}

/// Reads `frame_count` samples of both tracks from `position`, as 24-bit numbers.
fn read_numbers(reader: &mut Reader, position: u64, frame_count: usize) -> [Vec<i32>; 2] {
    let mut out = vec![Vec::new(), Vec::new()];
    reader.read(position, frame_count, &[0, 1], &mut out).unwrap();
    let numbers = |samples: &[f32]| samples.iter().map(|sample| (sample * 8_388_608.0).round() as i32).collect::<Vec<i32>>();
    [numbers(&out[0]), numbers(&out[1])]
}

#[test]
fn the_days_since_1970_of_a_date() {
    assert_eq!(days_since_1970("1970-01-01"), Some(0));
    assert_eq!(days_since_1970("2000-03-01"), Some(11_017));
    assert_eq!(days_since_1970(DAY_TEXT), Some(DAY_START / DAY));
    assert_eq!((days_since_1970("2026-13-01"), days_since_1970("yesterday"), days_since_1970("")), (None, None, None));
}

#[test]
fn a_sample_of_24_bits_keeps_its_sign() {
    assert_eq!(sample_of([0, 0, 0x40]), 0.5);
    assert_eq!(sample_of([0, 0, 0x80]), -1.0);
    assert_eq!(sample_of([0xFF, 0xFF, 0xFF]), -1.0 / 8_388_608.0);
}

/// Two files of one capture: the second starts 5000 samples after the first, which runs one second (the overlap) more.
#[test]
fn two_overlapping_files_give_one_unbroken_ramp() {
    let folder = Folder::new("replay-ramp");
    let start = DAY_START + 36_000 * RATE_SAMPLES;
    make(&folder.0, &Made { name: "first.wav", start, frames: 5000 + OVERLAP, track_count: 2, sidecar_tracks: Some(strip_five()), closed: true });
    make(&folder.0, &Made { name: "second.wav", start: start + 5000, frames: 3000, track_count: 2, sidecar_tracks: Some(strip_five()), closed: true });
    let listed = list(&[folder.0.clone()], DAY_TEXT);
    assert_eq!(listed.refused, Vec::<String>::new());
    assert_eq!(listed.recordings.len(), 1, "one capture is one recording");
    let recording = listed.recordings[0].clone();
    // The first file ends after the second one: the recording is as long as the files reach.
    assert_eq!((recording.files.len(), recording.frames(), recording.track_count()), (2, 5000 + OVERLAP, 2));
    assert_eq!(recording.files[0].tracks[1], TrackFacts { flow: "wbs-band".into(), channel: 2, gain_decibels: 3.0, strip: Some((5, 2)) });
    let line = recording.json("25");
    assert_eq!((line["start"].clone(), line["seconds"].clone(), line["tracks"].clone(), line["files"].clone(), line["strips"].clone()), (json!("10:00:00:00"), json!(1), json!(2), json!(2), json!([5])));
    let mut reader = Reader::new(recording);
    // Across the join, in one read and in reads that end and start on it.
    let [left, right] = read_numbers(&mut reader, 4000, 3000);
    let expected: Vec<i32> = (4000..7000).map(|frame| ramp(start + frame, 0)).collect();
    assert_eq!(left, expected, "no sample is read twice and none is left out");
    assert_eq!(right, expected.iter().map(|value| -value).collect::<Vec<i32>>());
    assert_eq!(read_numbers(&mut reader, 4990, 10)[0], (4990..5000).map(|frame| ramp(start + frame, 0)).collect::<Vec<i32>>());
    assert_eq!(read_numbers(&mut reader, 5000, 10)[0], (5000..5010).map(|frame| ramp(start + frame, 0)).collect::<Vec<i32>>());
    // A read longer than one read of the disk, from the start.
    assert_eq!(read_numbers(&mut reader, 0, 12_000)[0], (0..12_000).map(|frame| ramp(start + frame, 0)).collect::<Vec<i32>>());
}

#[test]
fn past_the_end_and_a_track_that_is_not_there_are_silent() {
    let folder = Folder::new("replay-end");
    let start = DAY_START + 100;
    make(&folder.0, &Made { name: "short.wav", start, frames: 50, track_count: 1, sidecar_tracks: Some(json!([{"n": 1, "flow": "wbs-mic"}])), closed: true });
    let mut reader = Reader::new(list(&[folder.0.clone()], DAY_TEXT).recordings.remove(0));
    let [first, second] = read_numbers(&mut reader, 40, 20);
    assert_eq!(first, (40..50).map(|frame| ramp(start + frame, 0)).chain(std::iter::repeat_n(0, 10)).collect::<Vec<i32>>());
    assert_eq!(second, vec![0; 20], "the file has one track");
    assert_eq!(read_numbers(&mut reader, 5000, 4)[0], vec![0; 4]);
    assert_eq!(reader.recording().files[0].tracks[0], TrackFacts { flow: "wbs-mic".into(), channel: 0, gain_decibels: 0.0, strip: None });
}

/// Files of two captures, and of a change of the tracks, are recordings of their own.
#[test]
fn another_capture_and_other_tracks_start_another_recording() {
    let folder = Folder::new("replay-two");
    let start = DAY_START + 1000;
    let mono = json!([{"n": 1, "flow": "wbs-mic", "channel": 1, "strip": 2, "side": 1}]);
    make(&folder.0, &Made { name: "one.wav", start, frames: 100, track_count: 1, sidecar_tracks: Some(mono.clone()), closed: true });
    // A hole of ten samples: not the same capture.
    make(&folder.0, &Made { name: "two.wav", start: start + 110, frames: 100, track_count: 1, sidecar_tracks: Some(mono.clone()), closed: true });
    // At the end of the second file, but with another strip on the track.
    make(&folder.0, &Made { name: "three.wav", start: start + 210, frames: 100, track_count: 1, sidecar_tracks: Some(json!([{"n": 1, "flow": "wbs-mic", "channel": 1, "strip": 3, "side": 1}])), closed: true });
    // At the end of the third file, with the same tracks: it goes on.
    make(&folder.0, &Made { name: "four.wav", start: start + 310, frames: 100, track_count: 1, sidecar_tracks: Some(json!([{"n": 1, "flow": "wbs-mic", "channel": 1, "strip": 3, "side": 1}])), closed: true });
    let listed = list(&[folder.0.clone()], DAY_TEXT);
    assert_eq!(listed.recordings.iter().map(|recording| (recording.files.len(), recording.frames())).collect::<Vec<_>>(), vec![(1, 100), (1, 100), (2, 200)]);
}

#[test]
fn a_file_with_no_sidecar_is_listed_by_its_own_clock_and_names_no_strip() {
    let folder = Folder::new("replay-bare");
    let start = DAY_START + 7 * RATE_SAMPLES;
    make(&folder.0, &Made { name: "bare.wav", start, frames: 480, track_count: 2, sidecar_tracks: None, closed: true });
    make(&folder.0, &Made { name: "bare next.wav", start: start + 480, frames: 480, track_count: 2, sidecar_tracks: None, closed: true });
    let listed = list(&[folder.0.clone()], DAY_TEXT);
    assert_eq!(listed.recordings.len(), 1);
    let recording = listed.recordings[0].clone();
    assert_eq!((recording.files[0].has_sidecar, recording.files[0].tracks.len(), recording.frames()), (false, 0, 960));
    assert_eq!(recording.json("25")["sidecar"], json!(false));
    let mut reader = Reader::new(recording);
    assert_eq!(read_numbers(&mut reader, 470, 20)[0], (470..490).map(|frame| ramp(start + frame, 0)).collect::<Vec<i32>>());
}

#[test]
fn an_open_file_another_format_and_a_bad_day_are_refused_with_the_reason() {
    let folder = Folder::new("replay-refused");
    make(&folder.0, &Made { name: "open.wav", start: DAY_START, frames: 10, track_count: 1, sidecar_tracks: None, closed: false });
    // 16 bit, 44.1 kilohertz, with a checksum element so that only the format is wrong.
    let mut bytes = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x44\xAC\0\0\x88\x58\x01\0\x02\0\x10\0iXML".to_vec();
    let xml = format!("<BWFXML><AUDIO_SHA256>{}</AUDIO_SHA256></BWFXML>", "0".repeat(64));
    bytes.extend((xml.len() as u32).to_le_bytes());
    bytes.extend(xml.as_bytes());
    bytes.extend(b"data\x02\0\0\0\x01\x02");
    std::fs::write(folder.0.join(DAY_TEXT).join("other.wav"), bytes).unwrap();
    std::fs::write(folder.0.join(DAY_TEXT).join("copy.flac"), b"fLaC").unwrap();
    let listed = list(&[folder.0.clone()], DAY_TEXT);
    assert!(listed.recordings.is_empty());
    assert_eq!(listed.refused.len(), 2, "{:?}", listed.refused);
    assert!(listed.refused[0].contains("open.wav") && listed.refused[0].contains("is open"), "{:?}", listed.refused);
    assert!(listed.refused[1].contains("other.wav") && listed.refused[1].contains("44100 Hz, 16 bit"), "{:?}", listed.refused);
    let bad_day = list(&[folder.0.clone()], "../..");
    assert!(bad_day.recordings.is_empty() && bad_day.refused[0].contains("day must be a date"));
    assert!(list(&[folder.0.clone()], "2026-12-29").recordings.is_empty(), "a day with no folder");
}

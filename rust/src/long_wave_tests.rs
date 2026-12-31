// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The tests of long_wave.rs and of the change to RF64 in `WaveWriter`: with a small limit, with files of the real size that
//! are mostly a hole, and (when asked) with a real take above 4 gigabytes.

use super::super::identity::{self, asset, new_identifier, read_details, read_identity, tests::Folder};
use super::super::long_wave::{audio_size_in, long_start, LARGEST_SHORT_SIZE, START_SIZE};
use super::*;
use std::time::SystemTime;

/// Opens a take of `track_count` tracks that becomes long above `limit` bytes.
fn take(folder: &Path, name: &str, track_count: usize, limit: u64) -> (WaveWriter, Uuid) {
    let identifier = new_identifier(0);
    let tracks: Vec<String> = (1..=track_count).map(|track| format!("TRK{track}")).collect();
    let mut file = WaveWriter::create(&folder.join(name), &broadcast_wave_header(&tracks, 0, "2026-12-31", "00:00:00.00", "100", &identifier)).unwrap();
    file.largest_short_size = limit;
    (file, identifier)
}

/// Gives `length` bytes that do not repeat soon.
fn audio(length: usize) -> Vec<u8> {
    (0..length as u32).map(|index| (index.wrapping_mul(2_654_435_761) >> 24) as u8).collect()
}

/// Gives the audio of the file at `path`.
fn audio_of(path: &Path) -> Vec<u8> {
    let details = read_details(path).unwrap();
    let start = details.audio_start() as usize;
    std::fs::read(path).unwrap()[start..start + details.audio_length() as usize].to_vec()
}

fn number_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}

#[test]
fn a_take_that_becomes_long_keeps_its_audio_and_its_checksum() {
    let folder = Folder::new("long");
    let audio = audio(3 * 2 * 4001);
    let mut closed = Vec::new();
    for (name, limit) in [("short.wav", LARGEST_SHORT_SIZE), ("long.wav", 10_000)] {
        let (mut file, identifier) = take(&folder.0, name, 2, limit);
        let mut forms = Vec::new();
        for block in audio.chunks(5000) {
            file.write(block).unwrap();
            file.fix_sizes().unwrap();
            // It opens at each moment while it grows, with all that is written.
            assert_eq!(read_details(&file.path).unwrap().audio_length(), file.data);
            forms.push(file.is_long);
        }
        assert_eq!((forms[0], forms[4]), (false, name == "long.wav"));
        let path = file.path.clone();
        closed.push(file.close().unwrap().checksum);
        assert_eq!(audio_of(&path), audio);
        assert_eq!(super::super::protection::is_read_only(&path), Some(true));
        let found = asset(&identifier.to_string(), true, std::slice::from_ref(&folder.0)).unwrap();
        assert_eq!(found["files"][0]["check"]["state"], json!("unchanged"), "{name}");
    }
    assert_eq!(closed[0], closed[1], "the checksum is that of the audio, whatever the container");
    let [short, long] = ["short.wav", "long.wav"].map(|name| std::fs::read(folder.0.join(name)).unwrap());
    assert_eq!((&short[..4], &short[12..16]), (&b"RIFF"[..], &b"JUNK"[..]));
    assert_eq!((&long[..16], short.len()), (&b"RF64\xff\xff\xff\xffWAVEds64"[..], long.len()));
    assert_eq!([number_at(&long, 20), number_at(&long, 28), number_at(&long, 36)], [long.len() as u64 - 8, audio.len() as u64, 4001]);
}

/// The four states that a crash can leave, before, between and after the two writes of the change.
#[test]
fn a_crash_on_each_side_of_the_change_leaves_a_file_that_opens_and_can_be_repaired() {
    let folder = Folder::new("long-crash");
    let audio = audio(3 * 2 * 3000);
    let (known, later) = audio.split_at(3 * 2 * 1000);
    let (mut file, identifier) = take(&folder.0, "take.wav", 2, 12_000);
    let size_at = file.size_at as usize;
    file.write(known).unwrap();
    file.fix_sizes().unwrap();
    assert!(!file.is_long);
    file.write(later).unwrap();
    file.file.flush().unwrap();
    let before = std::fs::read(&file.path).unwrap();
    file.fix_sizes().unwrap();
    assert!(file.is_long);
    let after = std::fs::read(&file.path).unwrap();
    let path = file.path.clone();
    drop(file);
    let mut between = after.clone();
    between[size_at..size_at + 4].copy_from_slice(&before[size_at..size_at + 4]);
    // A power cut can also lose the end of the audio, but keep the sizes.
    let lost = after[..after.len() - 1000].to_vec();
    let whole_frames = (audio.len() - 1000) / 6 * 6;
    for (state, bytes, expected, repaired) in [("before", before, known.len(), audio.len()), ("between", between, known.len(), audio.len()), ("after", after, audio.len(), audio.len()), ("lost", lost, whole_frames, whole_frames)] {
        std::fs::write(&path, bytes).unwrap();
        File::options().write(true).open(&path).unwrap().set_modified(SystemTime::now() - Duration::from_secs(60)).unwrap();
        let identity = read_identity(&path).unwrap();
        assert_eq!((identity.identifier, &identity.stored_checksum), (Some(identifier), &None), "{state}");
        assert_eq!(audio_of(&path), audio[..expected], "{state}");
        let request = json!({"uuid": identifier.to_string(), "make": "repair"});
        let made = super::super::derive::make(request.as_object().unwrap(), std::slice::from_ref(&folder.0)).unwrap();
        let made = Path::new(made["path"].as_str().unwrap());
        assert_eq!(audio_of(made), audio[..repaired], "{state}");
        std::fs::remove_file(made).unwrap();
    }
}

/// Moves the end of the file to `end`. What is between is a hole, which takes no room on the disk.
fn skip_to(file: &mut WaveWriter, end: u64) {
    file.data = end - file.size_at - 4;
    file.file.seek(SeekFrom::Start(end)).unwrap();
    file.file.get_ref().set_len(end).unwrap();
}

#[test]
fn the_change_is_at_the_last_size_that_fits_in_32_bits() {
    let folder = Folder::new("long-limit");
    let (mut file, _) = take(&folder.0, "take.wav", 2, LARGEST_SHORT_SIZE);
    let largest = u64::from(u32::MAX) - 1;
    skip_to(&mut file, largest + 8);
    file.fix_sizes().unwrap();
    let start = |path: &Path| {
        use std::io::Read;
        let mut bytes = Vec::new();
        File::open(path).unwrap().take(1 << 15).read_to_end(&mut bytes).unwrap();
        bytes
    };
    let bytes = start(&file.path);
    assert_eq!((&bytes[..8], file.is_long), (&b"RIFF\xfe\xff\xff\xff"[..], false));
    assert_eq!(read_details(&file.path).unwrap().audio_length(), file.data);
    file.write(&[1; 6]).unwrap();
    file.fix_sizes().unwrap();
    let bytes = start(&file.path);
    let size_at = file.size_at as usize;
    assert_eq!((&bytes[..8], &bytes[size_at..size_at + 4]), (&b"RF64\xff\xff\xff\xff"[..], &[0xff; 4][..]));
    assert_eq!([number_at(&bytes, 20), number_at(&bytes, 28), number_at(&bytes, 36)], [largest + 6, file.data, file.data / 6]);
    assert_eq!(read_details(&file.path).unwrap().audio_length(), file.data);
}

/// The largest file of SPROCKETS: 64 tracks, ten minutes and one second.
#[test]
fn the_sizes_of_the_largest_take() {
    let audio = 64 * 3 * 48_000 * 601u64;
    assert_eq!(audio, 5_538_816_000);
    let start = long_start(audio + 5000, audio, 64 * 3);
    assert_eq!(start.len(), START_SIZE);
    assert_eq!([number_at(&start, 20), number_at(&start, 28), number_at(&start, 36)], [audio + 4992, audio, 601 * 48_000]);
    assert_eq!((audio_size_in(&start[20..]), audio_size_in(&start[20..30])), (Some(audio), None));
}

/// A recording above 4 gigabytes from before RF64: its two sizes are the largest 32-bit number.
#[test]
fn an_older_take_above_4_gigabytes_still_opens_to_its_end() {
    let folder = Folder::new("long-older");
    let (mut file, identifier) = take(&folder.0, "take.wav", 64, u64::MAX);
    let audio_start = file.size_at + 4;
    skip_to(&mut file, audio_start + 192 * 23_000_000);
    file.write_at(4, &[0xff; 4]).unwrap();
    file.write_at(file.size_at, &[0xff; 4]).unwrap();
    let details = read_details(&file.path).unwrap();
    assert_eq!((details.identity.identifier, details.audio_length()), (Some(identifier), 192 * 23_000_000));
}

/// The "done when" of the issue, with a real take: 64 tracks, ten minutes and one second, through the writer thread, then
/// its FLAC copy. It writes about 10 gigabytes to the folder in WBS_LONG_TAKE_FOLDER and leaves them there for other programs.
///
/// `WBS_LONG_TAKE_FOLDER=<folder> cargo test --release -- --ignored --nocapture a_real_take`
#[test]
#[ignore = "writes 10 gigabytes"]
fn a_real_take_above_4_gigabytes() {
    let folder = PathBuf::from(std::env::var_os("WBS_LONG_TAKE_FOLDER").expect("WBS_LONG_TAKE_FOLDER"));
    let (identifier, path) = (new_identifier(0), folder.join("long take.wav"));
    let tracks: Vec<String> = (1..=64).map(|track| format!("TRK{track}")).collect();
    let header = broadcast_wave_header(&tracks, 0, "2026-12-31", "00:00:00.00", "100", &identifier);
    // One second of a tone and some noise, another one on each track.
    let noise = audio(48_000 * 64);
    let second: Vec<u8> = (0..48_000 * 64).flat_map(|index| {
        let (frame, track) = ((index / 64) as f64, (index % 64) as f64);
        let tone = (frame * (track + 1.0) * 100.0 * std::f64::consts::TAU / 48_000.0).sin() * 2_000_000.0;
        (tone as i32 + i32::from(noise[index]) * 16).to_le_bytes().into_iter().take(3)
    }).collect();
    let (commands, received) = std::sync::mpsc::sync_channel::<Command>(4);
    let (to_writer, from_here) = std::sync::mpsc::channel();
    let relay = std::thread::spawn(move || received.into_iter().for_each(|command| to_writer.send(command).unwrap()));
    let writer = std::thread::spawn(move || writer_with(from_here, &|_: &[usize]| None));
    let sidecar = json!({"file": "long take.wav", "tracks": tracks, "asset": {"uuid": identifier.to_string()}});
    commands.send(Command::Open { id: 1, identifier, path: path.clone(), header, sidecar }).unwrap();
    for index in 0..601usize {
        let mut bytes = second.clone();
        bytes.rotate_left(index * 192 * 7);
        commands.send(Command::Data { id: 1, bytes }).unwrap();
        std::thread::sleep(Duration::from_millis(15));
        if [300, 480, 590].contains(&index) {
            let details = read_details(&path).unwrap();
            println!("growing at {index} s: {} bytes of audio in the header", details.audio_length());
        }
    }
    commands.send(Command::Close { id: 1 }).unwrap();
    drop(commands);
    relay.join().unwrap();
    writer.join().unwrap();
    let details = read_details(&path).unwrap();
    assert_eq!(details.audio_length(), 5_538_816_000);
    let started = Instant::now();
    let checksum = identity::audio_checksum(&path, &details.identity).unwrap();
    println!("{checksum} is the checksum of {} (read in {:?})", path.display(), started.elapsed());
    assert_eq!(Some(checksum), details.identity.stored_checksum);
    let started = Instant::now();
    let request = json!({"uuid": identifier.to_string(), "make": "flac"});
    let reply = super::super::derive::make(request.as_object().unwrap(), std::slice::from_ref(&folder)).unwrap();
    println!("the FLAC copy took {:?}: {reply:#}", started.elapsed());
    assert_eq!(reply["files"].as_array().unwrap().len(), 8);
}

// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The header of a two-track Broadcast WAVE that starts at 10:00:00.00. No Tap is needed.
use wbs_sprockets::{broadcast_wave_header, timecode_label, timecode_parse, RATE, RECORD_FRAME_RATE, WaveHeader};
use uuid::Uuid;

fn main() {
    let start = timecode_parse("10:00:00:00", RECORD_FRAME_RATE).unwrap(); // samples since midnight
    assert_eq!(start, 10 * 3600 * u64::from(RATE));
    let timecode = timecode_label(start, RECORD_FRAME_RATE);
    let tracks = ["LEFT".to_string(), "RIGHT".to_string()];
    let WaveHeader { bytes: header, size_at: data_size_at, .. } = broadcast_wave_header(&tracks, start, "2026-01-31", &timecode, RECORD_FRAME_RATE, &Uuid::now_v7());
    assert_eq!(&header[..4], b"RIFF");
    println!("{timecode}: {} bytes of header, the data size goes at byte {data_size_at}", header.len());
}

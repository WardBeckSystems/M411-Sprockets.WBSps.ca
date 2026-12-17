// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The header of a two-track Broadcast WAVE that starts at 10:00:00.00. No Tap is needed.
use wbs_sprockets::{bwf_header, tc_label, tc_parse, RATE, RECORD_FPS};

fn main() {
    let start = tc_parse("10:00:00:00", RECORD_FPS).unwrap(); // samples since midnight
    assert_eq!(start, 10 * 3600 * u64::from(RATE));
    let tc = tc_label(start, RECORD_FPS);
    let tracks = ["LEFT".to_string(), "RIGHT".to_string()];
    let (header, data_size_at) = bwf_header(&tracks, start, "2026-01-31", &tc, RECORD_FPS);
    assert_eq!(&header[..4], b"RIFF");
    println!("{tc}: {} bytes of header, the data size goes at byte {data_size_at}", header.len());
}

// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The sizes of a WAVE file above 4 gigabytes (WardBeckSystems/WBSps.ca-Site-building-tools#143): RF64, of EBU (European
//! Broadcasting Union) Tech 3306.
//!
//! - The sizes in a WAVE file are 32-bit numbers. In RF64 the first four letters are `RF64`, those numbers are the largest
//!   that there is, and the real sizes are 64-bit numbers in a chunk `ds64`, which is the first one.
//! - Each file starts as an ordinary WAVE file with an empty chunk (`JUNK`) as large as `ds64`. When the file passes
//!   4 gigabytes, `ds64` takes its place. Nothing moves, so the audio and its checksum stay the same. A shorter file stays
//!   an ordinary WAVE file.
//! - The change is one write of the first 48 bytes, then one of the size of the audio. After each of them, and before the
//!   first, the file opens: a crash between two writes loses nothing.
//!
//! Why RF64 and not BW64 (ITU-R (International Telecommunication Union, Radiocommunication Sector) BS.2088), the newer name
//! of the same layout: fewer programs open BW64. libsndfile 1.2.2 and GStreamer 1.24 refuse it, and ffmpeg opens both.
//! BW64 is read here too. It is the form for a file with an Audio Definition Model, which is a new linked file.

/// The size in a 32-bit field that says: the size is in the `ds64` chunk.
pub(super) const SIZE_IS_ELSEWHERE: u32 = u32::MAX;
/// The largest size that is written in a 32-bit field.
pub(super) const LARGEST_SHORT_SIZE: u64 = SIZE_IS_ELSEWHERE as u64 - 1;
/// The size of a `ds64` chunk with no table: three 64-bit numbers and the length of the table.
const SIZES_SIZE: usize = 28;
/// The bytes from the start of the file to the end of the `ds64` chunk.
pub(super) const START_SIZE: usize = 12 + 8 + SIZES_SIZE;

/// Gives the start of a file that has no audio yet: the form, and the empty place for the sizes.
pub(super) fn short_start() -> Vec<u8> {
    let mut start = b"RIFF\0\0\0\0WAVEJUNK".to_vec();
    start.extend_from_slice(&(SIZES_SIZE as u32).to_le_bytes());
    start.resize(START_SIZE, 0);
    start
}

/// Gives the start of an RF64 file of `file_length` bytes, with `audio` bytes of audio in frames of `frame_size` bytes.
pub(super) fn long_start(file_length: u64, audio: u64, frame_size: u64) -> Vec<u8> {
    let mut start = b"RF64".to_vec();
    start.extend_from_slice(&SIZE_IS_ELSEWHERE.to_le_bytes());
    start.extend_from_slice(b"WAVEds64");
    start.extend_from_slice(&(SIZES_SIZE as u32).to_le_bytes());
    for number in [file_length - 8, audio, audio / frame_size.max(1)] {
        start.extend_from_slice(&number.to_le_bytes());
    }
    // No other chunk is so long that it needs a row in the table.
    start.resize(START_SIZE, 0);
    start
}

/// Tells whether a file with the first four letters `form` has a `ds64` chunk.
pub(super) fn is_long(form: &[u8]) -> bool {
    matches!(form, b"RF64" | b"BW64")
}

/// Gives the size of the audio in the content of a `ds64` chunk. None: the chunk is damaged.
pub(super) fn audio_size_in(content: &[u8]) -> Option<u64> {
    content.get(8..16)?.try_into().ok().map(u64::from_le_bytes)
}

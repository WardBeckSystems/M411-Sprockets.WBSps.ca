// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The timecode and the clock of SPROCKETS: timecode labels, timecode parsing, the UTC (Coordinated Universal Time)
//! clock from MXL (Media eXchange Layer), the local
//! zone offset and the date.
//!
//! Why a separate file: timecode is one job that has its own tests. lib.rs (status, POST), engine.rs (cuts, file
//! names) and store.rs (IN and OUT in sprockets.json) use it. lib.rs re-exports `timecode_label`,
//! `timecode_parse` and `RECORD_FRAME_RATE`.

use super::RATE_SAMPLES;

// ── timecode ─────────────────────────────────────────────────────────────────────────────────────────────────────────

/// Gives the whole frames a second of a rate (29.97 counts 30).
fn nominal(frame_rate: &str) -> u64 {
    match frame_rate { "24" => 24, "25" => 25, "100" => 100, _ => 30 }
}
/// Tells if the rate uses drop frame (29.97 only).
fn drop_frame(frame_rate: &str) -> bool {
    frame_rate == "29.97"
}

/// Gives the timecode label of samples since midnight (29.97: drop frame, `;` before the frames; 100: `.`).
///
/// Why: the TRANSPORT, IN, OUT and the files show timecode.
pub fn timecode_label(samples_of_day: u64, frame_rate: &str) -> String {
    let nominal_rate = nominal(frame_rate);
    let (hours, minutes, seconds, frames) = if drop_frame(frame_rate) {
        let mut frame_count = samples_of_day * 30000 / (1001 * RATE_SAMPLES);
        let (ten_minute_blocks, frames_into_block) = (frame_count / 17982, frame_count % 17982);
        frame_count += 18 * ten_minute_blocks + if frames_into_block < 2 { 0 } else { 2 * ((frames_into_block - 2) / 1798) };
        (frame_count / 108000, (frame_count / 1800) % 60, (frame_count / 30) % 60, frame_count % 30)
    } else {
        let frame_count = samples_of_day * nominal_rate / RATE_SAMPLES;
        (frame_count / (3600 * nominal_rate), (frame_count / (60 * nominal_rate)) % 60, (frame_count / nominal_rate) % 60, frame_count % nominal_rate)
    };
    format!("{:02}:{:02}:{:02}{}{:02}", hours % 24, minutes, seconds, if drop_frame(frame_rate) { ';' } else if nominal_rate >= 100 { '.' } else { ':' }, frames)
}

/// Reads "HH:MM:SS:FF" (with `:`, `;`, `.` or `,` between) and gives the samples since midnight at the start of that frame.
///
/// Why: IN and OUT come as text from the face and from sprockets.json.
pub fn timecode_parse(text: &str, frame_rate: &str) -> Result<u64, String> {
    let parts: Vec<u64> = text.split([':', ';', '.', ',']).map(|part| part.trim().parse::<u64>()).collect::<Result<_, _>>().map_err(|_| format!("'{text}' is not HH:MM:SS:FF"))?;
    let [hours, minutes, seconds, frames] = match parts.as_slice() {
        [hours, minutes, seconds] => [*hours, *minutes, *seconds, 0],
        [hours, minutes, seconds, frames] => [*hours, *minutes, *seconds, *frames],
        _ => return Err(format!("'{text}' is not HH:MM:SS:FF")),
    };
    let nominal_rate = nominal(frame_rate);
    if hours > 23 || minutes > 59 || seconds > 59 || frames >= nominal_rate {
        return Err(format!("'{text}' is not a time of day at {frame_rate} fps"));
    }
    if drop_frame(frame_rate) {
        if seconds == 0 && frames < 2 && minutes % 10 != 0 {
            return Err(format!("{text}: drop frame skips frames 00 and 01 of that minute"));
        }
        let total_minutes = 60 * hours + minutes;
        let frame_count = 108000 * hours + 1800 * minutes + 30 * seconds + frames - 2 * (total_minutes - total_minutes / 10);
        // The first sample of the frame (rounded up: the label of that sample is this frame).
        Ok((frame_count * 1001 * RATE_SAMPLES).div_ceil(30000))
    } else {
        Ok(((3600 * hours + 60 * minutes + seconds) * nominal_rate + frames) * RATE_SAMPLES / nominal_rate)
    }
}

/// Gives the first sample at or after `samples` (since the Unix epoch) at which a timecode frame of `frame_rate` starts.
///
/// Why: the A/V record key starts both recorders on a frame boundary. The day of the timecode starts at UTC midnight.
pub(super) fn next_frame_boundary(samples: u64, frame_rate: &str) -> u64 {
    let day = 86400 * RATE_SAMPLES;
    let (day_start, samples_of_day) = (samples - samples % day, samples % day);
    let boundary = if drop_frame(frame_rate) {
        // Frame n of the day starts at n × 1001 / 30000 seconds (drop frame only skips labels, never frames).
        let frame = (samples_of_day * 30000).div_ceil(1001 * RATE_SAMPLES);
        (frame * 1001 * RATE_SAMPLES).div_ceil(30000)
    } else {
        let frame_length = RATE_SAMPLES / nominal(frame_rate);
        samples_of_day.div_ceil(frame_length) * frame_length
    };
    day_start + boundary.min(day)
}

// ── the clock ────────────────────────────────────────────────────────────────────────────────────────────────────────

/// Gives the UTC samples since the Unix epoch, from the MXL clock (TAI (International Atomic Time) − 37 seconds).
///
/// Why: each flow is indexed by this clock, so the recorded timecode and the heads of the flows count the same
/// seconds (user, 2026-12-06: "MXL should go towards this").
pub(super) fn wall() -> u64 {
    let nanoseconds = wbs_mxl::current_tai_nanoseconds() as u128 - (wbs_mxl::TAI_OFFSET_SECONDS * 1e9) as u128;
    (nanoseconds * RATE_SAMPLES as u128 / 1_000_000_000) as u64
}

/// Gives the zone offset of the timecode: always 0.
///
/// Why: the timecode is UTC (user, 2026-12-06: "a TC for UTC"). The day starts at UTC midnight.
pub(super) fn timecode_zone_offset(_unix_seconds: i64) -> i64 {
    0
}

/// Gives the seconds east of UTC on this machine at `unix_s` (daylight time included).
///
/// Why: only the file names and the day folders use it (user, 2026-12-06: "as much machine time as possible").
pub(super) fn local_zone_offset(unix_seconds: i64) -> i64 {
    #[cfg(unix)]
    unsafe {
        let time = unix_seconds as libc::time_t;
        let mut broken_down_time: libc::tm = std::mem::zeroed();
        if !libc::localtime_r(&time, &mut broken_down_time).is_null() {
            #[allow(clippy::unnecessary_cast)] // c_long is i32 on some targets.
            return broken_down_time.tm_gmtoff as i64;
        }
    }
    #[cfg(windows)]
    // SAFETY: gmtime_s / mktime read `time` and write only into `broken_down_time`.
    unsafe {
        let time = unix_seconds as libc::time_t;
        // Read the UTC fields back as local time: the difference is the offset of the zone (mktime applies daylight saving).
        let mut broken_down_time: libc::tm = std::mem::zeroed();
        if libc::gmtime_s(&mut broken_down_time, &time) == 0 {
            broken_down_time.tm_isdst = -1;
            let back = _mktime64(&mut broken_down_time);
            if back != -1 {
                return (time - back) as i64;
            }
        }
    }
    let _ = unix_seconds;
    0
}

/// The timecode rate of all recordings: TC UTC 100, at all rates that the TRANSPORT shows.
///
/// Why: the user asked for it (user, 2026-12-06: "everything recorded should be using this time code. the rest are
/// just there for convenience").
pub const RECORD_FRAME_RATE: &str = "100";

/// Gives the date (YYYY-MM-DD) of samples since the Unix epoch, moved by `offset_seconds` seconds. Why: the day folder and the file name.
pub(super) fn date_of(now: u64, offset_seconds: i64) -> String {
    let days = ((now / RATE_SAMPLES) as i64 + offset_seconds).div_euclid(86400);
    // Civil date from days (Howard Hinnant).
    let shifted_days = days + 719468;
    let era = shifted_days.div_euclid(146097);
    let day_of_era = shifted_days - era * 146097;
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36524 - day_of_era / 146096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 { month_index + 3 } else { month_index - 9 };
    let year = year_of_era + era * 400 + if month <= 2 { 1 } else { 0 };
    format!("{year:04}-{month:02}-{day:02}")
}

/// Gives the moment of samples since the Unix epoch as the clock of a zone shows it, with that zone: `2026-12-30T20:15:00-05:00`
/// (RFC 3339, the form of ISO (International Organization for Standardization) 8601 that the catalogue reads). `offset_seconds`: the
/// seconds east of UTC (Coordinated Universal Time). Why: the creation date of a take is a moment, and a day alone or a time with no
/// zone does not say which (WardBeckSystems/WBSps.ca-Site-building-tools#176).
pub(super) fn moment_of(now: u64, offset_seconds: i64) -> String {
    let second_of_day = ((now / RATE_SAMPLES) as i64 + offset_seconds).rem_euclid(86400);
    let (sign, minutes_east) = (if offset_seconds < 0 { '-' } else { '+' }, offset_seconds.abs() / 60);
    format!("{}T{:02}:{:02}:{:02}{sign}{:02}:{:02}", date_of(now, offset_seconds), second_of_day / 3600, second_of_day / 60 % 60, second_of_day % 60, minutes_east / 60, minutes_east % 60)
}


// ── the pace of the writer ───────────────────────────────────────────────────────────────────────────────────────────

/// What a pass of the writer did with the timecode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Follow {
    /// On time: the timecode runs on.
    On,
    /// The pass came late by this many samples beyond the one second it may catch up (a stalled thread): the backlog
    /// is dropped and the timecode joins the wall clock again.
    Late(u64),
    /// The wall clock jumped by this many samples against the steady clock in one pass (a real step): the timecode follows.
    Stepped(i64),
    /// The wall clock and the timecode drifted apart by this many samples, slowly (NTP (Network Time Protocol) slewing): the timecode follows.
    Slewed(i64),
}

/// The clocks of the writer loop: how many samples each pass makes and at what timecode they start.
///
/// Why (#39): a stall of the thread (a busy start-up) used to look like a clock step on every pass until the steady
/// clock caught up, a second at a time. A stall is now one `Late`; only a jump of the wall clock against the steady
/// clock over the same pass is a `Stepped`.
pub(super) struct Pace {
    /// The steady (monotonic) clock, in samples, accounted for so far.
    clock: u64,
    /// The wall timecode, in samples, of the next sample.
    timecode: u64,
    /// The steady and wall readings of the last pass.
    last: (u64, u64),
}

impl Pace {
    /// Starts at steady time `steady` and wall time `wall` (both in samples).
    pub(super) fn new(steady: u64, wall: u64) -> Self {
        Pace { clock: steady, timecode: wall, last: (steady, wall) }
    }

    /// One pass at steady time `steady` and wall time `wall`: the timecode of its first sample, the samples to make (at most
    /// one second) and what happened. None when no sample is owed yet.
    pub(super) fn pass(&mut self, steady: u64, wall: u64) -> Option<(u64, u64, Follow)> {
        let owed = steady.saturating_sub(self.clock);
        if owed == 0 {
            return None;
        }
        let sample_count = owed.min(RATE_SAMPLES);
        let behind = owed - sample_count;
        // The backlog beyond one second is never made: the steady clock is accounted up to now.
        self.clock = steady;
        let (steady_step, wall_step) = (steady as i64 - self.last.0 as i64, wall as i64 - self.last.1 as i64);
        self.last = (steady, wall);
        let limit = (RATE_SAMPLES / 50) as i64;
        let step = wall_step - steady_step;
        let drift = wall as i64 - (self.timecode + sample_count) as i64;
        let follow = if step.abs() > limit {
            Follow::Stepped(step)
        } else if behind > 0 {
            Follow::Late(behind)
        } else if drift.abs() > limit {
            Follow::Slewed(drift)
        } else {
            Follow::On
        };
        if follow != Follow::On {
            self.timecode = wall.saturating_sub(sample_count);
        }
        let start = self.timecode;
        self.timecode += sample_count;
        Some((start, sample_count, follow))
    }
}

#[cfg(windows)]
extern "C" {
    /// The mktime of the C runtime (UCRT and MSVCRT export it with this name; `mktime` itself is a header inline).
    fn _mktime64(tm: *mut libc::tm) -> libc::time_t;
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::FRAME_RATES;

    #[test]
    fn timecode_round_trips() {
        for frame_rate in FRAME_RATES {
            for timecode in ["00:00:00:00", "01:02:03:04", "10:10:00:00", "23:59:59:20"] {
                let timecode = if frame_rate == "29.97" { timecode.replacen(':', ";", 3).replacen(';', ":", 2) } else if frame_rate == "100" { timecode.replacen(':', ".", 3).replacen('.', ":", 2) } else { timecode.to_string() };
                let samples = timecode_parse(&timecode, frame_rate).unwrap();
                assert_eq!(timecode_label(samples, frame_rate), timecode, "{frame_rate} fps");
            }
        }
        assert!(timecode_parse("00:01:00:00", "29.97").is_err(), "drop frame skips :00 and :01");
        assert_eq!(timecode_label(600 * RATE_SAMPLES, "25"), "00:10:00:00");
    }

    #[test]
    fn the_next_frame_boundary_starts_a_frame() {
        for frame_rate in FRAME_RATES {
            for samples in [0, 1, 999_999, 86400 * RATE_SAMPLES * 3 + 123_456] {
                let boundary = next_frame_boundary(samples, frame_rate);
                assert!(boundary >= samples && boundary - samples <= RATE_SAMPLES / 23, "{frame_rate} {samples} {boundary}");
                let of_day = boundary % (86400 * RATE_SAMPLES);
                if of_day > 0 {
                    assert_ne!(timecode_label(of_day, frame_rate), timecode_label(of_day - 1, frame_rate), "{frame_rate}: a new label there");
                }
            }
        }
    }

    /// Runs passes each 5 milliseconds (240 samples) from `steady`, the wall clock `wall_ahead` samples ahead; tallies what happened.
    fn run(pace: &mut Pace, steady: &mut u64, wall_ahead: i64, passes: usize, got: &mut Vec<Follow>) {
        for _ in 0..passes {
            *steady += 240;
            let wall = (*steady as i64 + wall_ahead) as u64;
            if let Some((start, sample_count, follow)) = pace.pass(*steady, wall) {
                assert_eq!(start + sample_count, wall, "the timecode ends the pass on the wall clock");
                if follow != Follow::On { got.push(follow); }
            }
        }
    }

    #[test]
    fn a_stall_is_late_once_not_a_step() {
        let wall_ahead = 1_000_000 * RATE_SAMPLES as i64;
        let mut steady = 10 * RATE_SAMPLES;
        let mut pace = Pace::new(steady, (steady as i64 + wall_ahead) as u64);
        let mut got = Vec::new();
        run(&mut pace, &mut steady, wall_ahead, 100, &mut got);
        steady += 3 * RATE_SAMPLES; // the thread stalls 3 seconds
        run(&mut pace, &mut steady, wall_ahead, 400, &mut got);
        assert_eq!(got, vec![Follow::Late(3 * RATE_SAMPLES + 240 - RATE_SAMPLES)]);
    }

    #[test]
    fn a_wall_step_is_one_step() {
        let mut steady = 10 * RATE_SAMPLES;
        let mut pace = Pace::new(steady, steady);
        let mut got = Vec::new();
        run(&mut pace, &mut steady, 0, 100, &mut got);
        run(&mut pace, &mut steady, (RATE_SAMPLES / 2) as i64, 400, &mut got); // the wall clock jumps 500 milliseconds
        assert_eq!(got, vec![Follow::Stepped((RATE_SAMPLES / 2) as i64)]);
    }

    #[test]
    fn a_slew_is_never_a_step() {
        let mut steady = 10 * RATE_SAMPLES;
        let mut pace = Pace::new(steady, steady);
        let mut got = Vec::new();
        // 500 parts per million fast for 100 seconds: 50 milliseconds apart in all, never more than 20 milliseconds in one pass.
        for _ in 0..20_000 {
            steady += 240;
            let wall = steady + (steady - 10 * RATE_SAMPLES) / 2000;
            if let Some((_, _, follow)) = pace.pass(steady, wall) { if follow != Follow::On { got.push(follow); } }
        }
        assert!(!got.is_empty() && got.iter().all(|follow| matches!(follow, Follow::Slewed(_))), "{got:?}");
    }
}

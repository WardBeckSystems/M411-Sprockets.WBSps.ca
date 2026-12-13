// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The timecode and the clock of SPROCKETS: timecode labels, timecode parsing, the UTC clock from MXL, the local
//! zone offset and the date.
//!
//! Why a separate file: timecode is one job that has its own tests. lib.rs (status, POST), engine.rs (cuts, file
//! names) and store.rs (IN and OUT in sprockets.json) use it. lib.rs re-exports `tc_label`, `tc_parse` and `RECORD_FPS`.

use super::R;

// ── timecode ─────────────────────────────────────────────────────────────────────────────────────────────────────────

/// Gives the whole frames a second of a rate (29.97 counts 30).
fn nominal(fps: &str) -> u64 {
    match fps { "24" => 24, "25" => 25, "100" => 100, _ => 30 }
}
/// Tells if the rate uses drop frame (29.97 only).
fn drop_frame(fps: &str) -> bool {
    fps == "29.97"
}

/// Gives the timecode label of samples since midnight (29.97: drop frame, `;` before the frames; 100: `.`).
///
/// Why: the TRANSPORT, IN, OUT and the files show timecode.
pub fn tc_label(sod: u64, fps: &str) -> String {
    let n = nominal(fps);
    let (h, m, s, f) = if drop_frame(fps) {
        let mut fr = sod * 30000 / (1001 * R);
        let (d, md) = (fr / 17982, fr % 17982);
        fr += 18 * d + if md < 2 { 0 } else { 2 * ((md - 2) / 1798) };
        (fr / 108000, (fr / 1800) % 60, (fr / 30) % 60, fr % 30)
    } else {
        let fr = sod * n / R;
        (fr / (3600 * n), (fr / (60 * n)) % 60, (fr / n) % 60, fr % n)
    };
    format!("{:02}:{:02}:{:02}{}{:02}", h % 24, m, s, if drop_frame(fps) { ';' } else if n >= 100 { '.' } else { ':' }, f)
}

/// Reads "HH:MM:SS:FF" (with `:`, `;`, `.` or `,` between) and gives the samples since midnight at the start of that frame.
///
/// Why: IN and OUT come as text from the face and from sprockets.json.
pub fn tc_parse(s: &str, fps: &str) -> Result<u64, String> {
    let p: Vec<u64> = s.split([':', ';', '.', ',']).map(|x| x.trim().parse::<u64>()).collect::<Result<_, _>>().map_err(|_| format!("'{s}' is not HH:MM:SS:FF"))?;
    let [h, m, sec, f] = match p.as_slice() {
        [h, m, sec] => [*h, *m, *sec, 0],
        [h, m, sec, f] => [*h, *m, *sec, *f],
        _ => return Err(format!("'{s}' is not HH:MM:SS:FF")),
    };
    let n = nominal(fps);
    if h > 23 || m > 59 || sec > 59 || f >= n {
        return Err(format!("'{s}' is not a time of day at {fps} fps"));
    }
    if drop_frame(fps) {
        if sec == 0 && f < 2 && m % 10 != 0 {
            return Err(format!("{s}: drop frame skips frames 00 and 01 of that minute"));
        }
        let tm = 60 * h + m;
        let fr = 108000 * h + 1800 * m + 30 * sec + f - 2 * (tm - tm / 10);
        // The first sample of the frame (rounded up: the label of that sample is this frame).
        Ok((fr * 1001 * R).div_ceil(30000))
    } else {
        Ok(((3600 * h + 60 * m + sec) * n + f) * R / n)
    }
}

// ── the clock ────────────────────────────────────────────────────────────────────────────────────────────────────────

/// Gives the UTC samples since the Unix epoch, from the MXL clock (TAI − 37 s).
///
/// Why: each flow is indexed by this clock, so the recorded timecode and the heads of the flows count the same
/// seconds (user, 2026-12-06: "MXL should go towards this").
pub(super) fn wall() -> u64 {
    let ns = wbs_mxl::current_tai_ns() as u128 - (wbs_mxl::TAI_OFFSET_SEC * 1e9) as u128;
    (ns * R as u128 / 1_000_000_000) as u64
}

/// Gives the zone offset of the timecode: always 0.
///
/// Why: the timecode is UTC (user, 2026-12-06: "a TC for UTC"). The day starts at UTC midnight.
pub(super) fn gmtoff(_unix_s: i64) -> i64 {
    0
}

/// Gives the seconds east of UTC on this machine at `unix_s` (daylight time included).
///
/// Why: only the file names and the day folders use it (user, 2026-12-06: "as much machine time as possible").
pub(super) fn local_off(unix_s: i64) -> i64 {
    #[cfg(unix)]
    unsafe {
        let t = unix_s as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        if !libc::localtime_r(&t, &mut tm).is_null() {
            #[allow(clippy::unnecessary_cast)] // c_long is i32 on some targets.
            return tm.tm_gmtoff as i64;
        }
    }
    #[cfg(windows)]
    // SAFETY: gmtime_s / mktime read `t` and write only into `tm`.
    unsafe {
        let t = unix_s as libc::time_t;
        // Read the UTC fields back as local time: the difference is the offset of the zone (mktime applies daylight saving).
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::gmtime_s(&mut tm, &t) == 0 {
            tm.tm_isdst = -1;
            let back = _mktime64(&mut tm);
            if back != -1 {
                return (t - back) as i64;
            }
        }
    }
    let _ = unix_s;
    0
}

/// The timecode rate of all recordings: TC UTC 100, at all rates that the TRANSPORT shows.
///
/// Why: the user asked for it (user, 2026-12-06: "everything recorded should be using this time code. the rest are
/// just there for convenience").
pub const RECORD_FPS: &str = "100";

/// Gives the date (YYYY-MM-DD) of samples since the Unix epoch, moved by `off` seconds. Why: the day folder and the file name.
pub(super) fn date_of(now: u64, off: i64) -> String {
    let days = ((now / R) as i64 + off).div_euclid(86400);
    // Civil date from days (Howard Hinnant).
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}")
}


#[cfg(windows)]
extern "C" {
    /// The mktime of the C runtime (UCRT and MSVCRT export it with this name; `mktime` itself is a header inline).
    fn _mktime64(tm: *mut libc::tm) -> libc::time_t;
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::FPS;

    #[test]
    fn timecode_round_trips() {
        for fps in FPS {
            for tc in ["00:00:00:00", "01:02:03:04", "10:10:00:00", "23:59:59:20"] {
                let tc = if fps == "29.97" { tc.replacen(':', ";", 3).replacen(';', ":", 2) } else if fps == "100" { tc.replacen(':', ".", 3).replacen('.', ":", 2) } else { tc.to_string() };
                let s = tc_parse(&tc, fps).unwrap();
                assert_eq!(tc_label(s, fps), tc, "{fps} fps");
            }
        }
        assert!(tc_parse("00:01:00:00", "29.97").is_err(), "drop frame skips :00 and :01");
        assert_eq!(tc_label(600 * R, "25"), "00:10:00:00");
    }
}

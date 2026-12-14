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
    /// The wall clock and the timecode drifted apart by this many samples, slowly (NTP slewing): the timecode follows.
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
    t: u64,
    /// The steady and wall readings of the last pass.
    last: (u64, u64),
}

impl Pace {
    /// Starts at steady time `m` and wall time `w` (both in samples).
    pub(super) fn new(m: u64, w: u64) -> Self {
        Pace { clock: m, t: w, last: (m, w) }
    }

    /// One pass at steady time `m` and wall time `w`: the timecode of its first sample, the samples to make (at most
    /// one second) and what happened. None when no sample is owed yet.
    pub(super) fn pass(&mut self, m: u64, w: u64) -> Option<(u64, u64, Follow)> {
        let owed = m.saturating_sub(self.clock);
        if owed == 0 {
            return None;
        }
        let n = owed.min(R);
        let behind = owed - n;
        // The backlog beyond one second is never made: the steady clock is accounted up to now.
        self.clock = m;
        let (dm, dw) = (m as i64 - self.last.0 as i64, w as i64 - self.last.1 as i64);
        self.last = (m, w);
        let lim = (R / 50) as i64;
        let step = dw - dm;
        let drift = w as i64 - (self.t + n) as i64;
        let follow = if step.abs() > lim {
            Follow::Stepped(step)
        } else if behind > 0 {
            Follow::Late(behind)
        } else if drift.abs() > lim {
            Follow::Slewed(drift)
        } else {
            Follow::On
        };
        if follow != Follow::On {
            self.t = w.saturating_sub(n);
        }
        let start = self.t;
        self.t += n;
        Some((start, n, follow))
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

    /// Runs passes each 5 ms (240 samples) from `m`, the wall clock `off` samples ahead; tallies what happened.
    fn run(p: &mut Pace, m: &mut u64, off: i64, passes: usize, got: &mut Vec<Follow>) {
        for _ in 0..passes {
            *m += 240;
            let w = (*m as i64 + off) as u64;
            if let Some((start, n, f)) = p.pass(*m, w) {
                assert_eq!(start + n, w, "the timecode ends the pass on the wall clock");
                if f != Follow::On { got.push(f); }
            }
        }
    }

    #[test]
    fn a_stall_is_late_once_not_a_step() {
        let off = 1_000_000 * R as i64;
        let mut m = 10 * R;
        let mut p = Pace::new(m, (m as i64 + off) as u64);
        let mut got = Vec::new();
        run(&mut p, &mut m, off, 100, &mut got);
        m += 3 * R; // the thread stalls 3 s
        run(&mut p, &mut m, off, 400, &mut got);
        assert_eq!(got, vec![Follow::Late(3 * R + 240 - R)]);
    }

    #[test]
    fn a_wall_step_is_one_step() {
        let mut m = 10 * R;
        let mut p = Pace::new(m, m);
        let mut got = Vec::new();
        run(&mut p, &mut m, 0, 100, &mut got);
        run(&mut p, &mut m, (R / 2) as i64, 400, &mut got); // the wall clock jumps 500 ms
        assert_eq!(got, vec![Follow::Stepped((R / 2) as i64)]);
    }

    #[test]
    fn a_slew_is_never_a_step() {
        let mut m = 10 * R;
        let mut p = Pace::new(m, m);
        let mut got = Vec::new();
        // 500 ppm fast for 100 s: 50 ms apart in all, never more than 20 ms in one pass.
        for _ in 0..20_000 {
            m += 240;
            let w = m + (m - 10 * R) / 2000;
            if let Some((_, _, f)) = p.pass(m, w) { if f != Follow::On { got.push(f); } }
        }
        assert!(!got.is_empty() && got.iter().all(|f| matches!(f, Follow::Slewed(_))), "{got:?}");
    }
}

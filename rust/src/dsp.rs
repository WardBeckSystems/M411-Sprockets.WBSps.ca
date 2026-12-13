// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The audio filters of the M411: the SCRATCH filter and the three EQ trims (LO, HI, GAP).
//!
//! Why a separate file: the filters are signal processing with their own tests, apart from the state and the API.
//! engine.rs uses them on each track.

use super::RATE;

// ── the SCRATCH filter: third-order Butterworth low-pass at 5 kHz (a biquad, Q 1, and a one-pole) ──────────────────

/// The SCRATCH filter of one track. Why: the M411 data sheet gives −6 dB at 6 kHz and −20 dB at 10 kHz.
#[derive(Clone, Copy, Default)]
pub(super) struct Scratch {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
    p: f64,
    x1: f64,
    y1: f64,
}

impl Scratch {
    /// Gives the filter at 5 kHz, at RATE.
    pub(super) fn new() -> Self {
        let fc = 5000.0;
        let w = (std::f64::consts::PI * fc / RATE as f64).tan();
        // The biquad, Q = 1 (the complex pair of the third-order Butterworth).
        let (q, w2) = (1.0, w * w);
        let n = 1.0 / (1.0 + w / q + w2);
        let b0 = w2 * n;
        let mut s = Scratch { b: [b0, 2.0 * b0, b0], a: [2.0 * (w2 - 1.0) * n, (1.0 - w / q + w2) * n], ..Default::default() };
        // The one-pole (the real pole).
        s.p = (1.0 - w) / (1.0 + w);
        s
    }
    /// Filters one sample.
    pub(super) fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        // The one-pole, by the bilinear transform.
        let out = (1.0 - self.p) * 0.5 * (y + self.x1) + self.p * self.y1;
        self.x1 = y;
        self.y1 = out;
        out
    }
}

// ── the EQ trims: LO (shelf, 100 Hz: below 200 Hz), HI (shelf, 5 kHz: set at 4–6 kHz), GAP (a
// resonant peak, 0 … +5.5 dB, 20 → 10 kHz as the gain goes up: the head-gap loss) ───────────

/// One EQ trim: a biquad that is tuned again only when its gain changes. 0 dB lets the signal through unchanged.
#[derive(Clone, Copy, Default)]
pub(super) struct Biquad { b: [f64; 3], a: [f64; 2], z: [f64; 2], db: f64, set: bool }

/// The shape of an EQ trim: low shelf, high shelf or peak.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Shape { Low, High, Peak }

impl Biquad {
    /// Sets the coefficients from the RBJ cookbook (shelves at S = 1). It does nothing when `db` is the same as before.
    pub(super) fn tune(&mut self, shape: Shape, f: f64, q: f64, db: f64) {
        if self.set && self.db == db { return; }
        (self.set, self.db) = (true, db);
        let a = 10f64.powf(db / 40.0);
        let w = std::f64::consts::TAU * f / RATE as f64;
        let (cw, sw) = (w.cos(), w.sin());
        let (b0, b1, b2, a0, a1, a2) = match shape {
            Shape::Peak => { let al = sw / (2.0 * q); (1.0 + al * a, -2.0 * cw, 1.0 - al * a, 1.0 + al / a, -2.0 * cw, 1.0 - al / a) }
            Shape::Low | Shape::High => {
                let al = sw / 2.0 * std::f64::consts::SQRT_2;
                let k = 2.0 * a.sqrt() * al;
                let s = if shape == Shape::Low { 1.0 } else { -1.0 };
                (a * ((a + 1.0) - s * (a - 1.0) * cw + k), s * 2.0 * a * ((a - 1.0) - s * (a + 1.0) * cw), a * ((a + 1.0) - s * (a - 1.0) * cw - k),
                 (a + 1.0) + s * (a - 1.0) * cw + k, -s * 2.0 * ((a - 1.0) + s * (a + 1.0) * cw), (a + 1.0) + s * (a - 1.0) * cw - k)
            }
        };
        self.b = [b0 / a0, b1 / a0, b2 / a0];
        self.a = [a1 / a0, a2 / a0];
    }
    /// Filters one sample.
    pub(super) fn run(&mut self, x: f64) -> f64 {
        if self.db == 0.0 { return x; }
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scratch_filter_matches_the_data_sheet() {
        let gain = |hz: f64| {
            let mut f = Scratch::new();
            let mut pk = 0.0f64;
            for i in 0..RATE as usize {
                let y = f.run((std::f64::consts::TAU * hz * i as f64 / RATE as f64).sin());
                if i > RATE as usize / 2 { pk = pk.max(y.abs()); }
            }
            20.0 * pk.log10()
        };
        assert!(gain(1000.0) > -0.5);
        assert!((gain(6000.0) + 6.0).abs() < 1.0, "−6 dB at 6 kHz: {}", gain(6000.0));
        assert!(gain(10000.0) < -17.0, "about −20 dB at 10 kHz: {}", gain(10000.0));
    }

    #[test]
    fn eq_trims_shape() {
        let gain = |shape: Shape, f0: f64, q: f64, db: f64, hz: f64| {
            let mut b = Biquad::default();
            b.tune(shape, f0, q, db);
            let mut pk = 0.0f64;
            for i in 0..RATE as usize {
                let y = b.run((std::f64::consts::TAU * hz * i as f64 / RATE as f64).sin());
                if i > RATE as usize / 2 { pk = pk.max(y.abs()); }
            }
            20.0 * pk.log10()
        };
        assert!((gain(Shape::Low, 100.0, 0.7, 6.0, 30.0) - 6.0).abs() < 0.6);
        assert!(gain(Shape::Low, 100.0, 0.7, 6.0, 5000.0).abs() < 0.3);
        assert!((gain(Shape::High, 8000.0, 0.7, -6.0, 18000.0) + 6.0).abs() < 1.0);
        assert!((gain(Shape::Peak, 12000.0, 1.4, 6.0, 12000.0) - 6.0).abs() < 0.3);
    }
}

// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The audio filters of the M411: the SCRATCH filter and the three equaliser trims (`LO`, `HI`, GAP).
//!
//! Why a separate file: the filters are signal processing with their own tests, apart from the state and the API (Application Programming Interface).
//! engine.rs uses them on each track.

use super::RATE;

// ── the SCRATCH filter: third-order Butterworth low-pass at 5 kHz (a biquad, Q 1, and a one-pole) ──────────────────

/// The SCRATCH filter of one track. Why: the M411 data sheet gives −6 decibels at 6 kHz and −20 decibels at 10 kHz.
#[derive(Clone, Copy, Default)]
pub(super) struct Scratch {
    numerator: [f64; 3],
    denominator: [f64; 2],
    state: [f64; 2],
    pole: f64,
    previous_input: f64,
    previous_output: f64,
}

impl Scratch {
    /// Gives the filter at 5 kHz, at RATE.
    pub(super) fn new() -> Self {
        let cutoff = 5000.0;
        let warped = (std::f64::consts::PI * cutoff / RATE as f64).tan();
        // The biquad, Q = 1 (the complex pair of the third-order Butterworth).
        let (quality, warped_squared) = (1.0, warped * warped);
        let normaliser = 1.0 / (1.0 + warped / quality + warped_squared);
        let numerator_0 = warped_squared * normaliser;
        let mut scratch = Scratch { numerator: [numerator_0, 2.0 * numerator_0, numerator_0], denominator: [2.0 * (warped_squared - 1.0) * normaliser, (1.0 - warped / quality + warped_squared) * normaliser], ..Default::default() };
        // The one-pole (the real pole).
        scratch.pole = (1.0 - warped) / (1.0 + warped);
        scratch
    }
    /// Filters one sample.
    pub(super) fn run(&mut self, input: f64) -> f64 {
        let biquad_output = self.numerator[0] * input + self.state[0];
        self.state[0] = self.numerator[1] * input - self.denominator[0] * biquad_output + self.state[1];
        self.state[1] = self.numerator[2] * input - self.denominator[1] * biquad_output;
        // The one-pole, by the bilinear transform.
        let out = (1.0 - self.pole) * 0.5 * (biquad_output + self.previous_input) + self.pole * self.previous_output;
        self.previous_input = biquad_output;
        self.previous_output = out;
        out
    }
}

// ── the equaliser trims: `LO` (shelf, 100 hertz: below 200 hertz), `HI` (shelf, 5 kHz: set at 4–6 kHz), GAP (a
// resonant peak, 0 … +5.5 decibels, 20 → 10 kHz as the gain goes up: the head-gap loss) ───────────

/// One equaliser trim: a biquad that is tuned again only when its gain changes. 0 decibels lets the signal through unchanged.
#[derive(Clone, Copy, Default)]
pub(super) struct Biquad { numerator: [f64; 3], denominator: [f64; 2], state: [f64; 2], decibels: f64, set: bool }

/// The shape of an equaliser trim: low shelf, high shelf or peak.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Shape { Low, High, Peak }

impl Biquad {
    /// Sets the coefficients from the RBJ (Robert Bristow-Johnson) cookbook (shelves at S = 1). It does nothing when `decibels` is the same as before.
    pub(super) fn tune(&mut self, shape: Shape, frequency: f64, quality: f64, decibels: f64) {
        if self.set && self.decibels == decibels { return; }
        (self.set, self.decibels) = (true, decibels);
        let amplitude = 10f64.powf(decibels / 40.0);
        let angular_frequency = std::f64::consts::TAU * frequency / RATE as f64;
        let (cosine, sine) = (angular_frequency.cos(), angular_frequency.sin());
        let (numerator_0, numerator_1, numerator_2, denominator_0, denominator_1, denominator_2) = match shape {
            Shape::Peak => { let alpha = sine / (2.0 * quality); (1.0 + alpha * amplitude, -2.0 * cosine, 1.0 - alpha * amplitude, 1.0 + alpha / amplitude, -2.0 * cosine, 1.0 - alpha / amplitude) }
            Shape::Low | Shape::High => {
                let alpha = sine / 2.0 * std::f64::consts::SQRT_2;
                let shelf_term = 2.0 * amplitude.sqrt() * alpha;
                let shelf_sign = if shape == Shape::Low { 1.0 } else { -1.0 };
                (amplitude * ((amplitude + 1.0) - shelf_sign * (amplitude - 1.0) * cosine + shelf_term), shelf_sign * 2.0 * amplitude * ((amplitude - 1.0) - shelf_sign * (amplitude + 1.0) * cosine), amplitude * ((amplitude + 1.0) - shelf_sign * (amplitude - 1.0) * cosine - shelf_term),
                 (amplitude + 1.0) + shelf_sign * (amplitude - 1.0) * cosine + shelf_term, -shelf_sign * 2.0 * ((amplitude - 1.0) + shelf_sign * (amplitude + 1.0) * cosine), (amplitude + 1.0) + shelf_sign * (amplitude - 1.0) * cosine - shelf_term)
            }
        };
        self.numerator = [numerator_0 / denominator_0, numerator_1 / denominator_0, numerator_2 / denominator_0];
        self.denominator = [denominator_1 / denominator_0, denominator_2 / denominator_0];
    }
    /// Filters one sample.
    pub(super) fn run(&mut self, input: f64) -> f64 {
        if self.decibels == 0.0 { return input; }
        let output = self.numerator[0] * input + self.state[0];
        self.state[0] = self.numerator[1] * input - self.denominator[0] * output + self.state[1];
        self.state[1] = self.numerator[2] * input - self.denominator[1] * output;
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scratch_filter_matches_the_data_sheet() {
        let gain = |frequency: f64| {
            let mut filter = Scratch::new();
            let mut peak = 0.0f64;
            for sample_index in 0..RATE as usize {
                let output = filter.run((std::f64::consts::TAU * frequency * sample_index as f64 / RATE as f64).sin());
                if sample_index > RATE as usize / 2 { peak = peak.max(output.abs()); }
            }
            20.0 * peak.log10()
        };
        assert!(gain(1000.0) > -0.5);
        assert!((gain(6000.0) + 6.0).abs() < 1.0, "−6 dB at 6 kHz: {}", gain(6000.0));
        assert!(gain(10000.0) < -17.0, "about −20 dB at 10 kHz: {}", gain(10000.0));
    }

    #[test]
    fn equaliser_trims_shape() {
        let gain = |shape: Shape, centre: f64, quality: f64, decibels: f64, frequency: f64| {
            let mut biquad = Biquad::default();
            biquad.tune(shape, centre, quality, decibels);
            let mut peak = 0.0f64;
            for sample_index in 0..RATE as usize {
                let output = biquad.run((std::f64::consts::TAU * frequency * sample_index as f64 / RATE as f64).sin());
                if sample_index > RATE as usize / 2 { peak = peak.max(output.abs()); }
            }
            20.0 * peak.log10()
        };
        assert!((gain(Shape::Low, 100.0, 0.7, 6.0, 30.0) - 6.0).abs() < 0.6);
        assert!(gain(Shape::Low, 100.0, 0.7, 6.0, 5000.0).abs() < 0.3);
        assert!((gain(Shape::High, 8000.0, 0.7, -6.0, 18000.0) + 6.0).abs() < 1.0);
        assert!((gain(Shape::Peak, 12000.0, 1.4, 6.0, 12000.0) - 6.0).abs() < 0.3);
    }
}

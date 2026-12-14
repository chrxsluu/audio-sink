use crate::settings::CompressorTuning;

const KNEE_DB: f32 = 6.0;
const ATTACK_S: f32 = 0.005;
const RELEASE_S: f32 = 0.5;
const FLOOR_DB: f32 = -120.0;
const LIMITER_KNEE: f32 = 0.9;

pub struct Compressor {
    threshold_db: f32,
    ratio: f32,
    makeup_db: f32,
    attack: f32,
    release: f32,
    smoothed_db: f32,
}

impl Compressor {
    pub fn new(rate: u32, tuning: CompressorTuning) -> Compressor {
        let threshold_db = tuning.threshold_db.unwrap_or(-24.0).clamp(-60.0, 0.0);
        let ratio = tuning.ratio.unwrap_or(3.0).max(1.0);
        let release_s = tuning.release_ms.map_or(RELEASE_S, |ms| ms.max(1.0) / 1000.0);
        let coefficient = |tau: f32| (-1.0 / (tau * rate as f32)).exp();
        Compressor {
            threshold_db,
            ratio,
            makeup_db: -(threshold_db - threshold_db / ratio) / 2.0,
            attack: coefficient(ATTACK_S),
            release: coefficient(release_s),
            smoothed_db: 0.0,
        }
    }

    pub fn process(&mut self, stereo: &mut [f32]) {
        for frame in stereo.chunks_exact_mut(2) {
            let level = frame[0].abs().max(frame[1].abs());
            let x = (20.0 * level.log10()).max(FLOOR_DB).min(0.0);
            let target = self.gain_db(x);
            let coefficient = if target < self.smoothed_db { self.attack } else { self.release };
            self.smoothed_db = coefficient * self.smoothed_db + (1.0 - coefficient) * target;
            let gain = 10f32.powf((self.smoothed_db + self.makeup_db) / 20.0);
            for s in frame {
                *s = soft_limit(*s * gain);
            }
        }
    }

    fn gain_db(&self, x: f32) -> f32 {
        let over = x - self.threshold_db;
        let y = if over < -KNEE_DB / 2.0 {
            x
        } else if over <= KNEE_DB / 2.0 {
            x + (1.0 / self.ratio - 1.0) * (over + KNEE_DB / 2.0).powi(2) / (2.0 * KNEE_DB)
        } else {
            self.threshold_db + over / self.ratio
        };
        y - x
    }
}

fn soft_limit(s: f32) -> f32 {
    let magnitude = s.abs();
    if s.is_nan() {
        0.0
    } else if magnitude <= LIMITER_KNEE {
        s
    } else {
        let room = 1.0 - LIMITER_KNEE;
        s.signum() * (LIMITER_KNEE + room * ((magnitude - LIMITER_KNEE) / room).tanh())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const RATE: u32 = 48_000;

    fn tone(rate: u32, frames: usize, left_amp: f32, right_amp: f32) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| {
                let s = (std::f32::consts::TAU * 1000.0 * i as f32 / rate as f32).sin();
                [s * left_amp, s * right_amp]
            })
            .collect()
    }

    fn db(amp: f32) -> f32 {
        10f32.powf(amp / 20.0)
    }

    fn peak_db(samples: &[f32], channel: usize) -> f32 {
        let peak = samples.iter().skip(channel).step_by(2).fold(0f32, |m, s| m.max(s.abs()));
        20.0 * peak.log10()
    }

    fn run(tuning: CompressorTuning, input: &mut Vec<f32>) {
        Compressor::new(RATE, tuning).process(input);
    }

    fn tail(samples: &[f32], seconds: f32) -> &[f32] {
        &samples[samples.len() - (seconds * RATE as f32) as usize * 2..]
    }

    #[test]
    fn quiet_dialogue_comes_up_by_the_makeup_gain() {
        let mut x = tone(RATE, RATE as usize, db(-40.0), db(-40.0));
        run(CompressorTuning::default(), &mut x);
        assert!((peak_db(tail(&x, 0.5), 0) + 32.0).abs() <= 1.0);
    }

    #[test]
    fn narrows_the_gap_between_quiet_and_loud() {
        let mut quiet = tone(RATE, RATE as usize, db(-40.0), db(-40.0));
        let mut loud = tone(RATE, RATE as usize, db(-6.0), db(-6.0));
        run(CompressorTuning::default(), &mut quiet);
        run(CompressorTuning::default(), &mut loud);
        let gap = peak_db(tail(&loud, 0.5), 0) - peak_db(tail(&quiet, 0.5), 0);
        assert!(gap <= 24.0, "gap {gap}");
    }

    #[test]
    fn both_channels_get_the_same_gain() {
        let mut x = tone(RATE, RATE as usize, db(-6.0), db(-30.0));
        run(CompressorTuning::default(), &mut x);
        let t = tail(&x, 0.5);
        assert!((peak_db(t, 0) - peak_db(t, 1) - 24.0).abs() <= 0.1);
    }

    #[test]
    fn recovers_after_a_loud_burst() {
        let mut x = tone(RATE, RATE as usize / 2, db(-6.0), db(-6.0));
        x.extend(tone(RATE, RATE as usize * 2, db(-40.0), db(-40.0)));
        run(CompressorTuning::default(), &mut x);
        assert!((peak_db(tail(&x, 0.2), 0) + 32.0).abs() <= 1.0);
    }

    fn release_probe(tuning: CompressorTuning) -> f32 {
        let mut x = tone(RATE, RATE as usize / 2, db(-6.0), db(-6.0));
        x.extend(tone(RATE, RATE as usize * 3 / 10, db(-40.0), db(-40.0)));
        run(tuning, &mut x);
        peak_db(tail(&x, 0.1), 0)
    }

    #[test]
    fn release_ms_from_settings_is_used() {
        let fast = release_probe(CompressorTuning { release_ms: Some(50.0), ..Default::default() });
        assert!((fast + 32.0).abs() <= 1.0, "fast {fast}");
        let default = release_probe(CompressorTuning::default());
        assert!(default < -33.0, "default {default}");
    }

    #[test]
    fn a_sudden_hit_after_silence_never_clips() {
        let mut x = vec![0.0; RATE as usize];
        x.extend(tone(RATE, RATE as usize / 2, 1.0, 1.0));
        run(CompressorTuning::default(), &mut x);
        assert!(x.iter().all(|s| s.abs() <= 1.0));
    }

    #[test]
    fn threshold_from_settings_is_used() {
        let tuning = CompressorTuning { threshold_db: Some(-10.0), ..Default::default() };
        let mut x = tone(RATE, RATE as usize, db(-40.0), db(-40.0));
        run(tuning, &mut x);
        assert!((peak_db(tail(&x, 0.5), 0) + 36.7).abs() <= 1.0);
    }

    #[test]
    fn a_ratio_below_one_leaves_the_signal_untouched() {
        let tuning = CompressorTuning { ratio: Some(0.0), ..Default::default() };
        let mut x = tone(RATE, RATE as usize, db(-6.0), db(-6.0));
        run(tuning, &mut x);
        assert!((peak_db(tail(&x, 0.5), 0) + 6.0).abs() <= 0.5);
    }

    #[test]
    fn an_infinite_sample_does_not_silence_what_follows() {
        let mut x = vec![f32::INFINITY, f32::INFINITY];
        x.extend(tone(RATE, RATE as usize, db(-40.0), db(-40.0)));
        run(CompressorTuning::default(), &mut x);
        assert!((peak_db(tail(&x, 0.5), 0) + 32.0).abs() <= 1.0);
    }

    #[test]
    fn a_nan_sample_comes_out_silent() {
        let mut x = vec![f32::NAN, f32::NAN];
        x.extend(tone(RATE, RATE as usize, db(-40.0), db(-40.0)));
        run(CompressorTuning::default(), &mut x);
        assert!(x.iter().all(|s| s.is_finite()));
    }

    #[test]
    fn threshold_from_settings_is_kept_between_minus_60_and_0_db() {
        let mut low = tone(RATE, RATE as usize, db(-40.0), db(-40.0));
        run(CompressorTuning { threshold_db: Some(-100.0), ..Default::default() }, &mut low);
        assert!((peak_db(tail(&low, 0.5), 0) + 33.3).abs() <= 1.0);
        let mut high = tone(RATE, RATE as usize, db(-6.0), db(-6.0));
        run(CompressorTuning { threshold_db: Some(10.0), ..Default::default() }, &mut high);
        assert!((peak_db(tail(&high, 0.5), 0) + 6.0).abs() <= 0.5);
    }
}

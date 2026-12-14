use crate::compressor::Compressor;
use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Adjustable, Async, FixedAsync, Resampler, SincInterpolationParameters, WindowFunction};
use std::collections::VecDeque;

const CHUNK: usize = 63;
const SINC_LEN: usize = 64;
const MAX_NUDGE: f64 = 0.005;
const KP: f64 = 0.01;
const KI: f64 = 0.00001;

const QUEUE_MARGIN_MS: usize = 1;
const HALF_PACKET_MARGIN_MS: usize = 3;
const BUFFER_MARGIN_MS: usize = 2;

pub fn target_frames(capture_frames: usize, render_frames: usize, rate: u32) -> usize {
    let ms = |n: usize| rate as usize * n / 1000;
    (render_frames.max(capture_frames.saturating_sub(render_frames)) + ms(QUEUE_MARGIN_MS)).max(capture_frames / 2 + ms(HALF_PACKET_MARGIN_MS))
}

pub fn buffer_frames(render_frames: usize, rate: u32) -> usize {
    render_frames + rate as usize * BUFFER_MARGIN_MS / 1000
}

pub struct Pipe {
    in_channels: usize,
    out_channels: usize,
    target: usize,
    ratio: f64,
    resampler: Async<f32>,
    pending: Vec<f32>,
    scratch: Vec<f32>,
    queue: VecDeque<f32>,
    smoothed: f64,
    integral: f64,
    primed: bool,
    underruns: u32,
    peak: f32,
    compressor: Option<Compressor>,
}

impl Pipe {
    pub fn new(in_rate: u32, in_channels: u16, out_rate: u32, out_channels: u16, target_frames: usize) -> Pipe {
        let ratio = out_rate as f64 / in_rate as f64;
        let resampler = Async::<f32>::new_sinc(ratio, 1.0 + 2.0 * MAX_NUDGE, &SincInterpolationParameters::new(SINC_LEN, WindowFunction::BlackmanHarris2), CHUNK, 2, FixedAsync::Input)
            .expect("valid resampler parameters");
        let scratch = vec![0.0; resampler.output_frames_max() * 2];
        Pipe {
            in_channels: in_channels.max(1) as usize,
            out_channels: out_channels.max(1) as usize,
            target: target_frames.max(1),
            ratio,
            resampler,
            pending: Vec::new(),
            scratch,
            queue: VecDeque::new(),
            smoothed: target_frames as f64,
            integral: 0.0,
            primed: false,
            underruns: 0,
            peak: 0.0,
            compressor: None,
        }
    }

    pub fn set_compressor(&mut self, compressor: Option<Compressor>) {
        self.compressor = compressor;
    }

    pub fn push(&mut self, interleaved: &[f32]) {
        for frame in interleaved.chunks_exact(self.in_channels) {
            let (l, r) = if self.in_channels == 1 { (frame[0], frame[0]) } else { (frame[0], frame[1]) };
            self.peak = self.peak.max(l.abs()).max(r.abs());
            self.pending.extend([l, r]);
        }
        let mut used = 0;
        while (self.pending.len() - used) / 2 >= self.resampler.input_frames_next() {
            let need = self.resampler.input_frames_next();
            let input = InterleavedSlice::new(&self.pending[used..used + need * 2], 2, need).expect("input size");
            let out_frames = self.scratch.len() / 2;
            let mut output = InterleavedSlice::new_mut(&mut self.scratch, 2, out_frames).expect("output size");
            let Ok((read, written)) = self.resampler.process_into_buffer(&input, &mut output, None) else { break };
            used += read * 2;
            let produced = &mut self.scratch[..written * 2];
            if let Some(compressor) = &mut self.compressor {
                compressor.process(produced);
            }
            self.queue.extend(&*produced);
        }
        self.pending.drain(..used);
        if self.queued_frames() > 4 * self.target {
            let excess = (self.queued_frames() - self.target) * 2;
            self.queue.drain(..excess);
            self.integral = 0.0;
        }
    }

    fn correct_drift(&mut self) {
        if !self.primed {
            return;
        }
        self.smoothed = 0.98 * self.smoothed + 0.02 * self.queued_frames() as f64;
        let error = (self.smoothed - self.target as f64) / self.target as f64;
        self.integral = (self.integral + error).clamp(-MAX_NUDGE / KI, MAX_NUDGE / KI);
        let nudge = (KP * error + KI * self.integral).clamp(-MAX_NUDGE, MAX_NUDGE);
        let _ = self.resampler.set_resample_ratio_relative(1.0 - nudge, true);
    }

    pub fn pull(&mut self, out: &mut [f32]) {
        let need = out.len() / self.out_channels;
        if !self.primed {
            if self.queued_frames() < self.target + need {
                out.fill(0.0);
                return;
            }
            self.primed = true;
            self.smoothed = self.queued_frames() as f64;
            self.integral = 0.0;
        }
        if self.queued_frames() < need {
            self.primed = false;
            self.underruns += 1;
        }
        for frame in out.chunks_exact_mut(self.out_channels) {
            let (l, r) = if self.queue.len() >= 2 {
                (self.queue.pop_front().unwrap_or(0.0), self.queue.pop_front().unwrap_or(0.0))
            } else {
                (0.0, 0.0)
            };
            frame.fill(0.0);
            if self.out_channels == 1 {
                frame[0] = (l + r) / 2.0;
            } else {
                frame[0] = l;
                frame[1] = r;
            }
        }
        self.correct_drift();
    }

    pub fn resampler_delay_frames(&self) -> f64 {
        self.resampler.output_delay() as f64 + (self.pending.len() / 2) as f64 * self.ratio
    }

    pub fn take_peak(&mut self) -> f32 {
        std::mem::take(&mut self.peak)
    }

    pub fn underruns(&self) -> u32 {
        self.underruns
    }

    pub fn queued_frames(&self) -> usize {
        self.queue.len() / 2
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::CompressorTuning;

    fn tone(rate: u32, channels: u16, frames: usize, start: usize, hz: f32) -> Vec<f32> {
        (start..start + frames)
            .flat_map(|i| {
                let v = 0.5 * (2.0 * std::f32::consts::PI * hz * i as f32 / rate as f32).sin();
                std::iter::repeat_n(v, channels as usize)
            })
            .collect()
    }

    fn run(pipe: &mut Pipe, in_rate: u32, in_ch: u16, in_chunk: usize, out_ch: u16, out_chunk: usize, seconds: f32, hz: f32) -> Vec<f32> {
        let mut out = vec![];
        let (mut fed, mut t_in, mut t_out) = (0usize, 0f64, 0f64);
        let out_rate = 48_000f64;
        let total = (seconds as f64 * out_rate) as usize / out_chunk;
        for _ in 0..total {
            t_out += out_chunk as f64 / out_rate;
            while t_in < t_out {
                pipe.push(&tone(in_rate, in_ch, in_chunk, fed, hz));
                fed += in_chunk;
                t_in += in_chunk as f64 / in_rate as f64;
            }
            let mut buf = vec![0.0; out_chunk * out_ch as usize];
            pipe.pull(&mut buf);
            out.extend(buf);
        }
        out
    }

    fn crossings(samples: &[f32], channels: usize) -> usize {
        let left: Vec<f32> = samples.iter().step_by(channels).copied().collect();
        left.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count()
    }

    #[test]
    fn same_rate_preserves_a_tone() {
        let mut p = Pipe::new(48_000, 2, 48_000, 2, 256);
        let out = run(&mut p, 48_000, 2, 128, 2, 128, 2.0, 440.0);
        let second = &out[out.len() / 2..];
        let c = crossings(second, 2) as f32;
        assert!((c - 440.0).abs() < 440.0 * 0.01, "{c}");
        let peak = second.iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!((peak - 0.5).abs() < 0.05, "{peak}");
    }

    #[test]
    fn mono_input_fills_both_channels() {
        let mut p = Pipe::new(48_000, 1, 48_000, 2, 256);
        let out = run(&mut p, 48_000, 1, 128, 2, 128, 1.0, 440.0);
        let tail = &out[out.len() / 2..];
        assert!(tail.chunks(2).all(|f| (f[0] - f[1]).abs() < 1e-6));
        assert!(tail.iter().any(|v| v.abs() > 0.4));
    }

    #[test]
    fn rate_conversion_keeps_the_treble() {
        let mut p = Pipe::new(44_100, 2, 48_000, 2, 480);
        let out = run(&mut p, 44_100, 2, 441, 2, 480, 3.0, 15_000.0);
        let tail = &out[out.len() / 2..];
        let rms = (tail.iter().map(|v| v * v).sum::<f32>() / tail.len() as f32).sqrt();
        let db = 20.0 * (rms / (0.5 / 2f32.sqrt())).log10();
        assert!(db.abs() < 0.5, "{db:.2} dB at 15 kHz");
    }

    #[test]
    fn a_mono_device_hears_both_channels() {
        let mut p = Pipe::new(48_000, 2, 48_000, 1, 256);
        let right_only: Vec<f32> = tone(48_000, 2, 48_000, 0, 440.0).chunks(2).flat_map(|f| [0.0, f[1]]).collect();
        let mut out = vec![];
        for chunk in right_only.chunks(256) {
            p.push(chunk);
            let mut buf = vec![0.0; 128];
            p.pull(&mut buf);
            out.extend(buf);
        }
        let peak = out[out.len() / 2..].iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!((peak - 0.25).abs() < 0.03, "{peak}");
    }

    #[test]
    fn extra_output_channels_are_silent() {
        let mut p = Pipe::new(48_000, 2, 48_000, 6, 256);
        let out = run(&mut p, 48_000, 2, 128, 6, 128, 1.0, 440.0);
        let tail = &out[out.len() / 2..];
        assert!(tail.chunks(6).all(|f| f[2..].iter().all(|v| *v == 0.0)));
        assert!(tail.chunks(6).any(|f| f[0].abs() > 0.4));
    }

    #[test]
    fn resampling_keeps_pitch() {
        let mut p = Pipe::new(44_100, 2, 48_000, 2, 256);
        let out = run(&mut p, 44_100, 2, 441, 2, 480, 3.0, 440.0);
        let last_second = &out[out.len() * 2 / 3..];
        let c = crossings(last_second, 2) as f32;
        assert!((c - 440.0).abs() < 440.0 * 0.01, "{c}");
    }

    #[test]
    fn queue_settles_near_target_under_drift() {
        let target = 256;
        let mut p = Pipe::new(48_000, 2, 48_000, 2, target);
        let (mut fed, mut t_in, mut t_out) = (0usize, 0f64, 0f64);
        let mut levels = vec![];
        for step in 0..(30 * 48_000 / 128) {
            t_out += 128.0 / 47_904.0;
            while t_in < t_out {
                p.push(&tone(48_000, 2, 128, fed, 440.0));
                fed += 128;
                t_in += 128.0 / 48_000.0;
            }
            let mut buf = vec![0.0; 256];
            p.pull(&mut buf);
            if step > 5 * 48_000 / 128 {
                assert!(buf.iter().any(|v| *v != 0.0), "underrun at step {step}");
                levels.push(p.queued_frames() as f64);
            }
        }
        let mean = levels.iter().sum::<f64>() / levels.len() as f64;
        assert!((mean - target as f64).abs() < target as f64 / 2.0, "{mean}");
        assert!(levels.iter().all(|q| *q < 2.0 * target as f64), "queue grew");
    }

    fn simulate(in_rate: u32, packet: usize, out_rate: u32, period: usize, drift: f64) -> (u32, u32) {
        let target = target_frames(packet * out_rate as usize / in_rate as usize, period, out_rate);
        let ahead = buffer_frames(period, out_rate);
        let (packet_s, period_s) = (packet as f64 / f64::from(in_rate) * drift, period as f64 / f64::from(out_rate));
        let (mut dropouts, mut empties) = (0, 0);
        for seed0 in [1u32, 42, 99_999] {
            let mut p = Pipe::new(in_rate, 2, out_rate, 2, target);
            let (mut seed, mut fed) = (seed0, 0usize);
            let mut jitter = |max: f64| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                f64::from(seed >> 16 & 0x3ff) / 1023.0 * max
            };
            let (mut next_capture, mut next_render) = (jitter(0.001), period_s + jitter(0.0005));
            let (mut padding, mut last, mut ticks, mut rendered) = (0f64, 0f64, 1usize, 0usize);
            let mut buf = vec![0.0; ahead * 2];
            let (mut warm, mut base, mut starved) = (false, 0, 0u32);
            while last < 60.0 {
                let capture = next_capture <= next_render;
                let now = if capture { next_capture } else { next_render };
                while ticks as f64 * period_s <= now {
                    padding -= period as f64;
                    ticks += 1;
                }
                if padding < 0.0 && warm {
                    starved += 1;
                }
                padding = padding.max(0.0);
                last = now;
                if capture {
                    p.push(&tone(in_rate, 2, packet, fed, 440.0));
                    fed += packet;
                    next_capture = (fed / packet) as f64 * packet_s + jitter(0.001);
                } else {
                    rendered += 1;
                    next_render = (rendered + 1) as f64 * period_s + jitter(0.0005);
                }
                let fill = ahead.saturating_sub(padding as usize);
                if fill > 0 {
                    p.pull(&mut buf[..fill * 2]);
                }
                padding += fill as f64;
                if now > 1.0 && !warm {
                    warm = true;
                    base = p.underruns();
                }
            }
            dropouts += p.underruns() - base;
            empties += starved;
        }
        (dropouts, empties)
    }

    #[test]
    fn defaults_match_the_sizes_tested_on_hardware() {
        assert_eq!((target_frames(480, 336, 48_000), buffer_frames(336, 48_000)), (384, 432));
        assert_eq!((target_frames(441, 309, 44_100), buffer_frames(309, 44_100)), (353, 397));
    }

    #[test]
    fn bluetooth_packets_into_a_44k_device_play_without_dropouts() {
        assert_eq!(simulate(44_100, 441, 44_100, 309, 1.0005), (0, 0));
    }

    #[test]
    fn bluetooth_packets_into_a_48k_device_play_without_dropouts() {
        assert_eq!(simulate(44_100, 441, 48_000, 336, 1.0005), (0, 0));
    }

    #[test]
    fn a_short_output_period_covers_the_gap_between_packets() {
        assert_eq!(simulate(48_000, 480, 48_000, 144, 0.9995), (0, 0));
    }

    #[test]
    fn an_output_period_near_half_a_packet_plays_without_dropouts() {
        assert_eq!(simulate(44_100, 441, 48_000, 220, 1.0005), (0, 0));
        assert_eq!(simulate(48_000, 480, 48_000, 220, 1.0005), (0, 0));
    }

    #[test]
    fn a_long_output_period_plays_without_dropouts() {
        assert_eq!(simulate(44_100, 441, 48_000, 480, 1.0005), (0, 0));
    }

    #[test]
    fn a_bluetooth_packet_leaves_nothing_waiting_for_the_resampler() {
        let mut p = Pipe::new(44_100, 2, 48_000, 2, 1000);
        p.push(&tone(44_100, 2, 441, 0, 440.0));
        let settled = p.resampler_delay_frames();
        assert!((settled - 34.0).abs() < 0.01, "{settled}");
        p.push(&tone(44_100, 2, 100, 441, 440.0));
        let grown = p.resampler_delay_frames() - settled;
        assert!((grown - 37.0 * 48_000.0 / 44_100.0).abs() < 0.5, "{grown}");
    }

    #[test]
    fn peak_reports_the_loudest_sample_since_last_read() {
        let mut p = Pipe::new(48_000, 2, 48_000, 2, 128);
        p.push(&tone(48_000, 2, 480, 0, 440.0));
        assert!((p.take_peak() - 0.5).abs() < 0.01);
        assert_eq!(p.take_peak(), 0.0);
    }

    #[test]
    fn an_empty_queue_counts_one_dropout() {
        let mut p = Pipe::new(48_000, 2, 48_000, 2, 128);
        p.push(&tone(48_000, 2, 512, 0, 440.0));
        let mut buf = vec![0.0; 256];
        while p.queued_frames() >= 128 {
            p.pull(&mut buf);
        }
        p.pull(&mut buf);
        p.pull(&mut buf);
        assert_eq!(p.underruns(), 1);
    }

    #[test]
    fn underrun_outputs_silence() {
        let mut p = Pipe::new(48_000, 2, 48_000, 2, 256);
        let mut buf = vec![1.0; 256];
        p.pull(&mut buf);
        assert!(buf.iter().all(|v| *v == 0.0));
    }

    #[test]
    fn backlog_is_dropped() {
        let target = 256;
        let mut p = Pipe::new(48_000, 2, 48_000, 2, target);
        p.push(&tone(48_000, 2, 48_000, 0, 440.0));
        assert!(p.queued_frames() <= 4 * target, "{}", p.queued_frames());
    }

    #[test]
    fn compressor_runs_after_the_meter() {
        let mut p = Pipe::new(48_000, 2, 48_000, 2, 256);
        p.set_compressor(Some(Compressor::new(48_000, CompressorTuning::default())));
        let out = run(&mut p, 48_000, 2, 128, 2, 128, 2.0, 440.0);
        assert!((p.take_peak() - 0.5).abs() < 0.01);
        let peak = out[out.len() / 2..].iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!((0.28..0.36).contains(&peak), "{peak}");
    }
}

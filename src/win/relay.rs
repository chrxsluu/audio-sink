use crate::compressor::Compressor;
use crate::pipe::{Pipe, buffer_frames, target_frames};
use crate::settings::{CompressorTuning, RelayTuning};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, IAudioCaptureClient,
    IAudioClient, IAudioClient3, IAudioRenderClient, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
    WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW, SetEvent, WaitForMultipleObjects,
};
use windows::core::{GUID, HSTRING, Interface, Result, w};

const WAVE_FORMAT_PCM: u16 = 1;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
const SUBTYPE_FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
const SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
const STALL: Duration = Duration::from_secs(2);
const REPORT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sample {
    F32,
    I16,
}

struct Format {
    rate: u32,
    channels: u16,
    sample: Sample,
}

struct Event(HANDLE);

unsafe impl Send for Event {}
unsafe impl Sync for Event {}

impl Event {
    fn new(manual_reset: bool) -> Result<Event> {
        Ok(Event(unsafe { CreateEventW(None, manual_reset, false, None) }?))
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

struct MixFormat(*mut WAVEFORMATEX);

impl Drop for MixFormat {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0 as _)) };
    }
}

struct ThreadSetup(Option<windows::Win32::Foundation::HANDLE>);

impl Drop for ThreadSetup {
    fn drop(&mut self) {
        if let Some(handle) = self.0 {
            let _ = unsafe { AvRevertMmThreadCharacteristics(handle) };
        }
        unsafe { CoUninitialize() };
    }
}

struct Stream {
    client: IAudioClient,
    event: Event,
    format: Format,
    period: u32,
    engine_periods: Option<[u32; 4]>,
    latency_ms: f32,
    exclusive_min_ms: f32,
}

struct Shared {
    volume: AtomicU8,
    compress: AtomicBool,
    stalled: AtomicBool,
    failed: AtomicBool,
    peak: AtomicU32,
    report: Mutex<Option<(String, bool)>>,
}

struct Window {
    started: Instant,
    wakes: u32,
    queue_sum: f64,
    resample_sum: f64,
    queue_min: usize,
    queue_max: usize,
    buffer_sum: f64,
    buffer_min: u32,
    empties: u32,
    dropouts_at_start: u32,
    packets: u32,
    largest_packet: u32,
    longest_gap: Duration,
    loudest: f32,
}

impl Window {
    fn new(dropouts: u32) -> Window {
        Window {
            started: Instant::now(),
            wakes: 0,
            queue_sum: 0.0,
            resample_sum: 0.0,
            queue_min: usize::MAX,
            queue_max: 0,
            buffer_sum: 0.0,
            buffer_min: u32::MAX,
            empties: 0,
            dropouts_at_start: dropouts,
            packets: 0,
            largest_packet: 0,
            longest_gap: Duration::ZERO,
            loudest: 0.0,
        }
    }

    fn report(&self, capture_ms: f32, rate: u32, dropouts: u32) -> (String, bool) {
        let ms = |frames: f64| frames * 1000.0 / f64::from(rate);
        let wakes = f64::from(self.wakes.max(1));
        let (queue, resample, buffer) = (ms(self.queue_sum / wakes), ms(self.resample_sum / wakes), ms(self.buffer_sum / wakes));
        let dropouts = dropouts - self.dropouts_at_start;
        let text = format!(
            "relay: about {:.1} ms (capture {:.1} + resample {:.1} + queue {:.1} [{:.1}-{:.1}] + buffer {:.1} [min {:.1}]), {} queue dropouts, {} buffer empties, {} packets (largest {} frames, longest gap {:.1} ms), loudest {:.1} dBFS",
            f64::from(capture_ms) + resample + queue + buffer,
            capture_ms,
            resample,
            queue,
            ms(self.queue_min.min(self.queue_max) as f64),
            ms(self.queue_max as f64),
            buffer,
            ms(f64::from(self.buffer_min.min(u32::MAX - 1))),
            dropouts,
            self.empties,
            self.packets,
            self.largest_packet,
            self.longest_gap.as_secs_f64() * 1000.0,
            20.0 * self.loudest.max(1e-6).log10(),
        );
        (text, dropouts > 0 || self.empties > 0)
    }
}

pub struct Relay {
    render_id: String,
    info: String,
    stop: Arc<Event>,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Relay {
    pub fn start(capture_id: &str, render_id: &str, volume: u8, tuning: RelayTuning, compressor: CompressorTuning, compress: bool) -> Result<Relay> {
        let shared = Arc::new(Shared {
            volume: AtomicU8::new(volume),
            compress: AtomicBool::new(compress),
            stalled: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            peak: AtomicU32::new(0),
            report: Mutex::new(None),
        });
        let stop = Arc::new(Event::new(true)?);
        let (tx, rx) = mpsc::channel();
        let (capture_id, render, thread_shared, thread_stop) = (capture_id.to_string(), render_id.to_string(), shared.clone(), stop.clone());
        let thread = std::thread::spawn(move || run(&capture_id, &render, tuning, compressor, &thread_shared, &thread_stop, tx));
        match rx.recv() {
            Ok(Ok(info)) => Ok(Relay { render_id: render_id.to_string(), info, stop, shared, thread: Some(thread) }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => Err(windows::core::Error::from_thread()),
        }
    }

    pub fn set_volume(&self, volume: u8) {
        self.shared.volume.store(volume, Ordering::Relaxed);
    }

    pub fn set_compress(&self, on: bool) {
        self.shared.compress.store(on, Ordering::Relaxed);
    }

    pub fn render_id(&self) -> &str {
        &self.render_id
    }

    pub fn info(&self) -> &str {
        &self.info
    }

    pub fn stalled(&self) -> bool {
        self.shared.stalled.load(Ordering::Relaxed)
    }

    pub fn failed(&self) -> bool {
        self.shared.failed.load(Ordering::Relaxed)
    }

    pub fn take_peak(&self) -> f32 {
        f32::from_bits(self.shared.peak.swap(0, Ordering::Relaxed))
    }

    pub fn take_report(&self) -> Option<(String, bool)> {
        self.shared.report.try_lock().ok()?.take()
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        let _ = unsafe { SetEvent(self.stop.0) };
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn format_of(raw: *const WAVEFORMATEX) -> Option<Format> {
    let f = unsafe { *raw };
    let sample = match (f.wFormatTag, f.wBitsPerSample) {
        (WAVE_FORMAT_IEEE_FLOAT, 32) => Sample::F32,
        (WAVE_FORMAT_PCM, 16) => Sample::I16,
        (WAVE_FORMAT_EXTENSIBLE, bits) => {
            let sub = unsafe { std::ptr::addr_of!((*(raw as *const WAVEFORMATEXTENSIBLE)).SubFormat).read_unaligned() };
            match (sub, bits) {
                (s, 32) if s == SUBTYPE_FLOAT => Sample::F32,
                (s, 16) if s == SUBTYPE_PCM => Sample::I16,
                _ => return None,
            }
        }
        _ => return None,
    };
    Some(Format { rate: f.nSamplesPerSec, channels: f.nChannels, sample })
}

fn open(enumerator: &IMMDeviceEnumerator, id: &str) -> Result<Stream> {
    let device = unsafe { enumerator.GetDevice(&HSTRING::from(id)) }?;
    let event = Event::new(false)?;
    let low = unsafe { device.Activate::<IAudioClient3>(CLSCTX_ALL, None) }?;
    let mix = MixFormat(unsafe { low.GetMixFormat() }?);
    let format = format_of(mix.0).ok_or_else(|| windows::core::Error::new(windows::Win32::Foundation::E_FAIL, "unsupported mix format"))?;
    let (mut default, mut fundamental, mut min, mut max) = (0u32, 0u32, 0u32, 0u32);
    let low_latency = unsafe { low.GetSharedModeEnginePeriod(mix.0, &mut default, &mut fundamental, &mut min, &mut max) }
        .and_then(|_| unsafe { low.InitializeSharedAudioStream(AUDCLNT_STREAMFLAGS_EVENTCALLBACK, min, mix.0, None) });
    let (client, period): (IAudioClient, u32) = if low_latency.is_ok() {
        (low.cast()?, min)
    } else {
        let plain = unsafe { device.Activate::<IAudioClient>(CLSCTX_ALL, None) }?;
        unsafe { plain.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, 0, 0, mix.0, None) }?;
        let mut device_period = 0i64;
        unsafe { plain.GetDevicePeriod(Some(&mut device_period), None) }?;
        let frames = (device_period as u64 * u64::from(format.rate) / 10_000_000) as u32;
        (plain, frames)
    };
    unsafe { client.SetEventHandle(event.0) }?;
    let engine_periods = low_latency.is_ok().then_some([default, fundamental, min, max]);
    let latency_ms = unsafe { client.GetStreamLatency() }.map_or(0.0, |t| t as f32 / 10_000.0);
    let mut min_exclusive = 0i64;
    let exclusive_min_ms = unsafe { client.GetDevicePeriod(None, Some(&mut min_exclusive)) }.map_or(0.0, |_| min_exclusive as f32 / 10_000.0);
    Ok(Stream { client, event, format, period, engine_periods, latency_ms, exclusive_min_ms })
}

fn describe(stream: &Stream) -> String {
    let f = &stream.format;
    let mode = match stream.engine_periods {
        Some([default, fundamental, min, max]) => format!("low latency, engine periods default {default} step {fundamental} min {min} max {max}"),
        None => "default mode".to_string(),
    };
    format!("{} Hz {} ch period {} ({mode}), stream latency {:.1} ms, exclusive min period {:.1} ms", f.rate, f.channels, stream.period, stream.latency_ms, stream.exclusive_min_ms)
}

fn frames(ms: f32, rate: u32) -> usize {
    (ms.max(0.0) * rate as f32 / 1000.0).round() as usize
}

fn run(capture_id: &str, render_id: &str, tuning: RelayTuning, compressor: CompressorTuning, shared: &Shared, stop: &Event, ready: mpsc::Sender<Result<String>>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut task = 0u32;
    let _setup = ThreadSetup(unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task) }.ok());
    let started = (|| -> Result<(Stream, Stream, IAudioCaptureClient, IAudioRenderClient, ISimpleAudioVolume)> {
        let enumerator: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }?;
        let capture = open(&enumerator, capture_id).map_err(|e| windows::core::Error::new(e.code(), format!("capture open: {}", e.message())))?;
        let render = open(&enumerator, render_id).map_err(|e| windows::core::Error::new(e.code(), format!("render open: {}", e.message())))?;
        let cap: IAudioCaptureClient = unsafe { capture.client.GetService() }?;
        let ren: IAudioRenderClient = unsafe { render.client.GetService() }?;
        let vol: ISimpleAudioVolume = unsafe { render.client.GetService() }?;
        unsafe {
            capture.client.Start()?;
            render.client.Start()?;
        }
        Ok((capture, render, cap, ren, vol))
    })();
    let (capture, render, cap, ren, vol) = match started {
        Ok(streams) => streams,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    let (cf, rf) = (&capture.format, &render.format);
    let total = unsafe { render.client.GetBufferSize() }.unwrap_or(0);
    let capture_out = (u64::from(capture.period) * u64::from(rf.rate) / u64::from(cf.rate.max(1))) as usize;
    let target = tuning.queue_ms.map_or_else(|| target_frames(capture_out, render.period as usize, rf.rate), |ms| frames(ms, rf.rate).max(1));
    let ahead = (tuning.buffer_ms.map_or_else(|| buffer_frames(render.period as usize, rf.rate), |ms| frames(ms, rf.rate).max(1)) as u32).min(total);
    let _ = ready.send(Ok(format!(
        "capture {}, render {} buffer {total}, queue target {target}, filled {ahead} ahead, compressor {}",
        describe(&capture),
        describe(&render),
        if shared.compress.load(Ordering::Relaxed) { "on" } else { "off" }
    )));
    let capture_ms = capture.period as f32 * 1000.0 / cf.rate as f32;
    let mut pipe = Pipe::new(cf.rate, cf.channels, rf.rate, rf.channels, target);
    let mut applied_volume = u8::MAX;
    let mut applied_compress = false;
    let mut last_capture = Instant::now();
    let mut window = Window::new(0);
    let mut filled_once = false;
    let mut scratch: Vec<f32> = Vec::with_capacity(8192);
    let handles = [stop.0, capture.event.0, render.event.0];
    loop {
        let volume = shared.volume.load(Ordering::Relaxed);
        if volume != applied_volume {
            let _ = unsafe { vol.SetMasterVolume(f32::from(volume.min(100)) / 100.0, std::ptr::null()) };
            applied_volume = volume;
        }
        let compress = shared.compress.load(Ordering::Relaxed);
        if compress != applied_compress {
            pipe.set_compressor(compress.then(|| Compressor::new(rf.rate, compressor)));
            applied_compress = compress;
        }
        let waited = unsafe { WaitForMultipleObjects(&handles, false, 200) };
        if waited.0 == WAIT_OBJECT_0.0 {
            break;
        }
        if waited.0 == WAIT_OBJECT_0.0 + 1 {
            window.longest_gap = window.longest_gap.max(last_capture.elapsed());
            last_capture = Instant::now();
            while unsafe { cap.GetNextPacketSize() }.unwrap_or(0) > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0u32, 0u32);
                if unsafe { cap.GetBuffer(&mut data, &mut frames, &mut flags, None, None) }.is_err() {
                    break;
                }
                window.packets += 1;
                window.largest_packet = window.largest_packet.max(frames);
                let count = frames as usize * cf.channels as usize;
                scratch.clear();
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    scratch.resize(count, 0.0);
                } else if cf.sample == Sample::F32 {
                    scratch.extend_from_slice(unsafe { std::slice::from_raw_parts(data as *const f32, count) });
                } else {
                    let ints = unsafe { std::slice::from_raw_parts(data as *const i16, count) };
                    scratch.extend(ints.iter().map(|s| f32::from(*s) / 32768.0));
                }
                let _ = unsafe { cap.ReleaseBuffer(frames) };
                pipe.push(&scratch);
            }
            let peak = pipe.take_peak();
            window.loudest = window.loudest.max(peak);
            if peak.is_finite() {
                shared.peak.fetch_max(peak.to_bits(), Ordering::Relaxed);
            }
        }
        shared.stalled.store(last_capture.elapsed() > STALL, Ordering::Relaxed);
        let Ok(padding) = (unsafe { render.client.GetCurrentPadding() }) else {
            shared.failed.store(true, Ordering::Relaxed);
            break;
        };
        if waited.0 == WAIT_OBJECT_0.0 + 2 && padding == 0 && filled_once {
            window.empties += 1;
        }
        let fill = ahead.saturating_sub(padding);
        if fill > 0 {
            let Ok(buffer) = (unsafe { ren.GetBuffer(fill) }) else {
                shared.failed.store(true, Ordering::Relaxed);
                break;
            };
            let count = fill as usize * rf.channels as usize;
            if rf.sample == Sample::F32 {
                pipe.pull(unsafe { std::slice::from_raw_parts_mut(buffer as *mut f32, count) });
            } else {
                scratch.clear();
                scratch.resize(count, 0.0);
                pipe.pull(&mut scratch);
                let ints = unsafe { std::slice::from_raw_parts_mut(buffer as *mut i16, count) };
                for (d, s) in ints.iter_mut().zip(&scratch) {
                    *d = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
                }
            }
            let _ = unsafe { ren.ReleaseBuffer(fill, 0) };
            filled_once = true;
        }
        let queued = pipe.queued_frames();
        window.wakes += 1;
        window.queue_sum += queued as f64;
        window.resample_sum += pipe.resampler_delay_frames();
        window.queue_min = window.queue_min.min(queued);
        window.queue_max = window.queue_max.max(queued);
        window.buffer_sum += f64::from(padding + fill);
        window.buffer_min = window.buffer_min.min(padding);
        if window.started.elapsed() >= REPORT {
            let report = window.report(capture_ms / 2.0, rf.rate, pipe.underruns());
            if let Ok(mut slot) = shared.report.try_lock() {
                let trouble = report.1 || slot.as_ref().is_some_and(|(_, t)| *t);
                *slot = Some((report.0, trouble));
            }
            window = Window::new(pipe.underruns());
        }
    }
    unsafe {
        let _ = capture.client.Stop();
        let _ = render.client.Stop();
    }
}

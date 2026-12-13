use crate::pipe::{Pipe, target_frames};
use std::sync::Arc;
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
    low_latency: bool,
}

struct Shared {
    volume: AtomicU8,
    stalled: AtomicBool,
    failed: AtomicBool,
    latency: AtomicU32,
}

pub struct Relay {
    render_id: String,
    info: String,
    stop: Arc<Event>,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Relay {
    pub fn start(capture_id: &str, render_id: &str, volume: u8) -> Result<Relay> {
        let shared = Arc::new(Shared {
            volume: AtomicU8::new(volume),
            stalled: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            latency: AtomicU32::new(0),
        });
        let stop = Arc::new(Event::new(true)?);
        let (tx, rx) = mpsc::channel();
        let (capture_id, render, thread_shared, thread_stop) = (capture_id.to_string(), render_id.to_string(), shared.clone(), stop.clone());
        let thread = std::thread::spawn(move || run(&capture_id, &render, &thread_shared, &thread_stop, tx));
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

    pub fn latency_ms(&self) -> f32 {
        f32::from_bits(self.shared.latency.load(Ordering::Relaxed))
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
    Ok(Stream { client, event, format, period, low_latency: low_latency.is_ok() })
}

fn run(capture_id: &str, render_id: &str, shared: &Shared, stop: &Event, ready: mpsc::Sender<Result<String>>) {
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
    let target = target_frames(capture_out, render.period as usize);
    let ahead = (2 * render.period).min(total);
    let _ = ready.send(Ok(format!(
        "capture {} Hz {} ch period {} ({}), render {} Hz {} ch period {} buffer {} ({}), queue target {target}",
        cf.rate,
        cf.channels,
        capture.period,
        if capture.low_latency { "low latency" } else { "default" },
        rf.rate,
        rf.channels,
        render.period,
        total,
        if render.low_latency { "low latency" } else { "default" }
    )));
    let mut pipe = Pipe::new(cf.rate, cf.channels, rf.rate, rf.channels, target);
    let mut applied_volume = u8::MAX;
    let mut last_capture = Instant::now();
    let mut scratch: Vec<f32> = Vec::with_capacity(8192);
    let handles = [stop.0, capture.event.0, render.event.0];
    loop {
        let volume = shared.volume.load(Ordering::Relaxed);
        if volume != applied_volume {
            let _ = unsafe { vol.SetMasterVolume(f32::from(volume.min(100)) / 100.0, std::ptr::null()) };
            applied_volume = volume;
        }
        let waited = unsafe { WaitForMultipleObjects(&handles, false, 200) };
        if waited.0 == WAIT_OBJECT_0.0 {
            break;
        }
        if waited.0 == WAIT_OBJECT_0.0 + 1 {
            last_capture = Instant::now();
            while unsafe { cap.GetNextPacketSize() }.unwrap_or(0) > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0u32, 0u32);
                if unsafe { cap.GetBuffer(&mut data, &mut frames, &mut flags, None, None) }.is_err() {
                    break;
                }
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
        }
        shared.stalled.store(last_capture.elapsed() > STALL, Ordering::Relaxed);
        let Ok(padding) = (unsafe { render.client.GetCurrentPadding() }) else {
            shared.failed.store(true, Ordering::Relaxed);
            break;
        };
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
        }
        let seconds = capture.period as f32 / cf.rate as f32 + (pipe.queued_frames() as f32 + (padding + fill) as f32) / rf.rate as f32;
        shared.latency.store((seconds * 1000.0).to_bits(), Ordering::Relaxed);
    }
    unsafe {
        let _ = capture.client.Stop();
        let _ = render.client.Stop();
    }
}

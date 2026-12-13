use crate::pipe::Pipe;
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
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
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

struct Stream {
    client: IAudioClient,
    event: HANDLE,
    format: Format,
    period: u32,
}

struct Shared {
    volume: AtomicU8,
    stalled: AtomicBool,
    latency: AtomicU32,
}

pub struct Relay {
    render_id: String,
    stop: isize,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Relay {
    pub fn start(capture_id: &str, render_id: &str, volume: u8) -> Result<Relay> {
        let shared = Arc::new(Shared { volume: AtomicU8::new(volume), stalled: AtomicBool::new(false), latency: AtomicU32::new(0) });
        let stop = unsafe { CreateEventW(None, true, false, None) }?;
        let (tx, rx) = mpsc::channel();
        let (capture_id, render, thread_shared, stop_raw) = (capture_id.to_string(), render_id.to_string(), shared.clone(), stop.0 as isize);
        let thread = std::thread::spawn(move || run(&capture_id, &render, &thread_shared, HANDLE(stop_raw as _), tx));
        match rx.recv() {
            Ok(Ok(())) => Ok(Relay { render_id: render_id.to_string(), stop: stop.0 as isize, shared, thread: Some(thread) }),
            Ok(Err(e)) => {
                let _ = thread.join();
                let _ = unsafe { CloseHandle(stop) };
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

    pub fn stalled(&self) -> bool {
        self.shared.stalled.load(Ordering::Relaxed)
    }

    pub fn latency_ms(&self) -> f32 {
        f32::from_bits(self.shared.latency.load(Ordering::Relaxed))
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        let stop = HANDLE(self.stop as _);
        let _ = unsafe { SetEvent(stop) };
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        let _ = unsafe { CloseHandle(stop) };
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
    let event = unsafe { CreateEventW(None, false, false, None) }?;
    let low = unsafe { device.Activate::<IAudioClient3>(CLSCTX_ALL, None) }?;
    let mix = unsafe { low.GetMixFormat() }?;
    let format = format_of(mix);
    let (mut default, mut fundamental, mut min, mut max) = (0u32, 0u32, 0u32, 0u32);
    let low_latency = unsafe { low.GetSharedModeEnginePeriod(mix, &mut default, &mut fundamental, &mut min, &mut max) }
        .and_then(|_| unsafe { low.InitializeSharedAudioStream(AUDCLNT_STREAMFLAGS_EVENTCALLBACK, min, mix, None) });
    let client: IAudioClient = if low_latency.is_ok() {
        low.cast()?
    } else {
        let plain = unsafe { device.Activate::<IAudioClient>(CLSCTX_ALL, None) }?;
        unsafe { plain.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, 0, 0, mix, None) }?;
        plain
    };
    unsafe { CoTaskMemFree(Some(mix as _)) };
    let format = format.ok_or_else(|| windows::core::Error::new(windows::Win32::Foundation::E_FAIL, "unsupported mix format"))?;
    unsafe { client.SetEventHandle(event) }?;
    let period = if low_latency.is_ok() { min } else { unsafe { client.GetBufferSize() }? / 2 };
    Ok(Stream { client, event, format, period })
}

fn run(capture_id: &str, render_id: &str, shared: &Shared, stop: HANDLE, ready: mpsc::Sender<Result<()>>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut task = 0u32;
    let mmcss = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task) };
    let setup = (|| -> Result<(Stream, Stream)> {
        let enumerator: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }?;
        Ok((open(&enumerator, capture_id)?, open(&enumerator, render_id)?))
    })();
    let (capture, render) = match setup {
        Ok(streams) => streams,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    let started = (|| -> Result<(IAudioCaptureClient, IAudioRenderClient, ISimpleAudioVolume)> {
        let cap: IAudioCaptureClient = unsafe { capture.client.GetService() }?;
        let ren: IAudioRenderClient = unsafe { render.client.GetService() }?;
        let vol: ISimpleAudioVolume = unsafe { render.client.GetService() }?;
        unsafe {
            capture.client.Start()?;
            render.client.Start()?;
        }
        Ok((cap, ren, vol))
    })();
    let (cap, ren, vol) = match started {
        Ok(services) => services,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    let _ = ready.send(Ok(()));

    let (cf, rf) = (&capture.format, &render.format);
    let target = 2 * render.period as usize;
    let mut pipe = Pipe::new(cf.rate, cf.channels, rf.rate, rf.channels, target);
    let total = unsafe { render.client.GetBufferSize() }.unwrap_or(0);
    let mut applied_volume = u8::MAX;
    let mut last_capture = Instant::now();
    let mut scratch: Vec<f32> = Vec::new();
    loop {
        let volume = shared.volume.load(Ordering::Relaxed);
        if volume != applied_volume {
            let _ = unsafe { vol.SetMasterVolume(f32::from(volume.min(100)) / 100.0, std::ptr::null()) };
            applied_volume = volume;
        }
        let waited = unsafe { WaitForMultipleObjects(&[capture.event, render.event, stop], false, 200) };
        if waited.0 == WAIT_OBJECT_0.0 + 2 {
            break;
        }
        if waited.0 == WAIT_OBJECT_0.0 {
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
        let padding = unsafe { render.client.GetCurrentPadding() }.unwrap_or(total);
        let free = total.saturating_sub(padding);
        if free > 0
            && let Ok(buffer) = unsafe { ren.GetBuffer(free) }
        {
            let count = free as usize * rf.channels as usize;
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
            let _ = unsafe { ren.ReleaseBuffer(free, 0) };
        }
        let frames = capture.period as f32 / cf.rate as f32 + (pipe.queued_frames() as f32 + padding as f32) / rf.rate as f32;
        shared.latency.store((frames * 1000.0).to_bits(), Ordering::Relaxed);
    }
    unsafe {
        let _ = capture.client.Stop();
        let _ = render.client.Stop();
        let _ = CloseHandle(capture.event);
        let _ = CloseHandle(render.event);
    }
    if let Ok(handle) = mmcss {
        let _ = unsafe { AvRevertMmThreadCharacteristics(handle) };
    }
}

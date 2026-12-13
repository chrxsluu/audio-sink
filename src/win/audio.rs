use crate::audio_id::{endpoint_guid, playing_muted};
use crate::recovery::Sample;
use std::collections::{HashMap, HashSet};
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, DEVICE_STATE_ACTIVE, IAudioSessionControl, IAudioSessionControl2, IAudioSessionManager2, IConnector,
    IDeviceTopology, IMMDevice, IMMDeviceEnumerator, IPart, ISimpleAudioVolume, MMDeviceEnumerator, eRender,
};
use windows::Win32::Media::KernelStreaming::{IKsJackDescription, KSJACK_DESCRIPTION};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::core::{GUID, HSTRING, Interface, PWSTR};

const CAPTURE_PREFIX: &str = "{0.0.1.00000000}.";

struct Binding {
    capture_id: String,
    guid: String,
    sessions: HashSet<String>,
    new_session: bool,
    meter: Option<IAudioMeterInformation>,
}

pub struct Audio {
    bindings: HashMap<String, Binding>,
}

impl Audio {
    pub fn new() -> Audio {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        Audio { bindings: HashMap::new() }
    }

    pub fn sample(&mut self, device_id: &str) -> Sample {
        let mut sample = Sample::default();
        let Some(enumerator) = enumerator() else { return sample };
        if !self.bindings.contains_key(device_id) {
            match discover(&enumerator, device_id) {
                Some(b) => {
                    self.bindings.insert(device_id.to_string(), b);
                }
                None => return sample,
            }
        }
        let binding = &self.bindings[device_id];
        let endpoint = unsafe { enumerator.GetDevice(&HSTRING::from(binding.capture_id.as_str())) }
            .ok()
            .filter(|e| unsafe { e.GetState() }.is_ok_and(|s| s == DEVICE_STATE_ACTIVE));
        let Some(endpoint) = endpoint else {
            self.bindings.remove(device_id);
            return sample;
        };
        sample.endpoint_found = true;
        sample.is_streaming = jack_connected(&endpoint);
        let meter = unsafe { endpoint.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None) }.ok();
        if let Some(m) = &meter {
            sample.peak = unsafe { m.GetPeakValue() }.unwrap_or(0.0);
        }
        let found = loopback_sessions(&enumerator, &binding.guid);
        let states: Vec<(bool, bool)> = found
            .iter()
            .filter_map(|(control, volume, _)| {
                let active = unsafe { control.GetState() }.ok()? == AudioSessionStateActive;
                Some((active, unsafe { volume.GetMute() }.ok()?.as_bool()))
            })
            .collect();
        if let Some(muted) = playing_muted(&states) {
            sample.session_found = true;
            sample.session_muted = muted;
        }
        let ids: HashSet<String> = found.into_iter().map(|(_, _, id)| id).collect();
        let binding = self.bindings.get_mut(device_id).unwrap();
        binding.new_session |= !ids.is_subset(&binding.sessions);
        binding.sessions = ids;
        self.bindings.get_mut(device_id).unwrap().meter = meter;
        sample
    }

    pub fn take_new_session(&mut self, device_id: &str) -> bool {
        self.bindings.get_mut(device_id).is_some_and(|b| std::mem::take(&mut b.new_session))
    }

    pub fn capture_id(&self, device_id: &str) -> Option<String> {
        self.bindings.get(device_id).map(|b| b.capture_id.clone())
    }

    pub fn peak(&mut self, device_id: &str) -> f32 {
        let Some(meter) = self.bindings.get(device_id).and_then(|b| b.meter.as_ref()) else { return 0.0 };
        unsafe { meter.GetPeakValue() }.unwrap_or(0.0)
    }

    pub fn set_mute(&mut self, device_id: &str, mute: bool) -> bool {
        self.with_session(device_id, |v| unsafe { v.SetMute(mute, &GUID::zeroed()) }.is_ok())
    }

    pub fn set_volume(&mut self, device_id: &str, volume: u8) -> bool {
        if !self.bindings.contains_key(device_id) {
            self.sample(device_id);
        }
        let level = f32::from(volume.min(100)) / 100.0;
        self.with_session(device_id, |v| unsafe { v.SetMasterVolume(level, &GUID::zeroed()) }.is_ok())
    }

    fn with_session(&self, device_id: &str, f: impl Fn(&ISimpleAudioVolume) -> bool) -> bool {
        let (Some(binding), Some(enumerator)) = (self.bindings.get(device_id), enumerator()) else { return false };
        loopback_sessions(&enumerator, &binding.guid).iter().fold(false, |any, (_, volume, _)| f(volume) | any)
    }
}

fn enumerator() -> Option<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.ok()
}

fn take_string(p: PWSTR) -> Option<String> {
    if p.is_null() {
        return None;
    }
    let s = unsafe { p.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(p.0 as _)) };
    s
}

fn connector(endpoint: &IMMDevice) -> Option<IConnector> {
    let topology = unsafe { endpoint.Activate::<IDeviceTopology>(CLSCTX_ALL, None) }.ok()?;
    unsafe { topology.GetConnector(0) }.ok()
}

fn jack_connected(endpoint: &IMMDevice) -> Option<bool> {
    let part: IPart = unsafe { connector(endpoint)?.GetConnectedTo() }.ok()?.cast().ok()?;
    let mut raw = std::ptr::null_mut();
    unsafe { part.Activate(CLSCTX_ALL.0, &IKsJackDescription::IID, Some(&mut raw)) }.ok()?;
    let jack = unsafe { IKsJackDescription::from_raw(raw) };
    if unsafe { jack.GetJackCount() }.ok()? == 0 {
        return None;
    }
    let mut description = KSJACK_DESCRIPTION::default();
    unsafe { jack.GetJackDescription(0, &mut description) }.ok()?;
    Some(description.IsConnected.as_bool())
}

fn is_endpoint_of_device(endpoint: &IMMDevice, device: &str) -> bool {
    let Some(connected) = connector(endpoint).and_then(|c| unsafe { c.GetDeviceIdConnectedTo() }.ok()).and_then(take_string)
    else {
        return false;
    };
    connected.to_lowercase().ends_with(&device.to_lowercase())
}

fn render_endpoints(enumerator: &IMMDeviceEnumerator) -> Vec<IMMDevice> {
    let Ok(collection) = (unsafe { enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) }) else { return vec![] };
    let count = unsafe { collection.GetCount() }.unwrap_or(0);
    (0..count).filter_map(|i| unsafe { collection.Item(i) }.ok()).collect()
}

fn sessions(render: &IMMDevice) -> Vec<(IAudioSessionControl, String)> {
    let Ok(manager) = (unsafe { render.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) }) else { return vec![] };
    let Ok(list) = (unsafe { manager.GetSessionEnumerator() }) else { return vec![] };
    let count = unsafe { list.GetCount() }.unwrap_or(0);
    (0..count)
        .filter_map(|i| {
            let control = unsafe { list.GetSession(i) }.ok()?;
            let control2: IAudioSessionControl2 = control.cast().ok()?;
            let id = take_string(unsafe { control2.GetSessionIdentifier() }.ok()?)?;
            Some((control, id))
        })
        .collect()
}

fn loopback_sessions(enumerator: &IMMDeviceEnumerator, guid: &str) -> Vec<(IAudioSessionControl, ISimpleAudioVolume, String)> {
    render_endpoints(enumerator)
        .iter()
        .flat_map(sessions)
        .filter(|(_, id)| endpoint_guid(id).is_some_and(|g| g.eq_ignore_ascii_case(guid)))
        .filter_map(|(control, id)| {
            let volume = control.cast().ok()?;
            Some((control, volume, id))
        })
        .collect()
}

// The A2DP sink capture endpoint ("<name> A2DP SNK") is missing from EnumAudioEndpoints; it is only reachable
// through the "%b{guid}" suffix of its loopback session on a render endpoint.
fn discover(enumerator: &IMMDeviceEnumerator, device: &str) -> Option<Binding> {
    for render in render_endpoints(enumerator) {
        for (_, id) in sessions(&render) {
            let Some(guid) = endpoint_guid(&id) else { continue };
            let capture_id = format!("{CAPTURE_PREFIX}{guid}");
            let Ok(capture) = (unsafe { enumerator.GetDevice(&HSTRING::from(capture_id.as_str())) }) else { continue };
            if is_endpoint_of_device(&capture, device) {
                return Some(Binding { capture_id, guid: guid.to_string(), sessions: HashSet::new(), new_session: false, meter: None });
            }
        }
    }
    None
}

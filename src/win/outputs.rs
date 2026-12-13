use crate::view::OutputDevice;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{DEVICE_STATE_ACTIVE, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};

fn name(device: &IMMDevice) -> String {
    unsafe { device.OpenPropertyStore(STGM_READ) }
        .and_then(|store| unsafe { store.GetValue(&PKEY_Device_FriendlyName) })
        .map(|v| v.to_string())
        .unwrap_or_default()
}

fn id(device: &IMMDevice) -> Option<String> {
    let p = unsafe { device.GetId() }.ok()?;
    let s = unsafe { p.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(p.0 as _)) };
    s
}

pub fn list() -> (Vec<OutputDevice>, String) {
    let Ok(enumerator) = (unsafe { CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) }) else {
        return (vec![], String::new());
    };
    let default = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }.map(|d| name(&d)).unwrap_or_default();
    let Ok(collection) = (unsafe { enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) }) else { return (vec![], default) };
    let count = unsafe { collection.GetCount() }.unwrap_or(0);
    let outputs = (0..count)
        .filter_map(|i| unsafe { collection.Item(i) }.ok())
        .filter_map(|d| Some(OutputDevice { id: id(&d)?, name: name(&d) }))
        .collect();
    (outputs, default)
}

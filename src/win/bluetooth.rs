use super::Emit;
use crate::engine::{Effect, Input};
use std::collections::HashMap;
use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationUpdate, DeviceWatcher};
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Foundation::{AsyncOperationCompletedHandler, AsyncStatus, TypedEventHandler};
use windows::Media::Audio::{
    AudioPlaybackConnection, AudioPlaybackConnectionOpenResult, AudioPlaybackConnectionOpenResultStatus,
    AudioPlaybackConnectionState,
};
use windows::core::HSTRING;

pub struct Bluetooth {
    emit: Emit,
    conns: HashMap<String, AudioPlaybackConnection>,
    _watcher: Option<DeviceWatcher>,
    _radio: Option<Radio>,
}

impl Bluetooth {
    pub fn start(emit: Emit) -> Bluetooth {
        let watcher = watch_devices(emit.clone());
        let radio = watch_radio(emit.clone());
        Bluetooth { emit, conns: HashMap::new(), _watcher: watcher, _radio: radio }
    }

    pub fn apply(&mut self, effect: &Effect) {
        match effect {
            Effect::Listen { id } => {
                if let Some(c) = self.connection(id) {
                    let _ = c.StartAsync().and_then(|op| op.join());
                }
            }
            Effect::Open { id } => self.open(id),
            Effect::Close { id } => {
                if let Some(c) = self.conns.remove(id) {
                    let _ = c.Close();
                }
            }
            _ => {}
        }
    }

    fn connection(&mut self, id: &str) -> Option<AudioPlaybackConnection> {
        if let Some(c) = self.conns.get(id) {
            if c.State().is_ok_and(|s| s != AudioPlaybackConnectionState::Closed) {
                return Some(c.clone());
            }
            let _ = c.Close();
            self.conns.remove(id);
        }
        let conn = AudioPlaybackConnection::TryCreateFromId(&HSTRING::from(id)).ok()?;
        let emit = self.emit.clone();
        let key = id.to_string();
        let _ = conn.StateChanged(&TypedEventHandler::new(move |sender: windows::core::Ref<AudioPlaybackConnection>, _| {
            if let Some(c) = sender.as_ref() {
                match c.State()? {
                    AudioPlaybackConnectionState::Opened => emit(Input::Opened { id: key.clone() }),
                    AudioPlaybackConnectionState::Closed => emit(Input::Closed { id: key.clone() }),
                    _ => {}
                }
            }
            Ok(())
        }));
        self.conns.insert(id.to_string(), conn.clone());
        Some(conn)
    }

    fn open(&mut self, id: &str) {
        let failed = |emit: &Emit| emit(Input::OpenFailed { id: id.to_string() });
        let Some(conn) = self.connection(id) else { return failed(&self.emit) };
        if conn.StartAsync().and_then(|op| op.join()).is_err() {
            return failed(&self.emit);
        }
        let Ok(op) = conn.OpenAsync() else { return failed(&self.emit) };
        let emit = self.emit.clone();
        let key = id.to_string();
        let handler = AsyncOperationCompletedHandler::new(
            move |op: windows::core::Ref<windows::Foundation::IAsyncOperation<AudioPlaybackConnectionOpenResult>>,
                  status: AsyncStatus| {
                let ok = status == AsyncStatus::Completed
                    && op
                        .as_ref()
                        .and_then(|o| o.GetResults().ok())
                        .and_then(|r| r.Status().ok())
                        .is_some_and(|s| s == AudioPlaybackConnectionOpenResultStatus::Success);
                emit(if ok { Input::Opened { id: key.clone() } } else { Input::OpenFailed { id: key.clone() } });
                Ok(())
            },
        );
        if op.SetCompleted(&handler).is_err() {
            failed(&self.emit);
        }
    }
}

fn watch_devices(emit: Emit) -> Option<DeviceWatcher> {
    let selector = AudioPlaybackConnection::GetDeviceSelector().ok()?;
    let watcher = DeviceInformation::CreateWatcherAqsFilter(&selector).ok()?;
    let added = emit.clone();
    watcher
        .Added(&TypedEventHandler::new(move |_, info: windows::core::Ref<DeviceInformation>| {
            if let Some(info) = info.as_ref() {
                added(Input::DeviceAdded { id: info.Id()?.to_string_lossy(), name: info.Name()?.to_string_lossy() });
            }
            Ok(())
        }))
        .ok()?;
    watcher
        .Removed(&TypedEventHandler::new(move |_, update: windows::core::Ref<DeviceInformationUpdate>| {
            if let Some(update) = update.as_ref() {
                emit(Input::DeviceRemoved { id: update.Id()?.to_string_lossy() });
            }
            Ok(())
        }))
        .ok()?;
    watcher.Start().ok()?;
    Some(watcher)
}

fn watch_radio(emit: Emit) -> Option<Radio> {
    let radios = Radio::GetRadiosAsync().and_then(|op| op.join());
    let radio = radios.ok().and_then(|list| list.into_iter().find(|r| r.Kind().is_ok_and(|k| k == RadioKind::Bluetooth)));
    let Some(radio) = radio else {
        emit(Input::Radio { on: false });
        return None;
    };
    emit(Input::Radio { on: radio.State().is_ok_and(|s| s == RadioState::On) });
    let _ = radio.StateChanged(&TypedEventHandler::new(move |sender: windows::core::Ref<Radio>, _| {
        if let Some(r) = sender.as_ref() {
            emit(Input::Radio { on: r.State()? == RadioState::On });
        }
        Ok(())
    }));
    Some(radio)
}

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub start_with_windows: bool,
    pub allow_incoming: bool,
    pub reconnect: bool,
    pub fix_silence: bool,
    #[serde(rename = "even_loudness", skip_serializing)]
    old_even_loudness: bool,
    pub last_device: Option<String>,
    pub disconnected: bool,
    pub devices: BTreeMap<String, DeviceSettings>,
    #[serde(skip_serializing_if = "RelayTuning::is_unset")]
    pub relay: RelayTuning,
    #[serde(skip_serializing_if = "CompressorTuning::is_unset")]
    pub compressor: CompressorTuning,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bluetooth_class_backup: Option<crate::speaker_class::ClassValues>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(default)]
pub struct RelayTuning {
    pub queue_ms: Option<f32>,
    pub buffer_ms: Option<f32>,
}

impl RelayTuning {
    fn is_unset(&self) -> bool {
        *self == RelayTuning::default()
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(default)]
pub struct CompressorTuning {
    pub threshold_db: Option<f32>,
    pub ratio: Option<f32>,
    pub release_ms: Option<f32>,
}

impl CompressorTuning {
    fn is_unset(&self) -> bool {
        *self == CompressorTuning::default()
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct DeviceSettings {
    pub name: String,
    #[serde(rename = "blocked", skip_serializing)]
    old_blocked: bool,
    pub volume: u8,
    pub output: Option<OutputChoice>,
    pub even_loudness: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct OutputChoice {
    pub id: String,
    pub name: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            start_with_windows: true,
            allow_incoming: true,
            reconnect: true,
            fix_silence: true,
            old_even_loudness: false,
            last_device: None,
            disconnected: false,
            devices: BTreeMap::new(),
            relay: RelayTuning::default(),
            compressor: CompressorTuning::default(),
            bluetooth_class_backup: None,
        }
    }
}

impl Default for DeviceSettings {
    fn default() -> Self {
        DeviceSettings { name: String::new(), old_blocked: false, volume: 100, output: None, even_loudness: false }
    }
}

pub fn load(path: &Path) -> Settings {
    let mut settings = read(path);
    if std::mem::take(&mut settings.old_even_loudness) {
        settings.devices.values_mut().for_each(|d| d.even_loudness = true);
    }
    for (id, device) in &mut settings.devices {
        if std::mem::take(&mut device.old_blocked) && settings.last_device.as_ref() == Some(id) {
            settings.disconnected = true;
        }
    }
    settings
}

fn read(path: &Path) -> Settings {
    let parsed = match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).ok(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Settings::default(),
        Err(_) => None,
    };
    parsed.unwrap_or_else(|| {
        let _ = std::fs::rename(path, path.with_extension("json.bad"));
        Settings::default()
    })
}

pub fn save(path: &Path, s: &Settings) -> io::Result<()> {
    use std::io::Write;
    let tmp = path.with_extension("json.tmp");
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(&serde_json::to_vec_pretty(s)?)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(tmp, path)
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).filter(|_| cfg!(windows)).unwrap_or_else(std::env::temp_dir);
    let dir = base.join("audio-sink");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("audio-sink-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn defaults_are_all_on() {
        let s = Settings::default();
        assert!(s.start_with_windows && s.allow_incoming && s.reconnect && s.fix_silence);
        assert_eq!(s.last_device, None);
        assert!(s.devices.is_empty());
    }

    #[test]
    fn save_is_atomic_and_round_trips() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("settings.json");
        let mut s = Settings::default();
        s.last_device = Some("fire".into());
        s.disconnected = true;
        s.devices.insert("fire".into(), DeviceSettings { name: "Fire TV Stick 4K".into(), volume: 70, even_loudness: true, ..Default::default() });
        save(&path, &s).unwrap();
        assert_eq!(load(&path), s);
        assert!(!dir.join("settings.json.tmp").exists());
    }

    #[test]
    fn corrupt_file_is_moved_aside() {
        let dir = temp_dir("corrupt");
        let path = dir.join("settings.json");
        fs::write(&path, "{\"start_with_").unwrap();
        assert_eq!(load(&path), Settings::default());
        assert_eq!(fs::read_to_string(dir.join("settings.json.bad")).unwrap(), "{\"start_with_");
    }

    #[test]
    fn missing_fields_take_defaults() {
        let dir = temp_dir("partial");
        let path = dir.join("settings.json");
        fs::write(&path, "{\"fix_silence\":false}").unwrap();
        let s = load(&path);
        assert!(!s.fix_silence);
        assert!(s.start_with_windows && s.allow_incoming && s.reconnect);
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_file_is_moved_aside_not_overwritten() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("unreadable");
        let path = dir.join("settings.json");
        fs::write(&path, "{\"fix_silence\":false}").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        assert_eq!(load(&path), Settings::default());
        let bad = dir.join("settings.json.bad");
        fs::set_permissions(&bad, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(fs::read_to_string(bad).unwrap(), "{\"fix_silence\":false}");
    }

    #[test]
    fn old_files_load_without_output() {
        let dir = temp_dir("old-output");
        let path = dir.join("settings.json");
        fs::write(&path, r#"{"devices":{"fire":{"name":"TV","blocked":false,"volume":70}}}"#).unwrap();
        assert_eq!(load(&path).devices["fire"].output, None);
    }

    #[test]
    fn relay_tuning_is_read_but_not_written_unless_set() {
        let dir = temp_dir("relay-tuning");
        let path = dir.join("settings.json");
        fs::write(&path, r#"{"relay":{"queue_ms":8.5,"buffer_ms":10}}"#).unwrap();
        let loaded = load(&path);
        assert_eq!((loaded.relay.queue_ms, loaded.relay.buffer_ms), (Some(8.5), Some(10.0)));
        save(&path, &Settings::default()).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("relay"));
    }

    fn loudness(s: &Settings) -> Vec<bool> {
        s.devices.values().map(|d| d.even_loudness).collect()
    }

    #[test]
    fn the_old_loudness_switch_carries_over_to_every_saved_device() {
        let path = temp_dir("old-loudness").join("settings.json");
        fs::write(&path, r#"{"even_loudness":true,"devices":{"fire":{"name":"TV"},"phone":{"name":"Phone","blocked":true}}}"#).unwrap();
        assert_eq!(loudness(&load(&path)), [true, true]);

        let mut s = load(&path);
        s.devices.get_mut("phone").unwrap().even_loudness = false;
        save(&path, &s).unwrap();
        assert_eq!(loudness(&load(&path)), [true, false], "turning one off sticks after a restart");
    }

    #[test]
    fn without_the_old_switch_devices_start_off() {
        let path = temp_dir("loudness-off").join("settings.json");
        fs::write(&path, r#"{"even_loudness":false,"devices":{"fire":{"name":"TV"}}}"#).unwrap();
        assert_eq!(loudness(&load(&path)), [false]);
    }

    #[test]
    fn only_a_turned_off_last_device_starts_disconnected() {
        let path = temp_dir("old-blocked").join("settings.json");
        for (last, disconnected) in [(r#""fire""#, true), (r#""phone""#, false), ("null", false)] {
            let old = r#"{"last_device":LAST,"devices":{"fire":{"name":"TV","blocked":true,"volume":70,"output":{"id":"hp","name":"Headphones"},"even_loudness":true},"phone":{"name":"Phone","blocked":false}}}"#;
            fs::write(&path, old.replace("LAST", last)).unwrap();
            let s = load(&path);
            assert_eq!(s.disconnected, disconnected, "{last}");
            let fire = &s.devices["fire"];
            assert_eq!((fire.volume, fire.output.as_ref().unwrap().id.as_str(), fire.even_loudness), (70, "hp", true));
        }
    }

    #[test]
    fn connecting_again_after_the_update_sticks() {
        let path = temp_dir("old-blocked-saved").join("settings.json");
        fs::write(&path, r#"{"last_device":"fire","devices":{"fire":{"name":"TV","blocked":true}}}"#).unwrap();
        let mut s = load(&path);
        s.disconnected = false;
        save(&path, &s).unwrap();
        assert!(!load(&path).disconnected);
    }

    #[test]
    fn compressor_tuning_is_read_but_not_written_unless_set() {
        let dir = temp_dir("compressor-tuning");
        let path = dir.join("settings.json");
        fs::write(&path, r#"{"compressor":{"threshold_db":-30,"ratio":2,"release_ms":800}}"#).unwrap();
        let loaded = load(&path);
        assert_eq!(
            (loaded.compressor.threshold_db, loaded.compressor.ratio, loaded.compressor.release_ms),
            (Some(-30.0), Some(2.0), Some(800.0))
        );
        save(&path, &Settings::default()).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("compressor"));
    }

    #[test]
    fn the_bluetooth_class_backup_is_only_written_when_set() {
        let dir = temp_dir("class-backup");
        let path = dir.join("settings.json");
        save(&path, &Settings::default()).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("bluetooth_class_backup"));
        let original = crate::speaker_class::ClassValues { major: None, minor: None };
        save(&path, &Settings { bluetooth_class_backup: Some(original), ..Settings::default() }).unwrap();
        assert_eq!(load(&path).bluetooth_class_backup, Some(original));
    }

    #[test]
    fn missing_file_gives_defaults() {
        let dir = temp_dir("missing");
        assert_eq!(load(&dir.join("settings.json")), Settings::default());
    }
}

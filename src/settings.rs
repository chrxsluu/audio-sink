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
    pub last_device: Option<String>,
    pub devices: BTreeMap<String, DeviceSettings>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct DeviceSettings {
    pub name: String,
    pub blocked: bool,
    pub volume: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            start_with_windows: true,
            allow_incoming: true,
            reconnect: true,
            fix_silence: true,
            last_device: None,
            devices: BTreeMap::new(),
        }
    }
}

impl Default for DeviceSettings {
    fn default() -> Self {
        DeviceSettings { name: String::new(), blocked: false, volume: 100 }
    }
}

pub fn load(path: &Path) -> Settings {
    let Ok(bytes) = std::fs::read(path) else { return Settings::default() };
    match serde_json::from_slice(&bytes) {
        Ok(s) => s,
        Err(_) => {
            let _ = std::fs::rename(path, path.with_extension("json.bad"));
            Settings::default()
        }
    }
}

pub fn save(path: &Path, s: &Settings) -> io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(s)?)?;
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
        s.devices.insert("fire".into(), DeviceSettings { name: "Fire TV Stick 4K".into(), blocked: true, volume: 70 });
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

    #[test]
    fn missing_file_gives_defaults() {
        let dir = temp_dir("missing");
        assert_eq!(load(&dir.join("settings.json")), Settings::default());
    }
}

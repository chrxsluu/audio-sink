use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

const ASSET: &str = "audio-sink.exe";
const TRUSTED_HOSTS: [&str; 3] = ["github.com", "release-assets.githubusercontent.com", "objects.githubusercontent.com"];

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Failed,
    Installing(Release, u8),
    InstallFailed(Release),
}

fn triple(s: &str) -> Option<(u32, u32, u32)> {
    let mut parts = s.split('.').map(|p| p.parse::<u32>().ok());
    let t = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(t)
}

pub fn parse_latest(body: &str) -> Option<Release> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let version = v["tag_name"].as_str()?.strip_prefix('v')?;
    triple(version)?;
    let url = v["html_url"].as_str()?;
    if url != format!("https://github.com/chrxsluu/audio-sink/releases/tag/v{version}") {
        return None;
    }
    let asset = v["assets"].as_array()?.iter().find(|a| a["name"] == ASSET)?;
    let sha256 = asset["digest"].as_str()?.strip_prefix("sha256:")?.to_ascii_lowercase();
    let size = asset["size"].as_u64().filter(|&n| n > 0)?;
    (sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| Release { version: version.into(), sha256, size })
}

pub fn download_url(version: &str) -> String {
    format!("https://github.com/chrxsluu/audio-sink/releases/download/v{version}/{ASSET}")
}

pub fn trusted(url: &str) -> Option<(&str, &str)> {
    let rest = url.strip_prefix("https://")?;
    let slash = rest.find('/')?;
    let (host, path) = rest.split_at(slash);
    (TRUSTED_HOSTS.contains(&host) && path.len() > 1).then_some((host, path))
}

pub fn verify(release: &Release, len: u64, sha256: &[u8; 32]) -> Result<(), String> {
    if len != release.size {
        return Err(format!("got {len} of {} bytes", release.size));
    }
    let hex: String = sha256.iter().map(|b| format!("{b:02x}")).collect();
    if hex != release.sha256 {
        return Err("sha256 mismatch".into());
    }
    Ok(())
}

pub fn aside(exe: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(exe.file_name().unwrap_or_default());
    name.push(".");
    name.push(suffix);
    exe.with_file_name(name)
}

pub fn swap_in(exe: &Path) -> io::Result<()> {
    let (old, new) = (aside(exe, "old"), aside(exe, "new"));
    let _ = std::fs::remove_file(&old);
    std::fs::rename(exe, &old)?;
    if let Err(e) = std::fs::rename(&new, exe) {
        let _ = std::fs::rename(&old, exe);
        return Err(e);
    }
    Ok(())
}

pub fn swap_back(exe: &Path) -> io::Result<()> {
    let _ = std::fs::rename(exe, aside(exe, "new"));
    std::fs::rename(aside(exe, "old"), exe)
}

pub fn remove_leftovers(exe: &Path) -> bool {
    let cleared = ["old", "new"].map(|s| {
        let p = aside(exe, s);
        !p.exists() || std::fs::remove_file(&p).is_ok()
    });
    cleared.iter().all(|&c| c)
}

pub fn newer(current: &str, latest: &str) -> bool {
    matches!((triple(current), triple(latest)), (Some(c), Some(l)) if l > c)
}

pub fn finish(prev: &UpdateState, manual: bool, current: &str, latest: Option<&Release>) -> UpdateState {
    if matches!(prev, UpdateState::Installing(..)) {
        return prev.clone();
    }
    match latest {
        Some(r) if newer(current, &r.version) => UpdateState::Available(r.clone()),
        Some(_) => UpdateState::UpToDate,
        None if manual => UpdateState::Failed,
        None if *prev == UpdateState::Checking => UpdateState::Idle,
        None => prev.clone(),
    }
}

pub fn next_check(ok: bool) -> Duration {
    Duration::from_secs(if ok { 24 * 3600 } else { 3600 })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = r#"{"tag_name":"v1.3.0","html_url":"https://github.com/chrxsluu/audio-sink/releases/tag/v1.3.0","assets":[{"name":"audio-sink.exe","size":11286016,"digest":"sha256:57808C0AEFB265CF2C29AE85BD4618C4480AF4FA9D4F31EA3200A3E77C94B962"}]}"#;
    const DIGEST: &str = "57808c0aefb265cf2c29ae85bd4618c4480af4fa9d4f31ea3200a3e77c94b962";

    #[test]
    fn a_release_reply_parses() {
        assert_eq!(parse_latest(BODY), Some(Release { version: "1.3.0".into(), sha256: DIGEST.into(), size: 11286016 }));
    }

    #[test]
    fn malformed_replies_are_no_update() {
        for body in ["", "<html>sign in to Wi-Fi</html>", r#"{"message":"Not Found"}"#,
                     r#"{"tag_name":"v1.3.0-beta","html_url":"https://github.com/chrxsluu/audio-sink/releases/tag/v1.3.0-beta"}"#,
                     r#"{"tag_name":"1.3","html_url":"https://github.com/chrxsluu/audio-sink/releases/tag/1.3"}"#] {
            assert_eq!(parse_latest(body), None, "{body}");
        }
    }

    #[test]
    fn a_foreign_url_is_rejected() {
        assert_eq!(parse_latest(r#"{"tag_name":"v9.0.0","html_url":"https://evil.example/releases/"}"#), None);
        assert_eq!(parse_latest(r#"{"tag_name":"v9.0.0","html_url":"https://github.com/someone/else/releases/tag/v9.0.0"}"#), None);
        for url in ["releases/../../x", "releases/tag/v9.0.0?x=1", "releases/tag/v9.0.0#x", "releases/tag/v8.0.0"] {
            let body = format!(r#"{{"tag_name":"v9.0.0","html_url":"https://github.com/chrxsluu/audio-sink/{url}"}}"#);
            assert_eq!(parse_latest(&body), None, "{url}");
        }
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(newer("1.9.0", "1.10.0"));
        assert!(newer("1.99.99", "2.0.0"));
        assert!(!newer("1.2.0", "1.2.0"));
        assert!(!newer("1.3.0", "1.2.9"));
        assert!(!newer("1.2.0", "junk"));
    }

    #[test]
    fn a_check_result_sets_the_state() {
        let r = parse_latest(BODY).unwrap();
        assert_eq!(finish(&UpdateState::Idle, false, "1.2.0", Some(&r)), UpdateState::Available(r.clone()));
        assert_eq!(finish(&UpdateState::Checking, true, "1.3.0", Some(&r)), UpdateState::UpToDate);
        assert_eq!(finish(&UpdateState::Checking, true, "1.2.0", None), UpdateState::Failed);
    }

    #[test]
    fn a_failed_auto_check_stays_quiet() {
        let r = parse_latest(BODY).unwrap();
        assert_eq!(finish(&UpdateState::Available(r.clone()), false, "1.2.0", None), UpdateState::Available(r));
        assert_eq!(finish(&UpdateState::Checking, false, "1.2.0", None), UpdateState::Idle);
    }

    fn release_with(asset: &str) -> String {
        format!(r#"{{"tag_name":"v1.3.0","html_url":"https://github.com/chrxsluu/audio-sink/releases/tag/v1.3.0","assets":[{asset}]}}"#)
    }

    #[test]
    fn a_release_without_a_verified_exe_is_not_offered() {
        let hex63 = &DIGEST[..63];
        for asset in [String::new(),
                      format!(r#"{{"name":"audio-sink.zip","size":5,"digest":"sha256:{DIGEST}"}}"#),
                      r#"{"name":"audio-sink.exe","size":5}"#.into(),
                      format!(r#"{{"name":"audio-sink.exe","size":5,"digest":"sha1:{DIGEST}"}}"#),
                      format!(r#"{{"name":"audio-sink.exe","size":5,"digest":"sha256:{hex63}"}}"#),
                      format!(r#"{{"name":"audio-sink.exe","size":0,"digest":"sha256:{DIGEST}"}}"#)] {
            assert_eq!(parse_latest(&release_with(&asset)), None, "{asset}");
        }
    }

    #[test]
    fn only_github_https_is_trusted() {
        assert_eq!(trusted(&download_url("1.5.0")), Some(("github.com", "/chrxsluu/audio-sink/releases/download/v1.5.0/audio-sink.exe")));
        assert_eq!(trusted("https://release-assets.githubusercontent.com/x?sig=a%2Fb&se=1"), Some(("release-assets.githubusercontent.com", "/x?sig=a%2Fb&se=1")));
        for url in ["http://github.com/x", "https://github.com.evil.example/x", "https://evil.example/github.com/x",
                    "https://github.com@evil.example/x", "https://github.com:8443/x", "https://github.com", "ftp://github.com/x"] {
            assert_eq!(trusted(url), None, "{url}");
        }
    }

    #[test]
    fn a_short_or_wrong_download_is_refused() {
        let abc = Release { version: "1.3.0".into(), size: 3,
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into() };
        let digest: [u8; 32] = std::array::from_fn(|i| u8::from_str_radix(&abc.sha256[2 * i..2 * i + 2], 16).unwrap());
        assert_eq!(verify(&abc, 3, &digest), Ok(()));
        assert_eq!(verify(&abc, 2, &digest), Err("got 2 of 3 bytes".into()));
        assert_eq!(verify(&abc, 3, &[0; 32]), Err("sha256 mismatch".into()));
    }

    #[test]
    fn a_check_during_an_update_keeps_its_progress() {
        let r = parse_latest(BODY).unwrap();
        let installing = UpdateState::Installing(r.clone(), 40);
        for (manual, latest) in [(false, Some(&r)), (false, None), (true, None)] {
            assert_eq!(finish(&installing, manual, "1.2.0", latest), installing);
        }
    }

    fn exe_dir(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("audio-sink-{test}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn read(p: &Path) -> String {
        std::fs::read_to_string(p).unwrap()
    }

    #[test]
    fn a_swap_puts_the_new_exe_in_place() {
        let dir = exe_dir("swap");
        let exe = dir.join("audio-sink.exe");
        std::fs::write(&exe, "old").unwrap();
        std::fs::write(aside(&exe, "new"), "new").unwrap();
        swap_in(&exe).unwrap();
        assert_eq!((read(&exe), read(&aside(&exe, "old"))), ("new".into(), "old".into()));
        assert!(!aside(&exe, "new").exists());
        swap_back(&exe).unwrap();
        assert_eq!(read(&exe), "old");
        assert!(remove_leftovers(&exe));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    }

    #[test]
    fn an_unremovable_old_exe_does_not_stop_the_new_one_going() {
        let dir = exe_dir("leftovers-both");
        let exe = dir.join("audio-sink.exe");
        let old = aside(&exe, "old");
        std::fs::create_dir_all(old.join("locked")).unwrap();
        std::fs::write(aside(&exe, "new"), "new").unwrap();
        assert!(!remove_leftovers(&exe));
        assert!(!aside(&exe, "new").exists());
    }

    #[test]
    fn a_failed_swap_puts_the_old_exe_back() {
        let dir = exe_dir("failed-swap");
        let exe = dir.join("audio-sink.exe");
        std::fs::write(&exe, "old").unwrap();
        assert!(swap_in(&exe).is_err());
        assert_eq!(read(&exe), "old");
        assert!(!aside(&exe, "old").exists());
    }

    #[test]
    fn a_rollback_restores_the_old_exe_even_if_the_new_one_is_gone() {
        let dir = exe_dir("rollback-missing-exe");
        let exe = dir.join("audio-sink.exe");
        std::fs::write(aside(&exe, "old"), "old").unwrap();
        swap_back(&exe).unwrap();
        assert_eq!(read(&exe), "old");
    }

    #[test]
    fn a_stale_old_exe_does_not_block_the_swap() {
        let dir = exe_dir("stale-old");
        let exe = dir.join("audio-sink.exe");
        std::fs::write(&exe, "old").unwrap();
        std::fs::write(aside(&exe, "old"), "older").unwrap();
        std::fs::write(aside(&exe, "new"), "new").unwrap();
        swap_in(&exe).unwrap();
        assert_eq!((read(&exe), read(&aside(&exe, "old"))), ("new".into(), "old".into()));
    }

    #[test]
    fn a_failed_auto_check_retries_sooner() {
        assert_eq!(next_check(true), Duration::from_secs(24 * 3600));
        assert_eq!(next_check(false), Duration::from_secs(3600));
    }
}

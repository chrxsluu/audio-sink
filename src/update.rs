use std::time::Duration;

const RELEASE_PAGE: &str = "https://github.com/chrxsluu/audio-sink/releases/tag/v";

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub url: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Failed,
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
    (url == format!("{RELEASE_PAGE}{version}")).then(|| Release { version: version.into(), url: url.into() })
}

pub fn newer(current: &str, latest: &str) -> bool {
    matches!((triple(current), triple(latest)), (Some(c), Some(l)) if l > c)
}

pub fn finish(prev: &UpdateState, manual: bool, current: &str, latest: Option<&Release>) -> UpdateState {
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

    const BODY: &str = r#"{"tag_name":"v1.3.0","html_url":"https://github.com/chrxsluu/audio-sink/releases/tag/v1.3.0","assets":[]}"#;

    #[test]
    fn a_release_reply_parses() {
        assert_eq!(parse_latest(BODY), Some(Release { version: "1.3.0".into(), url: "https://github.com/chrxsluu/audio-sink/releases/tag/v1.3.0".into() }));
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

    #[test]
    fn a_failed_auto_check_retries_sooner() {
        assert_eq!(next_check(true), Duration::from_secs(24 * 3600));
        assert_eq!(next_check(false), Duration::from_secs(3600));
    }
}

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClassValues {
    pub major: Option<u32>,
    pub minor: Option<u32>,
}

pub const SPEAKER: ClassValues = ClassValues { major: Some(4), minor: Some(5) };

const FLAG: &str = "--set-bluetooth-class";
const MISSING: &str = "none";

pub fn is_speaker(values: ClassValues) -> bool {
    values == SPEAKER
}

pub fn helper_args(target: ClassValues) -> Vec<String> {
    let field = |v: Option<u32>| v.map_or_else(|| MISSING.to_string(), |v| v.to_string());
    vec![FLAG.to_string(), field(target.major), field(target.minor)]
}

pub fn parse_helper_args(args: &[String]) -> Option<ClassValues> {
    let [flag, major, minor] = args else { return None };
    let field = |v: &str, max: u32| match v {
        MISSING => Some(None),
        _ if v.bytes().all(|b| b.is_ascii_digit()) => v.parse().ok().filter(|n| *n <= max).map(Some),
        _ => None,
    };
    (flag == FLAG).then_some(())?;
    Some(ClassValues { major: field(major, 0x1F)?, minor: field(minor, 0x3F)? })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_audio_loudspeaker_counts_as_a_speaker() {
        assert!(is_speaker(SPEAKER));
        assert!(!is_speaker(ClassValues::default()));
        assert!(!is_speaker(ClassValues { major: Some(1), minor: Some(1) }));
        assert!(!is_speaker(ClassValues { major: Some(4), minor: Some(6) }));
    }

    #[test]
    fn helper_arguments_round_trip_including_missing_values() {
        for target in [SPEAKER, ClassValues::default(), ClassValues { major: Some(1), minor: None }] {
            assert_eq!(parse_helper_args(&helper_args(target)), Some(target));
        }
    }

    #[test]
    fn ordinary_launches_are_not_helper_calls() {
        assert_eq!(parse_helper_args(&[]), None);
        assert_eq!(parse_helper_args(&["--minimized".to_string()]), None);
        assert_eq!(parse_helper_args(&["--set-bluetooth-class".to_string(), "4".to_string()]), None);
        let out_of_range = ["--set-bluetooth-class", "32", "5"].map(String::from);
        assert_eq!(parse_helper_args(&out_of_range), None);
        let signed = ["--set-bluetooth-class", "+4", "5"].map(String::from);
        assert_eq!(parse_helper_args(&signed), None);
    }
}

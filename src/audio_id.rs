const NULL_GUID: &str = "{00000000-0000-0000-0000-000000000000}";

pub fn endpoint_guid(session_identifier: &str) -> Option<&str> {
    let lower = session_identifier.to_ascii_lowercase();
    let marker = lower.rfind("%b{")?;
    let guid = &session_identifier[marker + 2..];
    (guid.len() == 38 && guid.ends_with('}') && !guid.eq_ignore_ascii_case(NULL_GUID)).then_some(guid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_guid_parsing() {
        let guid = "{0FA0B8C6-6B2A-4C67-9D31-1A2B3C4D5E6F}";
        assert_eq!(endpoint_guid(&format!("{{0.0.0.00000000}}.{{abc}}|#%b{guid}")), Some(guid));
        assert_eq!(endpoint_guid(&format!("x|#%B{guid}")), Some(guid));
        assert_eq!(endpoint_guid("x|#%b{00000000-0000-0000-0000-000000000000}"), None);
        assert_eq!(endpoint_guid("x|#{0FA0B8C6-6B2A-4C67-9D31-1A2B3C4D5E6F}"), None);
        assert_eq!(endpoint_guid("x|#%b{0FA0B8C6-6B2A-4C67-9D31-1A2B3C4D5E6}"), None);
        assert_eq!(endpoint_guid(&format!("%b{{11111111-1111-1111-1111-111111111111}}|%b{guid}")), Some(guid));
    }
}

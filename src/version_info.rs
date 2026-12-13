fn pad(b: &mut Vec<u8>) {
    b.resize(b.len().next_multiple_of(4), 0);
}

fn utf16z(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

fn node(key: &str, text: bool, value: &[u8], value_len: usize, children: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0u8; 6];
    b.extend(utf16z(key));
    pad(&mut b);
    b.extend(value);
    for child in children {
        pad(&mut b);
        b.extend(child);
    }
    let header = [b.len() as u16, value_len as u16, u16::from(text)];
    b[..6].copy_from_slice(&header.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>());
    b
}

fn string(key: &str, value: &str) -> Vec<u8> {
    node(key, true, &utf16z(value), value.encode_utf16().count() + 1, &[])
}

pub fn data(version: &str) -> Vec<u8> {
    let mut parts = version.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    let (major, minor, patch) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    let (ms, ls) = ((major << 16) | minor, patch << 16);
    let fixed: Vec<u8> = [0xFEEF_04BD, 0x0001_0000, ms, ls, ms, ls, 0x3F, 0, 0x0004_0004, 1, 0, 0, 0]
        .iter()
        .flat_map(|v: &u32| v.to_le_bytes())
        .collect();
    let strings = [
        ("CompanyName", "audio-sink"),
        ("FileDescription", "audio-sink"),
        ("FileVersion", version),
        ("InternalName", "audio-sink"),
        ("LegalCopyright", "MIT licence"),
        ("OriginalFilename", "audio-sink.exe"),
        ("ProductName", "audio-sink"),
        ("ProductVersion", version),
    ]
    .map(|(k, v)| string(k, v));
    let table = node("040904b0", true, &[], 0, &strings);
    let string_info = node("StringFileInfo", true, &[], 0, &[table]);
    let translation = node("Translation", false, &0x04b0_0409u32.to_le_bytes(), 4, &[]);
    let var_info = node("VarFileInfo", true, &[], 0, &[translation]);
    node("VS_VERSION_INFO", false, &fixed, fixed.len(), &[string_info, var_info])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
        hay.windows(needle.len()).position(|w| w == needle)
    }

    #[test]
    fn the_exe_names_itself_audio_sink_with_its_version() {
        let block = data("1.2.3");
        assert_eq!(u16::from_le_bytes([block[0], block[1]]) as usize, block.len());
        let fixed = find(&block, &0xFEEF_04BDu32.to_le_bytes()).expect("fixed file info");
        let word = |at: usize| u32::from_le_bytes(block[fixed + at..fixed + at + 4].try_into().unwrap());
        assert_eq!((word(8), word(12)), ((1 << 16) | 2, 3 << 16));
        for text in ["FileDescription", "ProductName", "audio-sink", "1.2.3", "audio-sink.exe"] {
            assert!(find(&block, &utf16(text)).is_some(), "{text}");
        }
    }
}

const WAVE_CENTER: (f32, f32) = (38.0, 32.0);
const CROSS_CENTER: (f32, f32) = (16.0, 32.0);
const CROSS_REACH: f32 = 10.5;
const WAVES: [(f32, u8); 3] = [(13.0, 4), (21.0, 2), (29.0, 1)];

fn speaker(x: f32, y: f32) -> bool {
    let dy = (y - WAVE_CENTER.1).abs();
    let body = (45.0..53.0).contains(&x) && dy <= 6.0;
    let cone = (34.0..45.0).contains(&x) && dy <= 16.0 - (x - 34.0) * 10.0 / 11.0;
    body || cone
}

fn lit(level: u8, px: usize, py: usize) -> bool {
    match level {
        4 => true,
        2 => (px + py) % 2 == 0,
        _ => px % 2 == 0 && py % 2 == 0,
    }
}

pub fn ink(size: usize, waves: bool) -> Vec<bool> {
    let unit = 64.0 / size as f32;
    let small = size < 48;
    let half_stroke = if small { 0.55 * unit } else { 2.0f32.max(0.75 * unit) };
    let waves_shown = if small { &WAVES[..2] } else { &WAVES[..] };
    (0..size * size)
        .map(|i| {
            let (px, py) = (i % size, i / size);
            let folded = py.min(size - 1 - py);
            let (x, y) = ((px as f32 + 0.5) * unit, (py as f32 + 0.5) * unit);
            if speaker(x, y) {
                return true;
            }
            let (dx, dy) = (WAVE_CENTER.0 - x, y - WAVE_CENTER.1);
            if !waves || x >= 32.0 || dy.abs() > dx * 1.15 {
                return false;
            }
            let r = (dx * dx + dy * dy).sqrt();
            waves_shown.iter().any(|(radius, level)| (r - radius).abs() <= half_stroke && lit(*level, px, folded))
        })
        .collect()
}

pub fn muted(size: usize) -> Vec<bool> {
    let unit = 64.0 / size as f32;
    let mut mark = ink(size, false);
    for (i, px) in mark.iter_mut().enumerate() {
        let dx = (((i % size) as f32 + 0.5) * unit - CROSS_CENTER.0).abs();
        let dy = (((i / size) as f32 + 0.5) * unit - CROSS_CENTER.1).abs();
        *px |= dx.max(dy) < CROSS_REACH && (dx - dy).abs() < 0.5 * unit;
    }
    mark
}

pub fn tray_ink(light_taskbar: bool) -> [u8; 3] {
    if light_taskbar { [0; 3] } else { [255; 3] }
}

pub fn app_rgba(size: usize) -> Vec<u8> {
    let mark = ink(size, true);
    let edge = size >= 48;
    let mut rgba = vec![0u8; size * size * 4];
    for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
        let (x, y) = (i % size, i / size);
        let (fx, fy) = (x.min(size - 1 - x), y.min(size - 1 - y));
        let on_edge = edge && (fx == 1 || fy == 1) && (fx + fy) % 3 == 0;
        let white = mark[i] || on_edge;
        px.copy_from_slice(if white { &[255, 255, 255, 255] } else { &[0, 0, 0, 255] });
    }
    rgba
}

fn dib(size: usize, rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for v in [40u32, size as u32, 2 * size as u32] {
        out.extend(v.to_le_bytes());
    }
    out.extend(1u16.to_le_bytes());
    out.extend(32u16.to_le_bytes());
    out.extend([0u8; 24]);
    for row in (0..size).rev() {
        for px in rgba[row * size * 4..(row + 1) * size * 4].chunks_exact(4) {
            out.extend([px[2], px[1], px[0], px[3]]);
        }
    }
    out.extend(vec![0u8; size.div_ceil(32) * 4 * size]);
    out
}

pub fn resource(out: &mut Vec<u8>, kind: u16, id: u16, flags: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    for v in [0xFFFFu16, kind, 0xFFFF, id] {
        out.extend(v.to_le_bytes());
    }
    out.extend(0u32.to_le_bytes());
    out.extend(flags.to_le_bytes());
    out.extend(0x0409u16.to_le_bytes());
    out.extend([0u8; 8]);
    out.extend(data);
    out.resize(out.len().next_multiple_of(4), 0);
}

pub fn windows_resource(sizes: &[usize]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend([0u8, 0, 0, 0, 32, 0, 0, 0, 0xFF, 0xFF, 0, 0, 0xFF, 0xFF, 0, 0]);
    out.extend([0u8; 16]);
    let mut group = Vec::new();
    group.extend([0u16, 1, sizes.len() as u16].iter().flat_map(|v| v.to_le_bytes()));
    for (n, &size) in sizes.iter().enumerate() {
        let image = dib(size, &app_rgba(size));
        let id = n as u16 + 1;
        resource(&mut out, 3, id, 0x1010, &image);
        let side = if size >= 256 { 0 } else { size as u8 };
        group.extend([side, side, 0, 0]);
        group.extend(1u16.to_le_bytes());
        group.extend(32u16.to_le_bytes());
        group.extend((image.len() as u32).to_le_bytes());
        group.extend(id.to_le_bytes());
    }
    resource(&mut out, 14, 1, 0x1030, &group);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(mask: &[bool], size: usize, keep: impl Fn(f32, f32) -> bool) -> usize {
        (0..size * size).filter(|i| mask[*i] && keep((i % size) as f32 * 64.0 / size as f32, (i / size) as f32 * 64.0 / size as f32)).count()
    }

    fn entries(res: &[u8]) -> Vec<(u16, u16, Vec<u8>)> {
        let (mut at, mut found) = (0, vec![]);
        while at < res.len() {
            let word = |o: usize| u32::from_le_bytes(res[at + o..at + o + 4].try_into().unwrap()) as usize;
            let half = |o: usize| u16::from_le_bytes(res[at + o..at + o + 2].try_into().unwrap());
            let (size, header) = (word(0), word(4));
            found.push((half(10), half(14), res[at + header..at + header + size].to_vec()));
            at = (at + header + size).next_multiple_of(4);
        }
        found
    }

    #[test]
    fn the_tray_mark_contrasts_with_the_taskbar() {
        assert_eq!((tray_ink(true), tray_ink(false)), ([0; 3], [255; 3]));
    }

    #[test]
    fn the_resource_groups_every_size_under_icon_one() {
        let sizes = [16, 32, 256];
        let found = entries(&windows_resource(&sizes));
        assert_eq!(found[0], (0, 0, vec![]));
        let (kind, id, group) = found.last().unwrap();
        assert_eq!((*kind, *id), (14, 1));
        assert_eq!(u16::from_le_bytes([group[4], group[5]]), 3);
        for (n, size) in sizes.iter().enumerate() {
            let entry = &group[6 + n * 14..6 + (n + 1) * 14];
            assert_eq!(entry[0], if *size == 256 { 0 } else { *size as u8 });
            let bytes = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
            let image_id = u16::from_le_bytes([entry[12], entry[13]]);
            let image = found.iter().find(|(k, i, _)| *k == 3 && *i == image_id).unwrap();
            assert_eq!(image.2.len(), bytes);
        }
    }

    #[test]
    fn every_size_mirrors_top_to_bottom() {
        for size in [16, 20, 24, 32, 40, 48, 64, 256] {
            for waves in [false, true] {
                let mask = ink(size, waves);
                let flipped = (0..size * size).all(|i| mask[i] == mask[(size - 1 - i / size) * size + i % size]);
                assert!(flipped, "ink {size} waves {waves}");
            }
            let rgba = app_rgba(size);
            let px = |x: usize, y: usize| &rgba[(y * size + x) * 4..(y * size + x) * 4 + 4];
            assert!((0..size).all(|y| (0..size).all(|x| px(x, y) == px(x, size - 1 - y))), "tile {size}");
        }
    }

    #[test]
    fn the_speaker_faces_left_and_sits_on_the_right() {
        let mask = ink(64, false);
        assert!(count(&mask, 64, |x, _| x < 30.0) == 0);
        assert!(count(&mask, 64, |x, _| x >= 30.0) > 200);
    }

    #[test]
    fn muted_keeps_the_speaker_and_crosses_out_the_waves() {
        for size in [16, 20, 24, 32] {
            let (mask, idle) = (muted(size), ink(size, false));
            let lit = |x: usize, y: usize| mask[y * size + x];
            assert!((0..size * size).all(|i| mask[i] || !idle[i]), "speaker whole at {size}");
            let cross: Vec<(usize, usize)> = (0..size * size).filter(|i| mask[*i] && !idle[*i]).map(|i| (i % size, i / size)).collect();
            let (left, right) = (cross.iter().map(|p| p.0).min().unwrap(), cross.iter().map(|p| p.0).max().unwrap());
            let (top, bottom) = (cross.iter().map(|p| p.1).min().unwrap(), cross.iter().map(|p| p.1).max().unwrap());
            assert!(lit(left, top) && lit(right, top) && lit(left, bottom) && lit(right, bottom), "four arms at {size}");
            assert!(right - left >= 5 && !lit((left + right) / 2, top), "open at {size}");
            assert!((0..size).all(|y| !lit(right + 1, y)), "clear of the speaker at {size}");
        }
    }

    #[test]
    fn waves_fade_as_they_arrive() {
        let mask = ink(64, true);
        let ring = |from: f32, to: f32| {
            let n = count(&mask, 64, |x, y| x < 30.0 && (from..to).contains(&((x - 38.0).powi(2) + (y - 32.0).powi(2)).sqrt()));
            n as f32 / (to - from)
        };
        let (near, middle, far) = (ring(11.0, 15.0), ring(19.0, 23.0), ring(27.0, 31.0));
        assert!(near > middle && middle > far && far > 0.0, "{near} {middle} {far}");
    }
}

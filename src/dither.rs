const BAYER: [u8; 64] = [
    0, 32, 8, 40, 2, 34, 10, 42, 48, 16, 56, 24, 50, 18, 58, 26, 12, 44, 4, 36, 14, 46, 6, 38, 60, 28, 52, 20, 62, 30,
    54, 22, 3, 35, 11, 43, 1, 33, 9, 41, 51, 19, 59, 27, 49, 17, 57, 25, 15, 47, 7, 39, 13, 45, 5, 37, 63, 31, 55, 23,
    61, 29, 53, 21,
];

pub const HISTORY_COLUMNS: usize = 170;
const RANGE_DB: f32 = 60.0;

fn loudness(peak: f32) -> f32 {
    if peak <= 0.0 {
        return 0.0;
    }
    ((20.0 * peak.log10() + RANGE_DB) / RANGE_DB).clamp(0.0, 1.0)
}

pub fn history_mask(levels: &[f32], width: usize, height: usize) -> Vec<bool> {
    let mut mask = vec![false; width * height];
    let shown = &levels[levels.len().saturating_sub(width)..];
    let offset = width - shown.len();
    for x in offset..width {
        let level = loudness(shown[x - offset]);
        let cells = level * height as f32;
        let full = cells.floor() as usize;
        for y in 0..height {
            let from_bottom = height - 1 - y;
            let threshold = (BAYER[(y % 8) * 8 + x % 8] as f32 + 0.5) / 64.0;
            mask[y * width + x] = from_bottom < full || (from_bottom == full && cells - full as f32 > threshold);
        }
        if full == 0 && cells < 0.5 {
            mask[(height - 1) * width + x] = x % 2 == 0;
        }
    }
    mask
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_newest_is_rightmost_and_louder_is_taller() {
        let (w, h) = (10, 8);
        let mut levels = vec![0.0; 9];
        levels.push(1.0);
        let mask = history_mask(&levels, w, h);
        assert!((0..h).all(|y| mask[y * w + w - 1]));
        let column = |x: usize, m: &[bool]| (0..h).filter(|y| m[y * w + x]).count();
        let ramp = history_mask(&[0.01, 0.1, 1.0], w, h);
        assert!(column(7, &ramp) < column(8, &ramp) && column(8, &ramp) < column(9, &ramp));
    }

    #[test]
    fn history_silence_is_a_dotted_floor() {
        let (w, h) = (10, 8);
        let mask = history_mask(&[0.0; 10], w, h);
        assert!((0..h - 1).all(|y| (0..w).all(|x| !mask[y * w + x])));
        assert_eq!((0..w).filter(|x| mask[(h - 1) * w + x]).count(), w / 2);
    }

    #[test]
    fn quiet_sound_still_rises_above_the_floor() {
        let (w, h) = (10, 8);
        let column = |level: f32| {
            let mask = history_mask(&[level], w, h);
            (0..h).filter(|y| mask[y * w + w - 1]).count()
        };
        assert!(column(0.02) >= 3, "{}", column(0.02));
        assert!(column(0.2) > column(0.02));
        assert!(column(0.0005) <= 1);
    }

    #[test]
    fn unmeasured_columns_stay_dark() {
        let (w, h) = (10, 8);
        let mask = history_mask(&[1.0], w, h);
        assert!((0..h).all(|y| mask[y * w + 9]));
        assert!((0..h).all(|y| (0..9).all(|x| !mask[y * w + x])));
    }

}

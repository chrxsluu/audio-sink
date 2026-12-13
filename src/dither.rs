const BAYER: [u8; 64] = [
    0, 32, 8, 40, 2, 34, 10, 42, 48, 16, 56, 24, 50, 18, 58, 26, 12, 44, 4, 36, 14, 46, 6, 38, 60, 28, 52, 20, 62, 30,
    54, 22, 3, 35, 11, 43, 1, 33, 9, 41, 51, 19, 59, 27, 49, 17, 57, 25, 15, 47, 7, 39, 13, 45, 5, 37, 63, 31, 55, 23,
    61, 29, 53, 21,
];

pub fn meter_mask(width: usize, height: usize, level: f32, t: f32) -> Vec<bool> {
    let mut mask = vec![false; width * height];
    if level <= 0.0 || width == 0 {
        return mask;
    }
    for y in 0..height {
        for x in 0..width {
            let v = level * ((1.0 - x as f32 / width as f32) + 0.18 * (x as f32 / 6.0 + t).sin());
            let threshold = (BAYER[(y % 8) * 8 + x % 8] as f32 + 0.5) / 64.0;
            mask[y * width + x] = v > threshold;
        }
    }
    mask
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meter_silent_is_dark() {
        for t in [0.0, 1.3, 7.9] {
            assert!(meter_mask(170, 9, 0.0, t).iter().all(|lit| !lit));
        }
    }

    #[test]
    fn meter_full_lights_left_edge() {
        let (w, h) = (170, 9);
        let mask = meter_mask(w, h, 1.0, 0.0);
        assert_eq!(mask.len(), w * h);
        assert!((0..h).all(|y| mask[y * w]));
        assert!((0..h).all(|y| !mask[y * w + w - 1]));
    }

    #[test]
    fn meter_density_follows_level() {
        let lit = |level| meter_mask(170, 9, level, 0.0).iter().filter(|l| **l).count();
        assert!(lit(0.2) < lit(0.5) && lit(0.5) < lit(1.0));
    }
}

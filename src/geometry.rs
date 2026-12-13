pub fn fitted_outer_height(outer: i32, client: i32, content: i32) -> Option<i32> {
    (client != content).then_some(outer + content - client)
}

pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

pub fn corner_anchor(area: &Area) -> (i32, i32) {
    (area.right - 1, area.bottom - 1)
}

pub fn popup_origin(anchor: (i32, i32), size: (i32, i32), area: &Area, gap: i32) -> (i32, i32) {
    let (w, h) = size;
    let x = (anchor.0 - w / 2).clamp(area.left + gap, (area.right - w - gap).max(area.left + gap));
    let y = if anchor.1 > (area.top + area.bottom) / 2 { anchor.1 - h - gap } else { anchor.1 + gap };
    (x, y.clamp(area.top + gap, (area.bottom - h - gap).max(area.top + gap)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Area = Area { left: 0, top: 0, right: 1920, bottom: 1032 };

    #[test]
    fn corner_anchor_is_inside_the_work_area() {
        let (x, y) = corner_anchor(&AREA);
        assert!(x >= AREA.left && x < AREA.right && y >= AREA.top && y < AREA.bottom);
    }

    #[test]
    fn popup_above_a_bottom_tray_stays_on_screen() {
        let (x, y) = popup_origin((1900, 1050), (340, 420), &AREA, 8);
        assert_eq!((x, y), (1920 - 340 - 8, 1032 - 420 - 8));
    }

    #[test]
    fn popup_below_a_top_tray() {
        let (_, y) = popup_origin((1700, 10), (340, 420), &AREA, 8);
        assert_eq!(y, 18);
    }

    #[test]
    fn popup_larger_than_the_work_area_pins_to_its_corner() {
        let small = Area { left: -1280, top: 0, right: 0, bottom: 300 };
        assert_eq!(popup_origin((-10, 290), (1400, 420), &small, 8), (-1280 + 8, 8));
    }

    #[test]
    fn popup_centres_on_the_anchor_when_there_is_room() {
        let (x, _) = popup_origin((960, 1050), (340, 420), &AREA, 8);
        assert_eq!(x, 960 - 170);
    }

    #[test]
    fn no_resize_when_client_already_fits() {
        assert_eq!(fitted_outer_height(420, 420, 420), None);
        assert_eq!(fitted_outer_height(434, 420, 420), None);
    }

    #[test]
    fn resize_keeps_the_frame_border() {
        assert_eq!(fitted_outer_height(434, 420, 380), Some(394));
        assert_eq!(fitted_outer_height(420, 420, 500), Some(500));
    }
}

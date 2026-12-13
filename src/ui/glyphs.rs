use egui::{Color32, Painter, Pos2, Rect, Stroke, pos2, vec2};

pub fn ring(painter: &Painter, center: Pos2, radius: f32, color: Color32) {
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::TAU / 8.0;
        painter.circle_filled(center + vec2(a.cos(), a.sin()) * radius, 1.1, color);
    }
}

pub fn cross(painter: &Painter, center: Pos2, half: f32, color: Color32) {
    let s = Stroke::new(1.6, color);
    painter.line_segment([center + vec2(-half, -half), center + vec2(half, half)], s);
    painter.line_segment([center + vec2(-half, half), center + vec2(half, -half)], s);
}

pub fn gear(painter: &Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    painter.circle_stroke(c, 3.6, Stroke::new(1.8, color));
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::TAU / 8.0;
        let d = vec2(a.cos(), a.sin());
        painter.line_segment([c + d * 3.6, c + d * 6.2], Stroke::new(2.2, color));
    }
}

pub fn chevron_down(painter: &Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let s = Stroke::new(1.6, color);
    painter.line_segment([pos2(c.x - 4.0, c.y - 2.0), pos2(c.x, c.y + 2.0)], s);
    painter.line_segment([pos2(c.x, c.y + 2.0), pos2(c.x + 4.0, c.y - 2.0)], s);
}

pub fn back(painter: &Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let s = Stroke::new(1.6, color);
    painter.line_segment([pos2(c.x + 2.5, c.y - 5.0), pos2(c.x - 2.5, c.y)], s);
    painter.line_segment([pos2(c.x - 2.5, c.y), pos2(c.x + 2.5, c.y + 5.0)], s);
}

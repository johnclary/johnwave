//! Neon lines: a bright line with two wide, faint copies underneath for a glow. The
//! oscillator screen, the knob waves and the FREQ view all draw with these, so they look
//! alike. Curves are given as a function from 0..1 across a rect to -1..1 up it.

/// How many segments a line across `rect` is made of: one per 2 screen points across is
/// plenty for a smooth line.
pub fn line_steps(rect: egui::Rect) -> usize {
    ((rect.width() / 2.0) as usize).max(8)
}

/// Draw `curve` (0..1 across `rect` in, -1..1 out) as a neon line `thickness` wide.
/// Shared by the oscillator screen and the knob waves so they look alike.
pub fn neon_line(
    painter: &egui::Painter,
    rect: egui::Rect,
    curve: impl Fn(f32) -> f32,
    color: egui::Color32,
    thickness: f32,
) {
    neon_line_glow(painter, rect, curve, color, thickness, 1.0);
}

/// The thickest line ever drawn, which sets how much room lines leave for their glow.
pub const THICKEST_LINE: f32 = 2.0;

/// Where a line's value `v` (-1 at the bottom, 1 at the top) lands in `rect`. It leaves
/// room top and bottom so the glow isn't cut off. The room is the same for every line,
/// however thick, so lines of different thicknesses share one scale and land on top of
/// each other when they match.
pub fn line_y(rect: egui::Rect, v: f32) -> f32 {
    let half_height = rect.height() / 2.0 - (THICKEST_LINE * 2.2 / 2.0 + 1.5);
    rect.center().y - v * half_height
}

/// `neon_line` with its glow scaled by `glow` (1 = the usual).
pub fn neon_line_glow(
    painter: &egui::Painter,
    rect: egui::Rect,
    curve: impl Fn(f32) -> f32,
    color: egui::Color32,
    thickness: f32,
    glow: f32,
) {
    neon_curve(painter, rect, curve, line_steps(rect), color, thickness, glow);
}

/// `neon_line_glow` made of `steps` segments, for curves with detail finer than the
/// usual spacing (like a sharp resonant peak).
pub fn neon_curve(
    painter: &egui::Painter,
    rect: egui::Rect,
    curve: impl Fn(f32) -> f32,
    steps: usize,
    color: egui::Color32,
    thickness: f32,
    glow: f32,
) {
    // Two wide, faint copies of the line underneath make the glow.
    let glow = [(thickness * 2.2, 0.10 * glow), (thickness * 1.5, 0.25 * glow)];
    let points: Vec<egui::Pos2> = (0..=steps)
        .map(|i| {
            let x = i as f32 / steps as f32;
            egui::pos2(rect.left() + x * rect.width(), line_y(rect, curve(x)))
        })
        .collect();

    for (width, strength) in glow {
        painter.add(egui::Shape::line(
            points.clone(),
            egui::Stroke::new(width, color.gamma_multiply(strength)),
        ));
    }
    painter.add(egui::Shape::line(points, egui::Stroke::new(thickness, color)));
}

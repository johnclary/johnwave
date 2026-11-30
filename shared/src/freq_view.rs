//! The FREQ view: frequency across (20 Hz to 20 kHz, on a log scale so each octave is
//! the same width), level up the side. It draws faint gridlines, a filter's response as
//! a neon curve, and optionally a spectrum behind it as a soft filled hill.
//!
//! Each plugin decides what to show: it hands `filter_curve` a function giving the
//! filters' gain at any frequency, and `spectrum` its output's levels.

use crate::neon::{line_y, neon_curve};
use crate::theme::{FAINT, GRID};

/// The range across, in Hz.
pub const FREQ_LOW: f32 = 20.0;
pub const FREQ_HIGH: f32 = 20_000.0;
/// The range up the side, in dB. 0 dB (unchanged) sits 40% of the way down, leaving
/// room above for a resonant peak (up to +20 dB) and below for the cut.
pub const DB_TOP: f32 = 24.0;
pub const DB_BOTTOM: f32 = -36.0;
/// Segments in the filter curve: enough to catch a sharp resonant peak.
pub const FREQ_STEPS: usize = 400;
/// The spectrum's scale up the side: 0 dBFS at the top down to this, in dBFS.
pub const SPECTRUM_BOTTOM: f32 = -90.0;
/// The frequency labels' text size.
const FREQ_LABEL_SIZE: f32 = 9.0;

/// Where a frequency sits across, 0..1.
pub fn across(hz: f32) -> f32 {
    (hz / FREQ_LOW).log2() / (FREQ_HIGH / FREQ_LOW).log2()
}

/// The frequency at a point across, 0..1 (the other way round from `across`).
pub fn hz_at(x: f32) -> f32 {
    FREQ_LOW * (FREQ_HIGH / FREQ_LOW).powf(x)
}

/// Where a level in dB sits up the side, as a line value -1..1.
pub fn v_of_db(db: f32) -> f32 {
    let middle = (DB_TOP + DB_BOTTOM) / 2.0;
    ((db - middle) / ((DB_TOP - DB_BOTTOM) / 2.0)).clamp(-1.0, 1.0)
}

/// Faint gridlines: 0 dB (unchanged) across, and 100 Hz, 1 kHz and 10 kHz up, each with
/// a tiny label at the bottom.
pub fn grid(painter: &egui::Painter, rect: egui::Rect) {
    let grid = egui::Stroke::new(1.0, GRID);
    let zero_y = line_y(rect, v_of_db(0.0));
    painter.line_segment([egui::pos2(rect.left(), zero_y), egui::pos2(rect.right(), zero_y)], grid);
    freq_lines(painter, rect);
}

/// Just the frequency gridlines (100 Hz, 1 kHz, 10 kHz) and their labels, for views
/// whose up-and-down isn't a filter's gain.
pub fn freq_lines(painter: &egui::Painter, rect: egui::Rect) {
    let grid = egui::Stroke::new(1.0, GRID);
    let label_font = egui::FontId::proportional(FREQ_LABEL_SIZE);
    for (hz, label) in [(100.0, "100"), (1_000.0, "1k"), (10_000.0, "10k")] {
        let x = rect.left() + across(hz) * rect.width();
        painter.line_segment([egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())], grid);
        painter.text(
            egui::pos2(x + 2.0, rect.bottom()),
            egui::Align2::LEFT_BOTTOM,
            label,
            label_font.clone(),
            FAINT,
        );
    }
}

/// A filter response as a neon curve. `gain` gives the gain (1 = unchanged) at a
/// frequency in Hz.
pub fn filter_curve(painter: &egui::Painter, rect: egui::Rect, gain: impl Fn(f32) -> f32, color: egui::Color32) {
    let curve = |x: f32| {
        // 20·log10 turns a gain into decibels. The tiny floor keeps a notch's silent
        // middle from being minus infinity.
        v_of_db(20.0 * gain(hz_at(x)).max(1e-6).log10())
    };
    neon_curve(painter, rect, curve, FREQ_STEPS, color, 2.0, 1.0);
}

/// How a spectrum is drawn: its colour, how bright its fill and top edge are (so a
/// filter curve stands out in front), and how strong the edge's glow is.
#[derive(Clone, Copy)]
pub struct SpectrumStyle {
    pub color: egui::Color32,
    pub fill: f32,
    pub edge: f32,
    pub glow: f32,
}

/// A spectrum as a soft filled hill with a thin glowing edge along the top. `levels`
/// are in dBFS (0 = a full-scale sine), evenly spread across. They're levels of the
/// sound itself, not how much a filter changes it, so they have their own scale: 0 dBFS
/// at the top, `SPECTRUM_BOTTOM` at the bottom.
pub fn spectrum(painter: &egui::Painter, rect: egui::Rect, levels: &[f32], style: SpectrumStyle) {
    if levels.is_empty() {
        return;
    }
    let v_of = |db: f32| (2.0 * (db - SPECTRUM_BOTTOM) / -SPECTRUM_BOTTOM - 1.0).clamp(-1.0, 1.0);
    let level_at = |x: f32| levels[((x * levels.len() as f32) as usize).min(levels.len() - 1)];
    // The fill: a strip of triangles between the top edge and the bottom, each column's
    // two corners meeting the next column's.
    let fill = style.color.gamma_multiply(style.fill);
    let mut mesh = egui::Mesh::default();
    for (c, &db) in levels.iter().enumerate() {
        let x = rect.left() + (c as f32 + 0.5) / levels.len() as f32 * rect.width();
        mesh.colored_vertex(egui::pos2(x, line_y(rect, v_of(db))), fill);
        mesh.colored_vertex(egui::pos2(x, rect.bottom()), fill);
        if c > 0 {
            let i = 2 * c as u32;
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i - 1, i + 1, i);
        }
    }
    painter.add(mesh);
    let edge = style.color.gamma_multiply(style.edge);
    neon_curve(painter, rect, |x| v_of(level_at(x)), levels.len(), edge, 1.0, style.glow);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn across_and_hz_at_undo_each_other() {
        for hz in [20.0, 100.0, 1_000.0, 12_345.0, 20_000.0] {
            assert!((hz_at(across(hz)) - hz).abs() / hz < 1e-4);
        }
        assert!(across(FREQ_LOW).abs() < 1e-6);
        assert!((across(FREQ_HIGH) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn levels_land_inside_the_view() {
        assert_eq!(v_of_db(DB_TOP), 1.0);
        assert_eq!(v_of_db(DB_BOTTOM), -1.0);
        // Way past either end is clamped, not drawn outside.
        assert_eq!(v_of_db(100.0), 1.0);
        assert_eq!(v_of_db(-200.0), -1.0);
    }
}

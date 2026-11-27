//! The colours every plugin window shares: base greys, the accent and the mod colour.
//!
//! Each plugin's editor imports these instead of defining its own, so the synth and the
//! effects look like one family.

// ---- Palette ---------------------------------------------------------------------------
// The window's base colours, all in one place, then the accent and mod colours.
/// The window background.
pub const BACKGROUND: egui::Color32 = egui::Color32::BLACK;
/// Normal text: knob names.
pub const TEXT: egui::Color32 = egui::Color32::from_gray(140);
/// Muted text: switched-off knob names, the readout's parameter name.
pub const MUTED_TEXT: egui::Color32 = egui::Color32::from_gray(84);
/// Panel outlines, panel titles and sub-labels ("LFO").
pub const PANEL_GRAY: egui::Color32 = egui::Color32::from_gray(65);
/// Faint outlines: the scope and readout frames, unselected chips, two-way switches.
/// Also the FREQ view's labels.
pub const FAINT: egui::Color32 = egui::Color32::from_gray(42);
/// The scope's centre line and the FREQ view's gridlines.
pub const GRID: egui::Color32 = egui::Color32::from_gray(25);
/// The dim ring a knob's arc fills along.
pub const KNOB_TRACK: egui::Color32 = egui::Color32::from_gray(60);

/// Chip and button text: resting, under the mouse, and while pressed.
pub const CHIP_TEXT: egui::Color32 = egui::Color32::from_gray(215);
pub const CHIP_TEXT_HOVER: egui::Color32 = egui::Color32::from_gray(245);
pub const CHIP_TEXT_PRESSED: egui::Color32 = egui::Color32::WHITE;
/// The fill behind a chip under the mouse, and while pressed.
pub const CHIP_HOVER_FILL: egui::Color32 = egui::Color32::from_gray(64);
pub const CHIP_PRESSED_FILL: egui::Color32 = egui::Color32::from_gray(40);
/// The fill of the ‹ › arrow buttons.
pub const BUTTON_FILL: egui::Color32 = egui::Color32::from_gray(50);

// How bright the accent colours are drawn in each state, 0..1 (1 = full colour).
/// A knob's arc at rest (it goes to full while hovered or dragged).
pub const ARC_RESTING: f32 = 0.85;
/// A switched-off knob's arc, and its mod arc.
pub const ARC_OFF: f32 = 0.3;
/// The mod arc of a switched-off knob that mod mode can still paint.
pub const MOD_ARC_OFF_TARGET: f32 = 0.55;
/// The mod-colour outline round a knob's name in mod mode.
pub const MOD_OUTLINE: f32 = 0.6;
/// The fill behind a selected accent chip, and a selected mod chip.
pub const SELECTED_FILL: f32 = 0.25;
pub const MOD_SELECTED_FILL: f32 = 0.3;
/// A mod source chip that's routed somewhere but not armed.
pub const MOD_ROUTED: f32 = 0.75;
/// The name in the readout box, dimmer than its value so the value leads.
pub const READOUT_NAME: f32 = 0.6;

/// The accent colour: the knob arcs, toggles, readout value, title and the small waves.
pub fn accent() -> egui::Color32 {
    egui::ecolor::Hsva::new(ACCENT_HUE, 0.9, 1.0, 1.0).into()
}

/// The mod colour: the knobs' mod arcs and live ticks, the mod chips, and mod mode.
// yellow
// pub const MOD_COLOR: egui::Color32 = egui::Color32::from_rgb(255, 251, 0);
// seafoam
// pub const MOD_COLOR: egui::Color32 = egui::Color32::from_rgb(31, 181, 122);
// cyan
pub const MOD_COLOR: egui::Color32 = egui::Color32::from_rgb(0, 255, 251);

/// Hue is a position on the colour wheel, 0..1 (0 = red, ⅓ = green, ½ = cyan, ⅔ = blue).
pub const ACCENT_HUE: f32 = 0.9;

/// The thin rounded border shared by the oscillator display and the readout box.
pub fn screen_frame(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    painter.rect_stroke(
        rect.shrink(0.5),
        4.0,
        egui::Stroke::new(1.0, color),
        egui::StrokeKind::Inside,
    );
}

/// Hand the palette's base colours to egui, so its own text and buttons use them.
pub fn apply_palette(ctx: &egui::Context, frame: &mut nice_plug_egui::Frame) {
    frame.set_clear_color(BACKGROUND.into());
    ctx.all_styles_mut(|style| {
        let widgets = &mut style.visuals.widgets;
        widgets.noninteractive.fg_stroke.color = TEXT;
        widgets.inactive.fg_stroke.color = CHIP_TEXT;
        widgets.hovered.fg_stroke.color = CHIP_TEXT_HOVER;
        widgets.active.fg_stroke.color = CHIP_TEXT_PRESSED;
        widgets.inactive.weak_bg_fill = BUTTON_FILL;
        widgets.hovered.weak_bg_fill = CHIP_HOVER_FILL;
        widgets.active.weak_bg_fill = CHIP_PRESSED_FILL;
        style.visuals.weak_text_color = Some(MUTED_TEXT);
    });
}

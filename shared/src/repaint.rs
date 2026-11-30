//! Makes egui's own "draw another frame" requests reach the plugin window.
//!
//! egui asks for a new frame whenever something changed (a click, a widget changing a
//! value) or an animation is running (hover fades and so on), through
//! `ctx.request_repaint()`. In the plugin window on macOS those requests got lost: the
//! window handles a "redraw now" request on the spot when it comes from inside a frame,
//! and then switches the redraw loop off as soon as that frame ends. So parts of the
//! window stayed stale until the mouse moved and brought the next frame.
//!
//! The `RepaintNotifier` doesn't have that problem (the window checks it 64 times a
//! second, outside any frame), and nor do requests with a delay (`request_repaint_after`,
//! which go through a real timer). So `route_repaints` sends the "now" requests to the
//! notifier and leaves the delayed ones on the timer.

use nice_plug_egui::{Frame, RepaintNotifier};

/// Call once from the editor's `build()`, each time the window opens.
pub fn route_repaints(egui_ctx: &egui::Context, frame: &Frame, notifier: RepaintNotifier) {
    // A handle that can wake the window later, from any thread.
    let waker = frame.baseview_window().waker();
    egui_ctx.set_request_repaint_callback(move |info| {
        if info.delay.is_zero() {
            notifier.request_repaint();
        } else {
            waker.request_redraw_after(info.delay);
        }
    });
}

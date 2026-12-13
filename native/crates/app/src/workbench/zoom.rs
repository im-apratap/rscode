//! windowActions.ts `BaseZoomAction` and platform/window/electron-browser/window.ts `applyZoom`: the View: Zoom In,
//! Zoom Out and Reset Zoom commands change `window.zoomLevel`, one 1.2x step per level from -8 to 8, on the active
//! window or on every window with `window.zoomPerWindow` off.

use gpui::{Context, Window};
use serde_json::json;

use super::Workbench;
use crate::commands::Outcome;

/// `MIN_ZOOM_LEVEL` and `MAX_ZOOM_LEVEL`.
pub(crate) const MIN_ZOOM_LEVEL: f64 = -8.;
pub(crate) const MAX_ZOOM_LEVEL: f64 = 8.;

/// `zoomLevelToZoomFactor`: Electron's `scale := 1.2 ^ level`.
pub(crate) fn factor(level: f64) -> f32 {
    1.2_f64.powf(level.clamp(MIN_ZOOM_LEVEL, MAX_ZOOM_LEVEL)) as f32
}

/// `getZoomLevel(window)`: the window's current level, which its paint scale factor carries.
pub(crate) fn level(window: &Window) -> f64 {
    (f64::from(window.zoom_factor()).ln() / 1.2_f64.ln()).round()
}

impl Workbench {
    pub(super) fn register_zoom_commands(&mut self) {
        self.commands.register("workbench.action.zoomIn", |workbench, _, window, cx| {
            workbench.zoom_by(1., window, cx);
            Outcome::done()
        });
        self.commands.register("workbench.action.zoomOut", |workbench, _, window, cx| {
            workbench.zoom_by(-1., window, cx);
            Outcome::done()
        });
        self.commands.register("workbench.action.zoomReset", |workbench, _, window, cx| {
            workbench.reset_zoom(window, cx);
            Outcome::done()
        });
    }

    /// `configurationService.getValue('window.zoomLevel')`, 0 when it is not a number.
    pub(crate) fn configured_zoom_level(&self) -> f64 {
        self.setting("window.zoomLevel").as_f64().unwrap_or(0.).clamp(MIN_ZOOM_LEVEL, MAX_ZOOM_LEVEL)
    }

    /// `window.zoomPerWindow` defaults to true: the commands zoom the active window only.
    fn zoom_per_window(&self) -> bool {
        self.setting("window.zoomPerWindow") != json!(false)
    }

    fn zoom_by(&mut self, delta: f64, window: &mut Window, cx: &mut Context<Self>) {
        let level = (level(window) + delta).clamp(MIN_ZOOM_LEVEL, MAX_ZOOM_LEVEL);
        self.apply_zoom(level, window, cx);
    }

    fn reset_zoom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // With every window zoomed, Reset Zoom returns them to 0; otherwise to the configured level.
        let level = match self.zoom_per_window() {
            true => self.configured_zoom_level(),
            false => 0.,
        };
        self.apply_zoom(level, window, cx);
    }

    fn apply_zoom(&mut self, level: f64, window: &mut Window, cx: &mut Context<Self>) {
        match self.zoom_per_window() {
            true => window.set_zoom_factor(factor(level)),
            false => {
                // `ApplyZoomTarget.ALL_WINDOWS` writes the level before it zooms every window.
                self.update_setting("window.zoomLevel", json!(level));
                window.set_zoom_factor(factor(level));
                self.zoom_other_windows(level, window, cx);
            }
        }
        cx.notify();
    }

    /// Another window cannot be updated while this one is, so the rest are zoomed at the end of this update.
    fn zoom_other_windows(&self, level: f64, window: &Window, cx: &mut Context<Self>) {
        let current = window.window_handle();
        let factor = factor(level);
        cx.defer(move |cx| {
            for handle in cx.windows() {
                if handle == current {
                    continue;
                }
                let _ = handle.update(cx, |_, window, _| window.set_zoom_factor(factor));
            }
        });
    }

    /// window.ts `onDidChangeConfiguredWindowZoomLevel`: a changed `window.zoomLevel`, or `window.zoomPerWindow`
    /// turned off, zooms every window to the configured level.
    pub(crate) fn apply_configured_zoom_to_all_windows(&self, cx: &mut Context<Self>) {
        let factor = factor(self.configured_zoom_level());
        cx.defer(move |cx| {
            for handle in cx.windows() {
                let _ = handle.update(cx, |_, window, _| window.set_zoom_factor(factor));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use exthost::scan::scan_extension;
    use gpui::{Entity, TestAppContext, VisualTestContext, px};

    use super::*;
    use crate::host_sync::HostSync;
    use crate::languages::Languages;
    use crate::theme::load_theme;

    fn workbench(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
        let app_root = Path::new(env!("VSCODE_SRC")).to_path_buf();
        let theme = load_theme(&[scan_extension(&app_root.join("extensions/theme-defaults"), true).unwrap()], "Dark Modern").unwrap();
        let settings = crate::default_settings();
        let (sender, _) = std::sync::mpsc::channel();
        cx.add_window_view(|_, cx| Workbench::new(theme, app_root.clone(), None, Languages::new(&[]), settings, HostSync::new(sender), cx))
    }

    fn run(workbench: &Entity<Workbench>, id: &str, cx: &mut VisualTestContext) {
        workbench.update_in(cx, |workbench, window, cx| drop(workbench.execute_command(id, Vec::new(), window, cx)));
        cx.run_until_parked();
    }

    /// A level is Electron's `1.2 ^ level`, inside -8 to 8.
    #[test]
    fn a_level_is_a_1_2_scale_step() {
        assert!((factor(0.) - 1.).abs() < f32::EPSILON);
        assert!((factor(1.) - 1.2).abs() < 1e-6);
        assert!((factor(-1.) - 1. / 1.2).abs() < 1e-6);
        assert!((factor(99.) - factor(MAX_ZOOM_LEVEL)).abs() < f32::EPSILON);
        assert!((factor(-99.) - factor(MIN_ZOOM_LEVEL)).abs() < f32::EPSILON);
    }

    /// View: Zoom In scales the window and its layout viewport by 1.2; Reset Zoom returns both to 1.
    #[gpui::test]
    fn the_zoom_commands_scale_the_window_and_reset_it(cx: &mut TestAppContext) {
        let (workbench, cx) = workbench(cx);
        let before = cx.update(|window, _| window.viewport_size());
        run(&workbench, "workbench.action.zoomIn", cx);
        let (scale, viewport) = cx.update(|window, _| (window.zoom_factor(), window.viewport_size()));
        assert!((scale - 1.2).abs() < 1e-6);
        assert!((viewport.width - before.width / 1.2).abs() < px(0.01));
        assert!((viewport.height - before.height / 1.2).abs() < px(0.01));
        // A pointer at 120,60 of the window is at 100,50 of the 1.2x layout viewport.
        cx.simulate_mouse_move(gpui::point(px(120.), px(60.)), None, gpui::Modifiers::none());
        let mouse = cx.update(|window, _| window.mouse_position());
        assert!((mouse.x - px(100.)).abs() < px(0.01) && (mouse.y - px(50.)).abs() < px(0.01));
        run(&workbench, "workbench.action.zoomOut", cx);
        assert!((cx.update(|window, _| window.zoom_factor()) - 1.).abs() < 1e-6);
        run(&workbench, "workbench.action.zoomIn", cx);
        run(&workbench, "workbench.action.zoomReset", cx);
        assert!((cx.update(|window, _| window.zoom_factor()) - 1.).abs() < 1e-6);
        run(&workbench, "workbench.action.zoomOut", cx);
        let scale = cx.update(|window, _| window.zoom_factor());
        assert!((scale - 1. / 1.2).abs() < 1e-6);
    }
}

use anyhow::{Context, Result, ensure};

use crate::screen::{Frame, ScreenCapturer, WindowCapturer};
use crate::view::Scene;
use crate::window::{WindowController, WindowFinder, WindowState};

pub struct SceneCapturer;

impl SceneCapturer {
    pub fn is_app_frozen(scene: &Scene) -> bool {
        let shown_window = scene.window.as_ref().map(|window| window.id);
        [shown_window, WindowFinder::active_id()]
            .into_iter()
            .flatten()
            .any(WindowController::is_busy)
    }

    pub fn capture(scene: &Scene) -> Result<Frame> {
        let Some(window) = &scene.window else {
            return ScreenCapturer::capture(scene.area);
        };
        ensure!(
            window.state != WindowState::Minimized,
            "window {} is minimized; use act with do=activate first",
            window.id
        );
        let has_open_popup = scene.is_whole_window && scene.area != window.area;
        if has_open_popup || !WindowFinder::is_covered_by_another_app(window) {
            return ScreenCapturer::capture(scene.area);
        }
        WindowCapturer::capture_behind_others(window.id.handle(), window.area)?
            .crop(scene.area)
            .context("that region is outside the window")
    }
}

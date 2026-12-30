use std::collections::VecDeque;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use super::models::{Scene, Spot, View};
use crate::geometry::{Area, Point};
use crate::screen::{Detail, Monitors, Zoom};
use crate::window::{WindowFinder, WindowId, WindowPlace};

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct ViewBook {
    views: VecDeque<View>,
    last_number: u32,
    window_used_since_last_view: Option<WindowId>,
}

impl ViewBook {
    pub const RAW_SCREEN: &'static str = "screen";
    const CAPACITY: usize = 60;
    const NAME_PREFIX: char = 'v';

    pub fn remember(&mut self, scene: Scene, image_width: u32, image_height: u32) -> View {
        self.last_number += 1;
        let view = View {
            number: self.last_number,
            windows_front_to_back: Self::windows_shown_in(&scene),
            active_window: WindowFinder::active().map(|window| window.id),
            scene,
            image_width,
            image_height,
        };
        self.views.push_back(view.clone());
        if self.views.len() > Self::CAPACITY {
            self.views.pop_front();
        }
        self.window_used_since_last_view = None;
        view
    }

    pub const fn note_window_in_use(&mut self, window: Option<WindowId>) {
        self.window_used_since_last_view = window;
    }

    pub const fn window_used_since_last_view(&self) -> Option<WindowId> {
        self.window_used_since_last_view
    }

    pub fn named_window(&self, name: Option<&str>) -> Option<WindowId> {
        self.window_used_without_view(name)
            .or_else(|| Some(self.find(name)?.scene.window.as_ref()?.id))
    }

    pub fn window_in_use(&self, name: Option<&str>) -> Option<WindowId> {
        self.window_used_without_view(name)
            .or_else(|| self.find(name)?.window_in_use())
    }

    pub fn find(&self, name: Option<&str>) -> Option<&View> {
        let Some(name) = name else {
            return self.views.back();
        };
        let number: u32 = name.strip_prefix(Self::NAME_PREFIX)?.parse().ok()?;
        self.views.iter().find(|view| view.number == number)
    }

    pub fn resolve(&self, name: Option<&str>) -> Result<View> {
        let is_raw_screen = name.map_or_else(
            || self.views.is_empty(),
            |name| name.eq_ignore_ascii_case(Self::RAW_SCREEN),
        );
        if is_raw_screen {
            return Ok(Self::raw_screen());
        }
        self.find(name)
            .with_context(|| {
                format!(
                    "view \"{}\" is unknown or too old; call look again, or use \"screen\" for raw desktop pixels",
                    name.unwrap_or_default()
                )
            })
            .and_then(Self::follow_window)
    }

    pub fn spot_in_scene(scene: &Scene, point: Point) -> Spot {
        Spot {
            point,
            windows_front_to_back: Self::windows_shown_in(scene)
                .into_iter()
                .filter(|place| place.area.contains(point))
                .map(|place| place.id)
                .collect(),
            element: None,
        }
    }

    fn window_used_without_view(&self, name: Option<&str>) -> Option<WindowId> {
        self.window_used_since_last_view.filter(|_| name.is_none())
    }

    fn windows_shown_in(scene: &Scene) -> Vec<WindowPlace> {
        let layout = WindowFinder::layout();
        let depth_of_window = scene
            .window
            .as_ref()
            .and_then(|window| layout.iter().position(|place| place.id == window.id))
            .unwrap_or_default();
        let popups = scene
            .window
            .as_ref()
            .map(|window| WindowFinder::popups_of(window.id))
            .unwrap_or_default();
        let system_panels = if scene.is_seen_on_screen() {
            WindowFinder::system_panels()
        } else {
            Vec::new()
        };
        layout
            .into_iter()
            .enumerate()
            .filter(|(depth, place)| {
                *depth >= depth_of_window
                    || popups.iter().any(|popup| popup.id == place.id)
                    || system_panels.contains(&place.id)
            })
            .map(|(_, place)| place)
            .filter(|place| place.area.intersection(scene.area).is_some())
            .collect()
    }

    fn follow_window(view: &View) -> Result<View> {
        let Some(captured_window) = &view.scene.window else {
            return Ok(view.clone());
        };
        let window = WindowFinder::describe(captured_window.id)
            .with_context(|| format!("view {view} is no longer usable"))?;
        let (before, now) = (captured_window.area, window.area);
        ensure!(
            (before.width, before.height) == (now.width, now.height),
            "window {} was resized or minimized since {view}; call look again",
            window.id
        );
        let (dx, dy) = (now.left - before.left, now.top - before.top);
        Ok(View {
            scene: Scene {
                area: view.scene.area.moved_by(dx, dy),
                window: Some(window),
                ..view.scene.clone()
            },
            windows_front_to_back: view
                .windows_front_to_back
                .iter()
                .map(|place| WindowPlace {
                    area: place.area.moved_by(dx, dy),
                    ..*place
                })
                .collect(),
            ..view.clone()
        })
    }

    fn raw_screen() -> View {
        let desktop = Monitors::whole_desktop();
        View {
            number: 0,
            scene: Scene {
                title: "the whole desktop".to_owned(),
                area: Area::new(0, 0, desktop.width, desktop.height),
                window: None,
                is_whole_window: false,
                detail: Detail::Normal,
                zoom: Zoom::ShrinkOnly,
            },
            image_width: desktop.width as u32,
            image_height: desktop.height as u32,
            windows_front_to_back: Vec::new(),
            active_window: None,
        }
    }
}

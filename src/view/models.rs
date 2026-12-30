use std::fmt;

use serde::{Deserialize, Serialize};

use crate::element::UiElement;
use crate::geometry::{Area, Point};
use crate::screen::{Detail, Zoom};
use crate::window::{WindowFinder, WindowId, WindowInfo, WindowPlace};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Scene {
    pub title: String,
    pub area: Area,
    pub window: Option<WindowInfo>,
    pub is_whole_window: bool,
    pub detail: Detail,
    pub zoom: Zoom,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct View {
    pub number: u32,
    pub scene: Scene,
    pub image_width: u32,
    pub image_height: u32,
    pub windows_front_to_back: Vec<WindowPlace>,
    pub active_window: Option<WindowId>,
}

#[derive(Clone)]
pub struct Spot {
    pub point: Point,
    pub windows_front_to_back: Vec<WindowId>,
    pub element: Option<UiElement>,
}

impl Scene {
    pub fn is_seen_on_screen(&self) -> bool {
        self.window.as_ref().is_none_or(|window| {
            let has_open_popup = self.is_whole_window && self.area != window.area;
            !WindowFinder::is_on_another_desktop(window.id.handle())
                && (has_open_popup || !WindowFinder::is_covered(window))
        })
    }
}

impl View {
    pub fn window_in_use(&self) -> Option<WindowId> {
        self.scene
            .window
            .as_ref()
            .map(|window| window.id)
            .or(self.active_window)
    }

    pub fn point_on_screen(&self, x: f64, y: f64) -> Point {
        let area = self.scene.area;
        let project = |position: f64, start: i32, length: i32, image_length: u32| {
            start + ((position + 0.5) * f64::from(length) / f64::from(image_length)).floor() as i32
        };
        Point::new(
            project(x, area.left, area.width, self.image_width),
            project(y, area.top, area.height, self.image_height),
        )
    }

    pub fn spot(&self, point: Point) -> Spot {
        Spot {
            point,
            windows_front_to_back: self
                .windows_front_to_back
                .iter()
                .filter(|place| place.area.contains(point))
                .map(|place| place.id)
                .collect(),
            element: None,
        }
    }

    pub fn area_on_screen(&self, [x, y, width, height]: [f64; 4]) -> Area {
        let top_left = self.point_on_screen(x, y);
        let bottom_right = self.point_on_screen(x + width, y + height);
        Area::new(
            top_left.x,
            top_left.y,
            bottom_right.x - top_left.x,
            bottom_right.y - top_left.y,
        )
    }

    pub fn point_in_image(&self, point: Point) -> Point {
        let area = self.scene.area;
        let project = |position: i32, start: i32, length: i32, image_length: u32| {
            (f64::from(position - start) * f64::from(image_length) / f64::from(length)).floor()
                as i32
        };
        Point::new(
            project(point.x, area.left, area.width, self.image_width),
            project(point.y, area.top, area.height, self.image_height),
        )
    }
}

impl fmt::Display for View {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "v{}", self.number)
    }
}

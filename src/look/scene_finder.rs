use anyhow::{Context, Result, ensure};

use super::models::LookRequest;
use crate::desktop::Desktop;
use crate::element::ElementId;
use crate::geometry::{Area, Point};
use crate::screen::{Detail, Monitor, Monitors, Zoom};
use crate::view::{Scene, View, ViewBook};
use crate::window::{WindowFinder, WindowInfo, WindowState};

pub struct SceneFinder;

impl SceneFinder {
    const EVERY_MONITOR: &'static str = "all";
    const MONITOR_PREFIX: &'static str = "monitor:";
    const MARGIN_AROUND_ELEMENT: i32 = 12;

    pub fn find(desktop: &Desktop, request: &LookRequest) -> Result<Scene> {
        let detail = request.detail.unwrap_or_default();
        if let Some(region) = request.region {
            ensure!(
                request.target.is_none(),
                "use either region or target, not both"
            );
            let view = desktop.views.resolve(request.view.as_deref())?;
            return Self::part_of(&view, region, detail);
        }
        match request.target.as_deref() {
            None | Some(ViewBook::RAW_SCREEN) => Self::active_monitor(detail),
            Some(Self::EVERY_MONITOR) => Ok(Self::plain(
                "every monitor".to_owned(),
                Monitors::whole_desktop(),
                detail,
            )),
            Some(target) => {
                if let Some(index) = target.strip_prefix(Self::MONITOR_PREFIX) {
                    return Self::numbered_monitor(index, detail);
                }
                if let Some(id) = ElementId::parse(target) {
                    return Self::around_element(desktop, id, detail);
                }
                WindowFinder::find(target).map(|window| Self::of_window(window, detail))
            }
        }
    }

    pub fn active_monitor(detail: Detail) -> Result<Scene> {
        let monitors = Monitors::list();
        let active_center = WindowFinder::active()
            .filter(|window| window.state != WindowState::Minimized)
            .map(|window| window.area.center());
        monitors
            .iter()
            .find(|monitor| active_center.is_some_and(|center| monitor.area.contains(center)))
            .or_else(|| monitors.first())
            .map(|monitor| Self::of_monitor(monitor, detail))
            .context("no monitor is connected")
    }

    pub fn monitor_at(point: Point, detail: Detail) -> Result<Scene> {
        Monitors::list()
            .iter()
            .find(|monitor| monitor.area.contains(point))
            .map(|monitor| Self::of_monitor(monitor, detail))
            .context("no monitor shows that point")
    }

    pub fn active_window(detail: Detail) -> Result<Scene> {
        WindowFinder::active()
            .map(|window| Self::of_window(window, detail))
            .context("no window is active right now")
    }

    pub fn same_as(view: &View) -> Result<Scene> {
        let Some(captured_window) = &view.scene.window else {
            return Ok(view.scene.clone());
        };
        let still_usable = WindowFinder::describe(captured_window.id)
            .ok()
            .filter(|window| window.state != WindowState::Minimized);
        let Some(window) = still_usable else {
            return Self::active_monitor(view.scene.detail);
        };
        let has_same_size = (window.area.width, window.area.height)
            == (captured_window.area.width, captured_window.area.height);
        if view.scene.is_whole_window || !has_same_size {
            return Ok(Self::of_window(window, view.scene.detail));
        }
        let area = view.scene.area.moved_by(
            window.area.left - captured_window.area.left,
            window.area.top - captured_window.area.top,
        );
        Ok(Scene {
            area,
            window: Some(window),
            ..view.scene.clone()
        })
    }

    fn part_of(view: &View, region: [f64; 4], detail: Detail) -> Result<Scene> {
        let area = view.area_on_screen(region);
        ensure!(!area.is_empty(), "region must have a width and a height");
        Ok(Scene {
            title: format!("part of {view}"),
            area,
            window: view.scene.window.clone(),
            is_whole_window: false,
            detail,
            zoom: Zoom::EnlargeSmallAreas,
        })
    }

    fn around_element(desktop: &Desktop, id: ElementId, detail: Detail) -> Result<Scene> {
        let element = desktop.elements.get(id)?;
        let info = desktop.element_reader.refresh(&element)?;
        ensure!(
            !info.area.is_empty(),
            "element {id} is not visible; use act with do=reveal first"
        );
        Ok(Scene {
            title: format!("element {id} {} \"{}\"", info.role, info.name),
            area: info.area.grown_by(Self::MARGIN_AROUND_ELEMENT),
            window: None,
            is_whole_window: false,
            detail,
            zoom: Zoom::EnlargeSmallAreas,
        })
    }

    fn numbered_monitor(index: &str, detail: Detail) -> Result<Scene> {
        let monitors = Monitors::list();
        index
            .trim()
            .parse::<usize>()
            .ok()
            .and_then(|index| monitors.iter().find(|monitor| monitor.index == index))
            .map(|monitor| Self::of_monitor(monitor, detail))
            .with_context(|| {
                format!(
                    "monitor {index} does not exist; there are {} monitors",
                    monitors.len()
                )
            })
    }

    fn of_monitor(monitor: &Monitor, detail: Detail) -> Scene {
        Self::plain(format!("monitor {}", monitor.index), monitor.area, detail)
    }

    pub fn of_window(window: WindowInfo, detail: Detail) -> Scene {
        let area_with_popups = WindowFinder::popups_of(window.id)
            .iter()
            .map(|popup| popup.area)
            .fold(window.area, Area::enclosing);
        Scene {
            title: format!("window {window}"),
            area: area_with_popups,
            window: Some(window),
            is_whole_window: true,
            detail,
            zoom: Zoom::ShrinkOnly,
        }
    }

    const fn plain(title: String, area: Area, detail: Detail) -> Scene {
        Scene {
            title,
            area,
            window: None,
            is_whole_window: false,
            detail,
            zoom: Zoom::ShrinkOnly,
        }
    }
}

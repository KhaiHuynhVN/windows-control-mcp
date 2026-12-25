use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, ensure};

use super::models::{Focus, Target};
use crate::desktop::Desktop;
use crate::element::{
    Effort, ElementActor, ElementId, FoundElement, LabelFit, LabelMatch, UiElement,
};
use crate::geometry::Area;
use crate::look::{SceneCapturer, SceneFinder};
use crate::ocr::TextRecognizer;
use crate::screen::Detail;
use crate::view::{Scene, Spot, ViewBook};
use crate::window::{WindowFinder, WindowId, WindowInfo};

pub struct TargetResolver;

impl TargetResolver {
    const SCROLL_SETTLE: Duration = Duration::from_millis(150);
    const WINDOW_HAS_CLOSED: &str = "the window this call worked in has closed";

    pub fn label_in(target: &Target) -> Option<&str> {
        match target {
            Target::Named(name)
                if ElementId::parse(name).is_none() && Self::written_point(name).is_none() =>
            {
                Some(name)
            }
            _ => None,
        }
    }

    pub fn is_point(target: &Target) -> bool {
        match target {
            Target::Point(_) => true,
            Target::Named(name) => Self::written_point(name).is_some(),
        }
    }

    pub fn spot_without_label(desktop: &Desktop, focus: Focus, target: &Target) -> Result<Spot> {
        match target {
            Target::Point([x, y]) => Self::spot_in_view(desktop, focus, *x, *y),
            Target::Named(name) => {
                if let Some([x, y]) = Self::written_point(name) {
                    return Self::spot_in_view(desktop, focus, x, y);
                }
                let element = desktop.elements.get(Self::element_id(target)?)?;
                Self::spot_of_element(desktop, &element)
            }
        }
    }

    pub fn spot_of_element(desktop: &Desktop, element: &UiElement) -> Result<Spot> {
        let mut info = desktop.element_reader.refresh(element)?;
        if info.is_offscreen && ElementActor::reveal(element).is_ok() {
            thread::sleep(Self::SCROLL_SETTLE);
            info = desktop.element_reader.refresh(element)?;
        }
        ensure!(!info.area.is_empty(), "it is not visible right now");
        Ok(Spot {
            point: info.area.center(),
            windows_front_to_back: desktop
                .element_reader
                .window_of(element)
                .into_iter()
                .collect(),
            element: Some(element.clone()),
        })
    }

    pub fn spot_of_written_text(
        desktop: &Desktop,
        focus: Focus,
        text: &str,
    ) -> Result<Option<Spot>> {
        ensure!(
            !Self::has_lost_its_window(desktop, focus),
            Self::WINDOW_HAS_CLOSED
        );
        let scene = Self::scene_in_focus(desktop, focus)?;
        let frame = SceneCapturer::capture(&scene)?;
        let is_on_tooltip = |area: &Area| {
            WindowFinder::popup_at(area.center())
                .is_some_and(|popup| desktop.element_reader.is_tooltip(popup))
        };
        Ok(TextRecognizer::find(&frame, text)?
            .iter()
            .find(|written| !is_on_tooltip(&written.area))
            .map(|written| ViewBook::spot_in_scene(&scene, written.area.center())))
    }

    pub fn element_id(target: &Target) -> Result<ElementId> {
        match target {
            Target::Named(name) => ElementId::parse(name),
            Target::Point(_) => None,
        }
        .context("this action needs an element id like \"e12\" or a label, not a point")
    }

    pub fn find_control(
        desktop: &mut Desktop,
        focus: Focus,
        label: &str,
        effort: Effort,
    ) -> Option<FoundElement> {
        let mut best: Option<LabelMatch> = None;
        for window in Self::windows_and_popups_to_search(desktop, focus) {
            let reader = &mut desktop.element_reader;
            let Ok(Some(candidate)) = reader.find_by_label(window.id.handle(), label, effort)
            else {
                continue;
            };
            if candidate.fit == LabelFit::PERFECT {
                return Some(candidate.control);
            }
            if best.as_ref().is_none_or(|best| candidate.fit > best.fit) {
                best = Some(candidate);
            }
        }
        best.map(|best| best.control)
    }

    pub fn no_such_control(desktop: &Desktop, focus: Focus, label: &str) -> String {
        let searched = Self::windows_to_search(desktop, focus)
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(" or ");
        if searched.is_empty() {
            return format!(
                "nothing was searched for \"{label}\": {}",
                Self::WINDOW_HAS_CLOSED
            );
        }
        format!("no visible control is labelled \"{label}\" in {searched}")
    }

    pub fn scene_in_focus(desktop: &Desktop, focus: Focus) -> Result<Scene> {
        let view = desktop.views.find(focus.view);
        let detail = view.map_or(Detail::Normal, |view| view.scene.detail);
        let window =
            Self::opened_window(focus).filter(|window| WindowFinder::is_on_screen(window.id));
        match (window, view) {
            (Some(window), _) => Ok(SceneFinder::of_window(window, detail)),
            (None, Some(view)) => SceneFinder::same_as(view),
            (None, None) => SceneFinder::active_monitor(detail),
        }
    }

    pub fn window(desktop: &Desktop, focus: Focus, requested: Option<&str>) -> Result<WindowInfo> {
        if let Some(query) = requested {
            return WindowFinder::find(query);
        }
        Self::windows_to_search(desktop, focus)
            .into_iter()
            .next()
            .context("no window is active; name one with window")
    }

    pub fn windows_to_search(desktop: &Desktop, focus: Focus) -> Vec<WindowInfo> {
        let Some(preferred) = Self::named_window(desktop, focus) else {
            return WindowFinder::active()
                .filter(|_| !Self::has_lost_its_window(desktop, focus))
                .into_iter()
                .collect();
        };
        let dialog_in_front = WindowFinder::active().filter(|active| {
            let is_other_main_window = WindowFinder::has_taskbar_button(active.id)
                && focus.front.windows_before().contains(&active.id);
            active.process_id == preferred.process_id
                && active.id != preferred.id
                && !is_other_main_window
        });
        dialog_in_front.into_iter().chain([preferred]).collect()
    }

    pub fn named_window(desktop: &Desktop, focus: Focus) -> Option<WindowInfo> {
        Self::opened_window(focus).or_else(|| {
            desktop
                .views
                .named_window(focus.view)
                .and_then(|window| WindowFinder::describe(window).ok())
        })
    }

    pub fn unexpected_window_in_front(desktop: &Desktop, focus: Focus) -> Option<WindowInfo> {
        focus
            .front
            .unexpected(&Self::ids_of_named_windows(desktop, focus))
    }

    pub fn ids_of_named_windows(desktop: &Desktop, focus: Focus) -> Vec<WindowId> {
        let opened = focus.window.map(|window| window.id);
        opened
            .into_iter()
            .chain(desktop.views.named_window(focus.view))
            .collect()
    }

    fn has_lost_its_window(desktop: &Desktop, focus: Focus) -> bool {
        !focus.front.is_nothing_known_yet()
            && Self::unexpected_window_in_front(desktop, focus).is_some()
            && Self::named_window(desktop, focus).is_none()
    }

    fn opened_window(focus: Focus) -> Option<WindowInfo> {
        focus.window.and_then(|window| {
            WindowFinder::window_or_successor(window, focus.front.windows_before())
        })
    }

    fn windows_and_popups_to_search(desktop: &Desktop, focus: Focus) -> Vec<WindowInfo> {
        Self::windows_to_search(desktop, focus)
            .into_iter()
            .flat_map(|window| {
                WindowFinder::popups_of(window.id)
                    .into_iter()
                    .chain([window])
            })
            .collect()
    }

    fn spot_in_view(desktop: &Desktop, focus: Focus, x: f64, y: f64) -> Result<Spot> {
        let view = desktop.views.resolve(focus.view)?;
        Ok(view.spot(view.point_on_screen(x, y)))
    }

    fn written_point(text: &str) -> Option<[f64; 2]> {
        let numbers: Vec<f64> = text
            .trim_matches(['[', ']', '(', ')'])
            .split(',')
            .map(|part| part.trim().parse())
            .collect::<std::result::Result<_, _>>()
            .ok()?;
        numbers.try_into().ok()
    }
}

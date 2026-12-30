use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};

use super::models::{Focus, Target};
use crate::desktop::Desktop;
use crate::element::{
    Effort, ElementActor, ElementId, ElementInfo, ElementReader, FoundElement, LabelFit,
    LabelMatch, UiElement,
};
use crate::geometry::Area;
use crate::input::Pacer;
use crate::look::{SceneCapturer, SceneFinder};
use crate::ocr::TextRecognizer;
use crate::screen::Detail;
use crate::view::{Scene, Spot, ViewBook};
use crate::window::{WindowFinder, WindowId, WindowInfo};

pub struct TargetResolver;

impl TargetResolver {
    const LONGEST_SCROLL: Duration = Duration::from_millis(3000);
    const LONGEST_SILENCE_WHILE_SCROLLING: Duration = Duration::from_millis(700);
    const HITS_THAT_CONFIRM_REST: u32 = 3;
    const SCROLL_INTERVAL: Duration = Duration::from_millis(50);
    const MOST_RIVALS_TO_TELL: usize = 12;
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

    pub fn spot_without_label(
        desktop: &Desktop,
        focus: Focus,
        target: &Target,
        pacer: &Pacer,
    ) -> Result<Spot> {
        match target {
            Target::Point([x, y]) => Self::spot_in_view(desktop, focus, *x, *y),
            Target::Named(name) => {
                if let Some([x, y]) = Self::written_point(name) {
                    return Self::spot_in_view(desktop, focus, x, y);
                }
                let element = desktop.elements.get(Self::element_id(target)?)?;
                Self::spot_of_element(desktop, &element, pacer)
            }
        }
    }

    pub fn spot_of_element(desktop: &Desktop, element: &UiElement, pacer: &Pacer) -> Result<Spot> {
        let reader = &desktop.element_reader;
        let mut info = reader.refresh(element)?;
        if !info.is_in_sight() {
            info = Self::bring_into_sight(reader, element, pacer)?;
        }
        Ok(Spot {
            point: info.area.center(),
            windows_front_to_back: reader.window_of(element).into_iter().collect(),
            element: Some(element.clone()),
        })
    }

    pub fn with_reachable_point(desktop: &Desktop, spot: Spot) -> Spot {
        let reader = &desktop.element_reader;
        let window_on_top = WindowFinder::id_at(spot.point);
        let is_behind_another_window = spot
            .windows_front_to_back
            .first()
            .is_some_and(|&window| window_on_top != Some(window));
        let reachable_point = spot
            .element
            .as_ref()
            .filter(|_| !is_behind_another_window)
            .and_then(|element| {
                let area = reader.refresh(element).ok()?.area;
                reader.spots().reachable_point_on(element, area)
            });
        let Some(point) = reachable_point else {
            return spot;
        };
        let windows_front_to_back = if spot.windows_front_to_back.is_empty() {
            WindowFinder::id_at(point).into_iter().collect()
        } else {
            spot.windows_front_to_back
        };
        Spot {
            point,
            windows_front_to_back,
            ..spot
        }
    }

    pub fn bring_into_sight(
        reader: &ElementReader,
        element: &UiElement,
        pacer: &Pacer,
    ) -> Result<ElementInfo> {
        let is_app_scrolling = ElementActor::reveal(element).is_ok();
        let mut latest = reader.refresh(element)?;
        let mut last_move_at = Instant::now();
        let mut times_hit = 0;
        if is_app_scrolling {
            pacer.wait_until(Self::LONGEST_SCROLL, Self::SCROLL_INTERVAL, || {
                let area_before = latest.area;
                if let Ok(now) = reader.refresh(element) {
                    latest = now;
                }
                if latest.area != area_before {
                    last_move_at = Instant::now();
                }
                let is_hit = latest.is_in_sight()
                    && latest.area == area_before
                    && reader.spots().is_hit_at(element, latest.area.center());
                times_hit = if is_hit { times_hit + 1 } else { 0 };
                let is_at_rest = last_move_at.elapsed() >= Self::LONGEST_SILENCE_WHILE_SCROLLING;
                times_hit >= Self::HITS_THAT_CONFIRM_REST
                    || (is_at_rest && (latest.is_in_sight() || reader.lies_beyond_screen(element)))
            })?;
        }
        ensure!(
            latest.is_in_sight() || !reader.lies_beyond_screen(element),
            "it lies beyond the edge of the screen; maximize its window, or move it with place"
        );
        ensure!(
            latest.is_in_sight(),
            "it is out of sight and the app did not scroll to it; invoke or select it instead, or scroll there first"
        );
        Ok(latest)
    }

    pub fn spots_of_written_text(desktop: &Desktop, focus: Focus, text: &str) -> Result<Vec<Spot>> {
        ensure!(
            !Self::has_lost_its_window(desktop, focus),
            Self::WINDOW_HAS_CLOSED
        );
        let scene = Self::scene_in_focus(desktop, focus)?;
        if let Some(dialog) = Self::dialog_in_front(desktop, focus) {
            let spots = Self::spots_of_text_in(
                desktop,
                &SceneFinder::of_window(dialog, scene.detail),
                text,
            )?;
            if !spots.is_empty() {
                return Ok(spots);
            }
        }
        Self::spots_of_text_in(desktop, &scene, text)
    }

    fn spots_of_text_in(desktop: &Desktop, scene: &Scene, text: &str) -> Result<Vec<Spot>> {
        let frame = SceneCapturer::capture(scene)?;
        let is_on_tooltip = |area: &Area| {
            WindowFinder::popup_at(area.center())
                .is_some_and(|popup| desktop.element_reader.is_tooltip(popup))
        };
        let mut places = TextRecognizer::find(&frame, text)?;
        places.retain(|written| !is_on_tooltip(&written.area));
        let best_fit = places.first().map(|written| written.fit);
        Ok(places
            .iter()
            .take_while(|written| Some(written.fit) == best_fit)
            .map(|written| ViewBook::spot_in_scene(scene, written.area.center()))
            .collect())
    }

    pub fn list_places(desktop: &Desktop, focus: Focus, text: &str, spots: &[Spot]) -> String {
        let view = desktop.views.find(focus.view);
        let places: Vec<String> = spots
            .iter()
            .take(Self::MOST_RIVALS_TO_TELL)
            .map(|spot| {
                let point = view
                    .filter(|view| view.scene.area.contains(spot.point))
                    .map_or(spot.point, |view| view.point_in_image(spot.point));
                format!("{},{}", point.x, point.y)
            })
            .collect();
        format!(
            "\"{text}\" is written in {} places, so point at the one you mean: {}",
            spots.len(),
            places.join("; ")
        )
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
    ) -> Option<LabelMatch> {
        let mut best: Option<LabelMatch> = None;
        for window in Self::windows_popups_and_panels_to_search(desktop, focus) {
            let reader = &mut desktop.element_reader;
            let Ok(Some(candidate)) = reader.find_by_label(window.id.handle(), label, effort)
            else {
                continue;
            };
            if candidate.fit == LabelFit::PERFECT {
                return Some(candidate);
            }
            if best.as_ref().is_none_or(|best| candidate.fit > best.fit) {
                best = Some(candidate);
            }
        }
        best
    }

    pub fn list_all_that_fit(
        desktop: &mut Desktop,
        focus: Focus,
        label: &str,
        found: LabelMatch,
    ) -> String {
        let count = found.rivals.len() + 1;
        let all_that_fit = std::iter::once(found.innermost)
            .chain(found.rivals)
            .take(Self::MOST_RIVALS_TO_TELL)
            .map(|control| {
                let surroundings = desktop.element_reader.surroundings_of(&control);
                (control, surroundings)
            })
            .collect::<Vec<_>>();
        let (controls, surroundings): (Vec<FoundElement>, Vec<Option<String>>) =
            all_that_fit.into_iter().unzip();
        let view = desktop.views.find(focus.view).cloned();
        let lines: Vec<String> = desktop
            .elements
            .remember_listing(controls)
            .iter()
            .zip(surroundings)
            .map(|(info, surroundings)| {
                let point = view
                    .as_ref()
                    .filter(|view| {
                        info.is_in_sight() && view.scene.area.contains(info.area.center())
                    })
                    .map(|view| view.point_in_image(info.area.center()));
                let place =
                    point.map_or_else(String::new, |point| format!(" at {},{}", point.x, point.y));
                let surroundings =
                    surroundings.map_or_else(String::new, |name| format!(", in \"{name}\""));
                format!("{} {info}{place}{surroundings}", info.id)
            })
            .collect();
        format!(
            "{count} controls fit \"{label}\", so use the id of the one you mean: {}",
            lines.join("; ")
        )
    }

    pub fn find_control_out_of_sight(
        desktop: &mut Desktop,
        focus: Focus,
        label: &str,
    ) -> Option<LabelMatch> {
        Self::windows_popups_and_panels_to_search(desktop, focus)
            .into_iter()
            .filter_map(|window| {
                desktop
                    .element_reader
                    .find_out_of_sight(window.id.handle(), label)
            })
            .reduce(|best, other| if other.fit > best.fit { other } else { best })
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
        format!("no control is labelled \"{label}\" in {searched}")
    }

    pub fn way_to_look_further(label: &str) -> String {
        format!(
            "if it is further along a list, scroll that list with until={{\"element\":\"{label}\"}}"
        )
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
        Self::dialog_in_front(desktop, focus)
            .into_iter()
            .chain([preferred])
            .collect()
    }

    fn dialog_in_front(desktop: &Desktop, focus: Focus) -> Option<WindowInfo> {
        let preferred = Self::named_window(desktop, focus)?;
        WindowFinder::active().filter(|active| {
            let is_other_main_window = WindowFinder::has_taskbar_button(active.id)
                && focus.front.windows_before().contains(&active.id);
            active.process_id == preferred.process_id
                && active.id != preferred.id
                && !is_other_main_window
        })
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

    fn windows_popups_and_panels_to_search(desktop: &Desktop, focus: Focus) -> Vec<WindowInfo> {
        let windows = Self::windows_to_search(desktop, focus);
        let system_panels: Vec<WindowInfo> = WindowFinder::system_panels()
            .into_iter()
            .filter(|panel| !windows.iter().any(|window| window.id == *panel))
            .filter_map(|panel| WindowFinder::describe(panel).ok())
            .collect();
        windows
            .into_iter()
            .flat_map(|window| {
                WindowFinder::popups_of(window.id)
                    .into_iter()
                    .chain([window])
            })
            .chain(system_panels)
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

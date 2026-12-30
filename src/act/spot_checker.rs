use crate::element::ElementReader;
use crate::view::Spot;
use crate::window::{WindowFinder, WindowId};

pub struct SpotChecker;

impl SpotChecker {
    pub fn is_under_passing_popup(reader: &ElementReader, spot: &Spot) -> bool {
        WindowFinder::popup_at(spot.point).is_some_and(|popup| {
            reader.is_tooltip(popup) || Self::window_no_longer_on_top(reader, spot).is_some()
        })
    }

    pub fn window_no_longer_on_top(reader: &ElementReader, spot: &Spot) -> Option<WindowId> {
        let on_top = WindowFinder::id_at(spot.point);
        if on_top.is_some_and(WindowFinder::is_layer_that_closes_panels) {
            return None;
        }
        let layout = WindowFinder::layout();
        let depth_of = |id: WindowId| layout.iter().position(|place| place.id == id);
        let depth_on_top = on_top.and_then(depth_of);
        spot.windows_front_to_back
            .iter()
            .copied()
            .find(|&expected| {
                let lets_clicks_through = depth_of(expected).is_some_and(|depth| {
                    depth_on_top.is_some_and(|depth_on_top| depth < depth_on_top)
                        && layout[depth].area.contains(spot.point)
                });
                !lets_clicks_through
            })
            .filter(|&expected| Some(expected) != on_top)
            .filter(|&expected| {
                let is_drawn_by_same_app = on_top
                    .is_some_and(|on_top| WindowFinder::belong_to_same_process(on_top, expected));
                let is_element_shown = spot
                    .element
                    .as_ref()
                    .is_some_and(|element| reader.spots().is_shown_at(element, spot.point));
                !(is_drawn_by_same_app && is_element_shown)
            })
    }
}

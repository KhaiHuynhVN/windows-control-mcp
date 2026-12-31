use std::time::{Duration, Instant};

use anyhow::Result;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomation, IUIAutomationElement, IUIAutomationTreeWalker, UIA_NativeWindowHandlePropertyId,
};

use super::constants::{
    DOCUMENT_ROLE, INTERACTIVE_ROLES, ROLES_THAT_HOLD_OTHER_CONTROLS, VAGUE_ROLES,
};
use super::helpers::{answer_within, role_name};
use super::models::{KnownElement, UiElement};
use super::mta_shared::MtaShared;
use crate::geometry::{Area, Point};

#[derive(Clone)]
pub struct SpotInspector {
    automation: MtaShared<IUIAutomation>,
    window_walker: MtaShared<IUIAutomationTreeWalker>,
}

impl SpotInspector {
    const LONGEST_WAIT: Duration = Duration::from_millis(400);
    const LONGEST_SEARCH_FOR_POINT: Duration = Duration::from_millis(250);
    const PROBES_PER_SIDE: i32 = 5;
    const DEEPEST_NESTING: usize = 100;
    const LAYERS_INSIDE_A_CONTROL: usize = 6;

    pub fn new(automation: MtaShared<IUIAutomation>) -> Result<Self> {
        let window_walker = unsafe {
            let has_no_window = automation
                .CreatePropertyCondition(UIA_NativeWindowHandlePropertyId, &VARIANT::from(0))?;
            automation.CreateTreeWalker(&automation.CreateNotCondition(&has_no_window)?)?
        };
        Ok(Self {
            automation,
            window_walker: MtaShared::new(window_walker),
        })
    }

    pub fn innermost_window_of(&self, element: &IUIAutomationElement) -> Option<HWND> {
        unsafe {
            self.window_walker
                .NormalizeElement(element)
                .and_then(|holder| holder.CurrentNativeWindowHandle())
        }
        .ok()
        .filter(|window| !window.is_invalid())
    }

    pub fn thing_at(&self, point: Point) -> Option<KnownElement> {
        let inspector = self.clone();
        answer_within(Self::LONGEST_WAIT, move || {
            let surface = inspector.element_at(point)?;
            let control = inspector
                .layers_inside_a_control(&surface)
                .find(Self::is_control);
            let thing = control.map_or(surface, UiElement::new);
            (!inspector.is_vague(&thing)).then(|| KnownElement::new(thing))
        })
        .flatten()
    }

    pub fn control_covering(&self, element: &UiElement, point: Point) -> Option<KnownElement> {
        let hit = self.element_at(point)?;
        if self.is_part_of(&hit, element) || self.is_within(&hit, element) {
            return None;
        }
        self.layers_inside_a_control(&hit)
            .find(Self::reacts_to_clicks)
            .map(UiElement::new)
            .filter(|control| !self.is_within(element, control))
            .map(KnownElement::new)
    }

    pub fn are_same_thing(&self, first: &KnownElement, second: &KnownElement) -> bool {
        self.are_same(&first.element, &second.element) || first.has_same_name_as(second)
    }

    pub fn is_shown_at(&self, element: &UiElement, point: Point) -> bool {
        self.element_at(point).is_some_and(|hit| {
            self.is_part_of(&hit, element)
                || self
                    .with_ancestors(element)
                    .any(|ancestor| self.are_same(&ancestor, &hit))
        })
    }

    pub fn is_hit_at(&self, element: &UiElement, point: Point) -> bool {
        self.element_at(point)
            .is_some_and(|hit| self.is_part_of(&hit, element) || self.is_within(&hit, element))
    }

    pub fn reachable_point_on(&self, element: &UiElement, area: Area) -> Option<Point> {
        let started_at = Instant::now();
        let center = area.center();
        let mut places: Vec<Point> = area.evenly_spread_points(Self::PROBES_PER_SIDE).collect();
        places.sort_by(|first, second| {
            first
                .distance_to(center)
                .total_cmp(&second.distance_to(center))
        });
        std::iter::once(center)
            .chain(places)
            .take_while(|_| started_at.elapsed() < Self::LONGEST_SEARCH_FOR_POINT)
            .find(|&point| self.is_hit_at(element, point))
    }

    pub fn is_within(&self, element: &IUIAutomationElement, whole: &UiElement) -> bool {
        self.with_ancestors(element)
            .any(|layer| self.are_same(&layer, whole))
    }

    pub fn layers_inside_a_control(
        &self,
        element: &IUIAutomationElement,
    ) -> impl Iterator<Item = IUIAutomationElement> {
        self.with_ancestors(element)
            .take(Self::LAYERS_INSIDE_A_CONTROL)
    }

    pub fn with_ancestors(
        &self,
        element: &IUIAutomationElement,
    ) -> impl Iterator<Item = IUIAutomationElement> {
        let walker = unsafe { self.automation.RawViewWalker() }.ok();
        std::iter::successors(Some(element.clone()), move |current| {
            unsafe { walker.as_ref()?.GetParentElement(current) }.ok()
        })
        .take(Self::DEEPEST_NESTING)
    }

    fn is_part_of(&self, hit: &IUIAutomationElement, element: &UiElement) -> bool {
        let wanted = KnownElement::new(element.clone());
        self.layers_inside_a_control(hit).any(|layer| {
            self.are_same(&layer, element)
                || wanted.reads_like(&KnownElement::new(UiElement::new(layer)))
        })
    }

    pub fn element_at(&self, point: Point) -> Option<UiElement> {
        unsafe { self.automation.ElementFromPoint(point.into()) }
            .ok()
            .map(UiElement::new)
    }

    fn reacts_to_clicks(element: &IUIAutomationElement) -> bool {
        let role = Self::role_of(element);
        INTERACTIVE_ROLES.contains(&role) && role != DOCUMENT_ROLE
    }

    fn is_control(element: &IUIAutomationElement) -> bool {
        let role = Self::role_of(element);
        INTERACTIVE_ROLES.contains(&role) && !ROLES_THAT_HOLD_OTHER_CONTROLS.contains(&role)
    }

    fn is_vague(&self, element: &IUIAutomationElement) -> bool {
        let role = Self::role_of(element);
        let is_empty = || {
            unsafe { self.automation.RawViewWalker() }
                .and_then(|walker| unsafe { walker.GetFirstChildElement(element) })
                .is_err()
        };
        VAGUE_ROLES.contains(&role) || (role == DOCUMENT_ROLE && is_empty())
    }

    fn role_of(element: &IUIAutomationElement) -> &'static str {
        unsafe { element.CurrentControlType() }.map_or_else(|_| "", role_name)
    }

    fn are_same(&self, first: &IUIAutomationElement, second: &IUIAutomationElement) -> bool {
        unsafe { self.automation.CompareElements(first, second) }
            .is_ok_and(|are_same| are_same.as_bool())
    }
}

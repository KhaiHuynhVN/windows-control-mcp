use std::fmt;

use serde::{Deserialize, Serialize};
use windows::Win32::UI::Accessibility::IUIAutomationElement;

use super::constants::{LINK_ROLE, SPLIT_BUTTON_ROLE, UNKNOWN_ROLE};
use super::helpers::role_name;
use super::mta_shared::MtaShared;
use crate::geometry::Area;
use crate::text::with_joined_marks;

pub type UiElement = MtaShared<IUIAutomationElement>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ElementId(pub u32);

impl ElementId {
    const PREFIX: char = 'e';

    pub fn parse(text: &str) -> Option<Self> {
        text.strip_prefix(Self::PREFIX)
            .and_then(|digits| digits.parse().ok())
            .map(Self)
    }
}

impl fmt::Display for ElementId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}{}", Self::PREFIX, self.0)
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Passage {
    pub above: Vec<String>,
    pub pointed_at: Vec<String>,
    pub below: Vec<String>,
}

impl Passage {
    pub const fn is_empty(&self) -> bool {
        self.above.is_empty() && self.pointed_at.is_empty() && self.below.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effort {
    Quick,
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckState {
    Unchecked,
    Checked,
    Mixed,
}

#[derive(Clone, Debug)]
pub struct ElementInfo {
    pub id: ElementId,
    pub depth: usize,
    pub role: &'static str,
    pub name: String,
    pub value: Option<String>,
    pub automation_id: String,
    pub area: Area,
    pub is_enabled: bool,
    pub is_offscreen: bool,
    pub is_focused: bool,
    pub is_password: bool,
    pub check_state: Option<CheckState>,
    pub is_expanded: Option<bool>,
    pub is_selected: Option<bool>,
}

impl ElementInfo {
    pub const fn is_in_sight(&self) -> bool {
        !self.is_offscreen && !self.area.is_empty()
    }

    pub fn showing_only(self, shown_part: Option<Area>) -> Self {
        Self {
            is_offscreen: self.is_offscreen || (!self.area.is_empty() && shown_part.is_none()),
            area: shown_part.unwrap_or(self.area),
            ..self
        }
    }
}

impl fmt::Display for ElementInfo {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.name.is_empty() && !self.automation_id.is_empty() {
            return write!(formatter, "{} #{}", self.role, self.automation_id);
        }
        let name_in_one_line = self.name.replace(['\r', '\n'], " ");
        write!(formatter, "{} \"{name_in_one_line}\"", self.role)
    }
}

pub struct KnownElement {
    pub element: UiElement,
    role: &'static str,
    name: String,
}

impl KnownElement {
    const LONGEST_SHOWN_NAME: usize = 60;

    pub fn new(element: UiElement) -> Self {
        Self {
            role: unsafe { element.CurrentControlType() }.map_or(UNKNOWN_ROLE, role_name),
            name: unsafe { element.CurrentName() }
                .map(|name| with_joined_marks(name.display().to_string()))
                .unwrap_or_default(),
            element,
        }
    }

    pub fn has_same_name_as(&self, other: &Self) -> bool {
        !self.name.is_empty() && self.name == other.name
    }

    pub fn reads_like(&self, other: &Self) -> bool {
        self.has_same_name_as(other) && self.role == other.role
    }
}

impl fmt::Display for KnownElement {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name_in_one_line: String = self
            .name
            .replace(['\r', '\n'], " ")
            .chars()
            .take(Self::LONGEST_SHOWN_NAME)
            .collect();
        write!(formatter, "{} \"{name_in_one_line}\"", self.role)
    }
}

#[derive(Clone)]
pub struct FoundElement {
    pub element: UiElement,
    pub info: ElementInfo,
}

impl FoundElement {
    const WIDEST_GAP_IN_SPLIT_BUTTON: i32 = 3;

    pub fn leads_to_same_place_as(&self, other: &Self) -> bool {
        let is_nested = self.is_inside(other) || other.is_inside(self);
        let is_same_link = self.info.role == LINK_ROLE
            && other.info.role == LINK_ROLE
            && self.info.value.is_some()
            && self.info.value == other.info.value;
        let are_halves_of_split_button = [self, other]
            .iter()
            .any(|half| half.info.role == SPLIT_BUTTON_ROLE)
            && self
                .info
                .area
                .grown_by(Self::WIDEST_GAP_IN_SPLIT_BUTTON)
                .intersection(other.info.area)
                .is_some();
        is_nested || is_same_link || are_halves_of_split_button
    }

    pub fn is_inside(&self, other: &Self) -> bool {
        let (area, other_area) = (self.info.area, other.info.area);
        other_area.contains(area.center()) && area.pixel_count() <= other_area.pixel_count()
    }
}

#[derive(Clone)]
pub struct TextHolder {
    pub element: UiElement,
    pub is_document: bool,
    pub shows_pdf: bool,
}

#[derive(Clone)]
pub struct MainText {
    pub element: UiElement,
    pub text: String,
    pub is_still_loading: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Closeness {
    PartOfName,
    Identifier,
    WholeName,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LabelFit {
    pub closeness: Closeness,
    pub is_interactive: bool,
    pub is_enabled: bool,
}

impl LabelFit {
    pub const PERFECT: Self = Self {
        closeness: Closeness::WholeName,
        is_interactive: true,
        is_enabled: true,
    };
}

#[derive(Clone)]
pub struct LabelMatch {
    pub fit: LabelFit,
    pub control: FoundElement,
    pub innermost: FoundElement,
    pub rivals: Vec<FoundElement>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ElementIdentity {
    pub runtime_id: Vec<i32>,
    pub role: &'static str,
    pub automation_id: String,
    pub name: String,
    pub earlier_twins: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sight {
    InSight,
    OutOfSight,
}

#[derive(Clone, Debug, Default)]
pub struct ElementQuery {
    pub find: Option<String>,
    pub inside: Option<Area>,
    pub reaches_out_of_sight: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ElementListing {
    pub elements: Vec<ElementInfo>,
    pub out_of_sight: Vec<ElementInfo>,
    pub omitted_count: usize,
    pub is_incomplete: bool,
}

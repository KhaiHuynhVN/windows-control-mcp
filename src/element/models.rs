use std::fmt;

use windows::Win32::UI::Accessibility::{IUIAutomationElement, UIA_CONTROLTYPE_ID};
use windows::core::BSTR;

use super::mta_shared::MtaShared;
use crate::geometry::Area;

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

impl fmt::Display for ElementInfo {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.name.is_empty() && !self.automation_id.is_empty() {
            return write!(formatter, "{} #{}", self.role, self.automation_id);
        }
        let name_in_one_line = self.name.replace(['\r', '\n'], " ");
        write!(formatter, "{} \"{name_in_one_line}\"", self.role)
    }
}

pub struct Landmark {
    pub element: UiElement,
    name_and_role: Option<(BSTR, UIA_CONTROLTYPE_ID)>,
}

impl Landmark {
    pub fn new(element: UiElement) -> Self {
        Self {
            name_and_role: Self::name_and_role_of(&element),
            element,
        }
    }

    pub fn reads_like(&self, other: &IUIAutomationElement) -> bool {
        self.name_and_role
            .as_ref()
            .is_some_and(|(name, _)| !name.is_empty())
            && self.name_and_role == Self::name_and_role_of(other)
    }

    fn name_and_role_of(element: &IUIAutomationElement) -> Option<(BSTR, UIA_CONTROLTYPE_ID)> {
        unsafe {
            Some((
                element.CurrentName().ok()?,
                element.CurrentControlType().ok()?,
            ))
        }
    }
}

#[derive(Clone)]
pub struct FoundElement {
    pub element: UiElement,
    pub info: ElementInfo,
}

#[derive(Clone)]
pub struct TextHolder {
    pub element: UiElement,
    pub shows_pdf: bool,
}

#[derive(Clone)]
pub struct MainText {
    pub element: UiElement,
    pub text: String,
    pub is_still_loading: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LabelFit {
    pub is_exact: bool,
    pub is_interactive: bool,
    pub is_enabled: bool,
}

impl LabelFit {
    pub const PERFECT: Self = Self {
        is_exact: true,
        is_interactive: true,
        is_enabled: true,
    };
}

#[derive(Clone)]
pub struct LabelMatch {
    pub fit: LabelFit,
    pub control: FoundElement,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ElementIdentity {
    pub runtime_id: Vec<i32>,
    pub role: &'static str,
    pub automation_id: String,
    pub name: String,
    pub earlier_twins: usize,
}

#[derive(Clone, Debug, Default)]
pub struct ElementQuery {
    pub find: Option<String>,
    pub inside: Option<Area>,
}

#[derive(Clone, Debug, Default)]
pub struct ElementListing {
    pub elements: Vec<ElementInfo>,
    pub omitted_count: usize,
    pub is_incomplete: bool,
}

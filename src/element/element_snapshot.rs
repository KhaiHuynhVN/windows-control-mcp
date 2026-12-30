use windows::Win32::Foundation::HWND;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    ExpandCollapseState_Collapsed, ExpandCollapseState_Expanded,
    ExpandCollapseState_PartiallyExpanded, IUIAutomationElement, IUIAutomationElementArray,
    ToggleState_Off, ToggleState_On, UIA_ExpandCollapseExpandCollapseStatePropertyId,
    UIA_IsKeyboardFocusablePropertyId, UIA_PROPERTY_ID, UIA_SelectionItemIsSelectedPropertyId,
    UIA_ToggleToggleStatePropertyId, UIA_ValueValuePropertyId,
};
use windows::core::BSTR;

use super::constants::UNKNOWN_ROLE;
use super::helpers::role_name;
use super::models::{CheckState, ElementId, ElementInfo};
use crate::geometry::Area;
use crate::text::with_joined_marks;

pub struct ElementSnapshot;

impl ElementSnapshot {
    const LONGEST_VALUE: usize = 200;

    pub fn describe(element: &IUIAutomationElement) -> ElementInfo {
        unsafe {
            let is_password = element.CachedIsPassword().is_ok_and(|flag| flag.as_bool());
            ElementInfo {
                id: ElementId(0),
                depth: 0,
                role: element.CachedControlType().map_or(UNKNOWN_ROLE, role_name),
                name: element
                    .CachedName()
                    .map(|name| with_joined_marks(name.display().to_string()))
                    .unwrap_or_default(),
                value: Self::whole_value(element)
                    .map(|value| Self::shorten(&value))
                    .filter(|value| !value.is_empty()),
                automation_id: element
                    .CachedAutomationId()
                    .map(|automation_id| automation_id.display().to_string())
                    .unwrap_or_default(),
                area: Self::area(element),
                is_enabled: element.CachedIsEnabled().is_ok_and(|flag| flag.as_bool()),
                is_offscreen: Self::is_offscreen(element),
                is_focused: element
                    .CachedHasKeyboardFocus()
                    .is_ok_and(|flag| flag.as_bool()),
                is_password,
                check_state: Self::property::<i32>(element, UIA_ToggleToggleStatePropertyId)
                    .map(Self::check_state),
                is_expanded: Self::property::<i32>(
                    element,
                    UIA_ExpandCollapseExpandCollapseStatePropertyId,
                )
                .and_then(Self::expansion),
                is_selected: Self::property::<bool>(element, UIA_SelectionItemIsSelectedPropertyId),
            }
        }
    }

    pub fn is_offscreen(element: &IUIAutomationElement) -> bool {
        unsafe { element.CachedIsOffscreen() }.is_ok_and(|flag| flag.as_bool())
    }

    pub fn whole_value(element: &IUIAutomationElement) -> Option<String> {
        let is_password = unsafe { element.CachedIsPassword() }.is_ok_and(|flag| flag.as_bool());
        (!is_password)
            .then(|| Self::property::<BSTR>(element, UIA_ValueValuePropertyId))
            .flatten()
            .map(|value| with_joined_marks(value.display().to_string()))
    }

    pub fn area(element: &IUIAutomationElement) -> Area {
        unsafe { element.CachedBoundingRectangle() }.map_or(Area::new(0, 0, 0, 0), Area::from)
    }

    pub fn window_handle(element: &IUIAutomationElement) -> Option<HWND> {
        unsafe { element.CachedNativeWindowHandle() }
            .ok()
            .filter(|handle| !handle.is_invalid())
    }

    pub fn accepts_keyboard(element: &IUIAutomationElement) -> bool {
        Self::property(element, UIA_IsKeyboardFocusablePropertyId).unwrap_or_default()
    }

    pub fn current_flag(element: &IUIAutomationElement, property: UIA_PROPERTY_ID) -> Option<bool> {
        let value = unsafe { element.GetCurrentPropertyValueEx(property, true) }.ok()?;
        bool::try_from(&value).ok()
    }

    pub fn children(element: &IUIAutomationElement) -> Vec<IUIAutomationElement> {
        unsafe { element.GetCachedChildren() }
            .map(|children| Self::items(&children))
            .unwrap_or_default()
    }

    pub fn items(array: &IUIAutomationElementArray) -> Vec<IUIAutomationElement> {
        (0..unsafe { array.Length() }.unwrap_or(0))
            .filter_map(|index| unsafe { array.GetElement(index) }.ok())
            .collect()
    }

    fn property<T>(element: &IUIAutomationElement, property: UIA_PROPERTY_ID) -> Option<T>
    where
        T: for<'value> TryFrom<&'value VARIANT>,
    {
        let value = unsafe { element.GetCachedPropertyValueEx(property, true) }.ok()?;
        T::try_from(&value).ok()
    }

    const fn check_state(state: i32) -> CheckState {
        if state == ToggleState_On.0 {
            CheckState::Checked
        } else if state == ToggleState_Off.0 {
            CheckState::Unchecked
        } else {
            CheckState::Mixed
        }
    }

    const fn expansion(state: i32) -> Option<bool> {
        if state == ExpandCollapseState_Collapsed.0 {
            Some(false)
        } else if state == ExpandCollapseState_Expanded.0
            || state == ExpandCollapseState_PartiallyExpanded.0
        {
            Some(true)
        } else {
            None
        }
    }

    fn shorten(text: &str) -> String {
        if text.chars().count() <= Self::LONGEST_VALUE {
            return text.to_owned();
        }
        text.chars()
            .take(Self::LONGEST_VALUE)
            .chain(['…'])
            .collect()
    }
}

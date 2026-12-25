use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Accessibility::{
    IUIAutomationElement, IUIAutomationExpandCollapsePattern, IUIAutomationInvokePattern,
    IUIAutomationLegacyIAccessiblePattern, IUIAutomationRangeValuePattern,
    IUIAutomationScrollItemPattern, IUIAutomationSelectionItemPattern, IUIAutomationTextPattern,
    IUIAutomationTogglePattern, IUIAutomationValuePattern, UIA_ExpandCollapsePatternId,
    UIA_InvokePatternId, UIA_LegacyIAccessiblePatternId, UIA_PATTERN_ID, UIA_RangeValuePatternId,
    UIA_ScrollItemPatternId, UIA_SelectionItemPatternId, UIA_TextPatternId, UIA_TogglePatternId,
    UIA_ValuePatternId,
};
use windows::Win32::UI::Controls::EM_SETSEL;
use windows::Win32::UI::WindowsAndMessaging::{CB_SHOWDROPDOWN, SendMessageW};
use windows::core::{BSTR, Interface};

use super::document_reader::DocumentReader;
use super::helpers::answer_within;
use super::models::UiElement;
use crate::geometry::Area;
use crate::text::{position_after_same_letters, with_joined_marks, with_tidy_lines};
use crate::window::WindowFinder;

type PatternResult = windows::core::Result<()>;

pub struct ElementActor;

impl ElementActor {
    const LONGEST_PATTERN_CALL: Duration = Duration::from_millis(1500);
    const LONGEST_READING_OF_VALUE: Duration = Duration::from_millis(400);
    const LONGEST_VALUE_TO_TELL: usize = 100;
    const CLASSIC_EDIT_CLASS: &str = "Edit";
    const CLASSIC_COMBO_BOX_CLASS: &str = "ComboBox";

    pub fn invoke(element: &UiElement) -> Result<()> {
        Self::run(element, |element| {
            Self::with::<IUIAutomationInvokePattern>(
                element,
                UIA_InvokePatternId,
                |pattern| unsafe { pattern.Invoke() },
            )
            .or_else(|| Self::toggle_pattern(element))
            .or_else(|| Self::select_pattern(element))
            .or_else(|| {
                Self::with::<IUIAutomationExpandCollapsePattern>(
                    element,
                    UIA_ExpandCollapsePatternId,
                    |pattern| unsafe { pattern.Expand() },
                )
            })
            .or_else(|| {
                Self::with::<IUIAutomationLegacyIAccessiblePattern>(
                    element,
                    UIA_LegacyIAccessiblePatternId,
                    |pattern| unsafe { pattern.DoDefaultAction() },
                )
            })
        })
    }

    pub fn toggle(element: &UiElement) -> Result<()> {
        Self::run(element, Self::toggle_pattern)
    }

    pub fn select(element: &UiElement) -> Result<()> {
        Self::run(element, Self::select_pattern)
    }

    pub fn expand(element: &UiElement) -> Result<()> {
        Self::run(element, |element| {
            Self::with::<IUIAutomationExpandCollapsePattern>(
                element,
                UIA_ExpandCollapsePatternId,
                |pattern| unsafe { pattern.Expand() },
            )
            .or_else(|| Self::drop_classic_list(element, true))
        })
    }

    pub fn collapse(element: &UiElement) -> Result<()> {
        Self::run(element, |element| {
            Self::with::<IUIAutomationExpandCollapsePattern>(
                element,
                UIA_ExpandCollapsePatternId,
                |pattern| unsafe { pattern.Collapse() },
            )
            .or_else(|| Self::drop_classic_list(element, false))
        })
    }

    pub fn reveal(element: &UiElement) -> Result<()> {
        Self::run(element, |element| {
            Self::with::<IUIAutomationScrollItemPattern>(
                element,
                UIA_ScrollItemPatternId,
                |pattern| unsafe { pattern.ScrollIntoView() },
            )
        })
    }

    pub fn set_value(element: &UiElement, value: &str) -> Result<()> {
        let value = value.to_owned();
        Self::run(element, move |element| {
            let as_text = Self::with::<IUIAutomationValuePattern>(
                element,
                UIA_ValuePatternId,
                |pattern| unsafe { pattern.SetValue(&BSTR::from(&value)) },
            );
            if as_text.as_ref().is_some_and(PatternResult::is_ok) {
                return as_text;
            }
            let as_number = value.trim().parse().ok().and_then(|number| {
                Self::with::<IUIAutomationRangeValuePattern>(
                    element,
                    UIA_RangeValuePatternId,
                    |pattern| unsafe { pattern.SetValue(number) },
                )
            });
            as_number.or(as_text)
        })
    }

    pub fn value_other_than(element: &UiElement, wanted: &str) -> Option<String> {
        let element = element.clone();
        answer_within(Self::LONGEST_READING_OF_VALUE, move || {
            Self::current_value(&element)
        })
        .flatten()
        .filter(|value| with_tidy_lines(value) != with_tidy_lines(wanted))
        .map(|value| value.chars().take(Self::LONGEST_VALUE_TO_TELL).collect())
    }

    pub fn select_all_text(element: &UiElement) -> Result<()> {
        Self::run(element, |element| {
            Self::with::<IUIAutomationTextPattern>(element, UIA_TextPatternId, |pattern| unsafe {
                pattern.DocumentRange()?.Select()
            })
            .filter(PatternResult::is_ok)
            .or_else(|| Self::select_all_in_classic_edit(element))
        })
    }

    pub fn focus(element: &UiElement) -> Result<()> {
        unsafe { element.SetFocus() }.context("the element refused keyboard focus")
    }

    pub fn read_text(element: &UiElement) -> Result<String> {
        let is_password = unsafe { element.CurrentIsPassword() }.is_ok_and(|flag| flag.as_bool());
        ensure!(!is_password, "a password field is never read");
        if let Ok(text) = DocumentReader::of(element).and_then(|reader| reader.text()) {
            return Ok(text);
        }
        let text = unsafe {
            element
                .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                .and_then(|pattern| pattern.CurrentValue())
                .or_else(|_| element.CurrentName())
        }
        .context("the element holds no readable text")?;
        Ok(with_tidy_lines(&text.display().to_string()))
    }

    pub fn position_in_view(element: &UiElement, text: &str, shown_area: Area) -> Option<usize> {
        DocumentReader::of(element)
            .and_then(|reader| reader.text_above_view(shown_area))
            .ok()
            .map(|text_above_view| position_after_same_letters(text, &text_above_view))
    }

    fn current_value(element: &UiElement) -> Option<String> {
        unsafe {
            if element.CurrentIsPassword().is_ok_and(|flag| flag.as_bool()) {
                return None;
            }
            element
                .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                .and_then(|pattern| pattern.CurrentValue())
                .map(|text| with_joined_marks(text.display().to_string()))
                .or_else(|_| {
                    element
                        .GetCurrentPatternAs::<IUIAutomationRangeValuePattern>(
                            UIA_RangeValuePatternId,
                        )
                        .and_then(|pattern| pattern.CurrentValue())
                        .map(|number| number.to_string())
                })
                .ok()
        }
    }

    fn run(
        element: &UiElement,
        act: impl FnOnce(&IUIAutomationElement) -> Option<PatternResult> + Send + 'static,
    ) -> Result<()> {
        let element = element.clone();
        match answer_within(Self::LONGEST_PATTERN_CALL, move || act(&element)) {
            Some(Some(finished)) => finished.context("the element refused that action"),
            Some(None) => bail!("the element does not support that action; click it instead"),
            None => Ok(()),
        }
    }

    fn with<P: Interface>(
        element: &IUIAutomationElement,
        pattern_id: UIA_PATTERN_ID,
        act: impl FnOnce(P) -> PatternResult,
    ) -> Option<PatternResult> {
        unsafe { element.GetCurrentPatternAs::<P>(pattern_id) }
            .ok()
            .map(act)
    }

    fn select_all_in_classic_edit(element: &IUIAutomationElement) -> Option<PatternResult> {
        Self::send_to_classic_control(
            element,
            Self::CLASSIC_EDIT_CLASS,
            EM_SETSEL,
            WPARAM(0),
            LPARAM(-1),
        )
    }

    fn drop_classic_list(element: &IUIAutomationElement, is_open: bool) -> Option<PatternResult> {
        Self::send_to_classic_control(
            element,
            Self::CLASSIC_COMBO_BOX_CLASS,
            CB_SHOWDROPDOWN,
            WPARAM(usize::from(is_open)),
            LPARAM(0),
        )
    }

    fn send_to_classic_control(
        element: &IUIAutomationElement,
        class: &str,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Option<PatternResult> {
        let control = unsafe { element.CurrentNativeWindowHandle() }.ok()?;
        (WindowFinder::base_class_name(control) == class).then(|| {
            unsafe { SendMessageW(control, message, Some(wparam), Some(lparam)) };
            Ok(())
        })
    }

    fn toggle_pattern(element: &IUIAutomationElement) -> Option<PatternResult> {
        Self::with::<IUIAutomationTogglePattern>(element, UIA_TogglePatternId, |pattern| unsafe {
            pattern.Toggle()
        })
    }

    fn select_pattern(element: &IUIAutomationElement) -> Option<PatternResult> {
        Self::with::<IUIAutomationSelectionItemPattern>(
            element,
            UIA_SelectionItemPatternId,
            |pattern| unsafe { pattern.Select() },
        )
    }
}

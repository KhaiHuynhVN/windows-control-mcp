use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use windows::Win32::UI::Accessibility::{
    ExpandCollapseState, ExpandCollapseState_Collapsed, ExpandCollapseState_Expanded,
    IUIAutomationElement, IUIAutomationExpandCollapsePattern, IUIAutomationInvokePattern,
    IUIAutomationLegacyIAccessiblePattern, IUIAutomationRangeValuePattern,
    IUIAutomationScrollItemPattern, IUIAutomationSelectionItemPattern, IUIAutomationTextPattern,
    IUIAutomationTogglePattern, IUIAutomationValuePattern, IUIAutomationVirtualizedItemPattern,
    UIA_ComboBoxControlTypeId, UIA_ExpandCollapsePatternId, UIA_InvokePatternId,
    UIA_LegacyIAccessiblePatternId, UIA_PATTERN_ID, UIA_RangeValuePatternId,
    UIA_ScrollItemPatternId, UIA_SelectionItemPatternId, UIA_TabItemControlTypeId,
    UIA_TextPatternId, UIA_TogglePatternId, UIA_ValuePatternId, UIA_VirtualizedItemPatternId,
};
use windows::core::{BSTR, Interface};

use super::classic_control::ClassicControl;
use super::document_reader::DocumentReader;
use super::helpers::answer_within;
use super::models::UiElement;
use crate::geometry::Area;
use crate::text::{position_after_same_letters, with_joined_marks, with_tidy_lines};

type PatternResult = windows::core::Result<()>;

pub struct ElementActor;

impl ElementActor {
    const LONGEST_PATTERN_CALL: Duration = Duration::from_millis(1500);
    const LONGEST_READING_OF_VALUE: Duration = Duration::from_millis(400);
    const LONGEST_VALUE_TO_TELL: usize = 100;
    const CLICK_INSTEAD: &str = "click it instead";
    const TYPE_INSTEAD: &str = "click it and type instead";

    pub fn invoke(element: &UiElement) -> Result<()> {
        Self::run(element, |element| {
            Self::is_in_classic_combo_box(element)
                .then(|| Self::select_pattern(element))
                .flatten()
                .or_else(|| {
                    Self::with::<IUIAutomationInvokePattern>(
                        element,
                        UIA_InvokePatternId,
                        |pattern| unsafe { pattern.Invoke() },
                    )
                })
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
                |pattern| {
                    unsafe { pattern.Expand() }
                        .or_else(Self::unless_already(&pattern, ExpandCollapseState_Expanded))
                },
            )
            .or_else(|| Self::drop_classic_list(element, true))
        })
    }

    pub fn collapse(element: &UiElement) -> Result<()> {
        Self::run(element, |element| {
            Self::with::<IUIAutomationExpandCollapsePattern>(
                element,
                UIA_ExpandCollapsePatternId,
                |pattern| {
                    unsafe { pattern.Collapse() }.or_else(Self::unless_already(
                        &pattern,
                        ExpandCollapseState_Collapsed,
                    ))
                },
            )
            .or_else(|| Self::drop_classic_list(element, false))
        })
    }

    pub fn toggle_state(element: &UiElement) -> Option<i32> {
        Self::read(element, |element| {
            unsafe {
                element
                    .GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
                    .and_then(|pattern| pattern.CurrentToggleState())
            }
            .ok()
            .map(|state| state.0)
        })
    }

    pub fn is_selected(element: &UiElement) -> Option<bool> {
        Self::read(element, |element| {
            unsafe {
                element
                    .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                        UIA_SelectionItemPatternId,
                    )
                    .and_then(|pattern| pattern.CurrentIsSelected())
            }
            .ok()
            .map(|flag| flag.as_bool())
        })
    }

    pub fn is_expanded(element: &UiElement) -> Option<bool> {
        let state = Self::read(element, |element| {
            unsafe {
                element
                    .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                        UIA_ExpandCollapsePatternId,
                    )
                    .and_then(|pattern| pattern.CurrentExpandCollapseState())
            }
            .ok()
        })?;
        [
            (ExpandCollapseState_Collapsed, false),
            (ExpandCollapseState_Expanded, true),
        ]
        .into_iter()
        .find_map(|(known_state, is_expanded)| (state == known_state).then_some(is_expanded))
    }

    pub fn offers_choices(element: &UiElement) -> bool {
        unsafe {
            element
                .CurrentControlType()
                .is_ok_and(|role| role == UIA_ComboBoxControlTypeId)
                && element
                    .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                        UIA_ExpandCollapsePatternId,
                    )
                    .is_ok()
        }
    }

    pub fn reveal(element: &UiElement) -> Result<()> {
        Self::run(element, |element| {
            Self::scroll_pattern(element)
                .or_else(|| Self::tab_pattern(element))
                .or_else(|| Self::focus_pattern(element))
        })
    }

    pub fn scroll_to(element: &UiElement) -> Result<()> {
        Self::run(element, Self::scroll_pattern)
    }

    pub fn set_value(element: &UiElement, value: &str) -> Result<()> {
        let value = value.to_owned();
        Self::run_or_advise(element, Self::TYPE_INSTEAD, move |element| {
            let has_classic_control_taken_it =
                ClassicControl::of(element).is_some_and(|control| control.put_text(&value));
            if has_classic_control_taken_it {
                return Some(Ok(()));
            }
            let as_text = Self::with::<IUIAutomationValuePattern>(
                element,
                UIA_ValuePatternId,
                |pattern| unsafe { pattern.SetValue(&BSTR::from(&value)) },
            );
            if as_text.as_ref().is_some_and(PatternResult::is_ok) {
                Self::put_ignored_value_inside(element, &value);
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
        Self::read(element, Self::current_value)
            .filter(|value| with_tidy_lines(value) != with_tidy_lines(wanted))
            .map(|value| value.chars().take(Self::LONGEST_VALUE_TO_TELL).collect())
    }

    pub fn select_all_text(element: &UiElement) -> Result<()> {
        Self::run(element, |element| {
            Self::with::<IUIAutomationTextPattern>(element, UIA_TextPatternId, |pattern| unsafe {
                pattern.DocumentRange()?.Select()
            })
            .filter(PatternResult::is_ok)
            .or_else(|| {
                ClassicControl::of(element)
                    .is_some_and(|control| control.select_all_text())
                    .then_some(Ok(()))
            })
        })
    }

    pub fn paste_into_classic_field_in_focus() -> bool {
        answer_within(Self::LONGEST_PATTERN_CALL, || {
            ClassicControl::in_focus().is_some_and(|field| field.paste())
        })
        .unwrap_or(true)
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
                .map(|value| value.display().to_string())
        }
        .ok()
        .or_else(|| ClassicControl::of(element)?.whole_text())
        .or_else(|| {
            unsafe { element.CurrentName() }
                .ok()
                .map(|name| name.display().to_string())
        })
        .context("the element holds no readable text")?;
        Ok(with_tidy_lines(&text))
    }

    pub fn position_in_view(element: &UiElement, text: &str, shown_area: Area) -> Option<usize> {
        DocumentReader::of(element)
            .and_then(|reader| reader.text_above_view(shown_area))
            .ok()
            .map(|text_above_view| position_after_same_letters(text, &text_above_view))
    }

    fn current_value(element: &IUIAutomationElement) -> Option<String> {
        unsafe {
            if element.CurrentIsPassword().is_ok_and(|flag| flag.as_bool()) {
                return None;
            }
            let as_text = element
                .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                .and_then(|pattern| pattern.CurrentValue())
                .map(|text| with_joined_marks(text.display().to_string()))
                .ok();
            let text_inside = || {
                ClassicControl::of(element)
                    .and_then(|control| control.text_inside())
                    .map(with_joined_marks)
            };
            let as_number = || {
                element
                    .GetCurrentPatternAs::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId)
                    .and_then(|pattern| pattern.CurrentValue())
                    .map(|number| number.to_string())
                    .ok()
            };
            as_text
                .clone()
                .filter(|text| !text.is_empty())
                .or_else(text_inside)
                .or(as_text)
                .or_else(as_number)
        }
    }

    fn put_ignored_value_inside(element: &IUIAutomationElement, value: &str) {
        let is_ignored = Self::current_value(element).is_some_and(|shown| shown != value);
        if is_ignored && let Some(control) = ClassicControl::of(element) {
            control.put_text_inside(value);
        }
    }

    fn read<T: Send + 'static>(
        element: &UiElement,
        ask: impl FnOnce(&IUIAutomationElement) -> Option<T> + Send + 'static,
    ) -> Option<T> {
        let element = element.clone();
        answer_within(Self::LONGEST_READING_OF_VALUE, move || ask(&element)).flatten()
    }

    fn run(
        element: &UiElement,
        act: impl FnOnce(&IUIAutomationElement) -> Option<PatternResult> + Send + 'static,
    ) -> Result<()> {
        Self::run_or_advise(element, Self::CLICK_INSTEAD, act)
    }

    fn run_or_advise(
        element: &UiElement,
        advice: &str,
        act: impl FnOnce(&IUIAutomationElement) -> Option<PatternResult> + Send + 'static,
    ) -> Result<()> {
        let element = element.clone();
        match answer_within(Self::LONGEST_PATTERN_CALL, move || act(&element)) {
            Some(Some(finished)) => finished.context("the element refused that action"),
            Some(None) => bail!("the element does not support that action; {advice}"),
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

    fn unless_already(
        pattern: &IUIAutomationExpandCollapsePattern,
        wanted: ExpandCollapseState,
    ) -> impl FnOnce(windows::core::Error) -> PatternResult {
        let is_already = unsafe { pattern.CurrentExpandCollapseState() } == Ok(wanted);
        move |refusal| if is_already { Ok(()) } else { Err(refusal) }
    }

    fn drop_classic_list(element: &IUIAutomationElement, is_open: bool) -> Option<PatternResult> {
        ClassicControl::of(element)
            .is_some_and(|control| control.drop_list(is_open))
            .then_some(Ok(()))
    }

    fn is_in_classic_combo_box(element: &IUIAutomationElement) -> bool {
        unsafe {
            element.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                UIA_SelectionItemPatternId,
            )
        }
        .ok()
        .and_then(|pattern| Self::classic_list_around(&pattern))
        .is_some_and(|list| list.is_list_of_combo_box())
    }

    fn classic_list_around(item: &IUIAutomationSelectionItemPattern) -> Option<ClassicControl> {
        unsafe { item.CurrentSelectionContainer() }
            .ok()
            .as_ref()
            .and_then(ClassicControl::of)
    }

    fn scroll_pattern(element: &IUIAutomationElement) -> Option<PatternResult> {
        Self::with::<IUIAutomationScrollItemPattern>(
            element,
            UIA_ScrollItemPatternId,
            |pattern| unsafe { pattern.ScrollIntoView() },
        )
        .filter(PatternResult::is_ok)
        .or_else(|| {
            Self::with::<IUIAutomationVirtualizedItemPattern>(
                element,
                UIA_VirtualizedItemPatternId,
                |pattern| unsafe { pattern.Realize() },
            )
        })
    }

    fn tab_pattern(element: &IUIAutomationElement) -> Option<PatternResult> {
        unsafe { element.CurrentControlType() }
            .is_ok_and(|role| role == UIA_TabItemControlTypeId)
            .then(|| Self::select_pattern(element))
            .flatten()
    }

    fn focus_pattern(element: &IUIAutomationElement) -> Option<PatternResult> {
        unsafe { element.CurrentIsKeyboardFocusable() }
            .is_ok_and(|flag| flag.as_bool())
            .then(|| unsafe { element.SetFocus() })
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
            |pattern| {
                unsafe { pattern.Select() }?;
                if let Some(list) = Self::classic_list_around(&pattern) {
                    list.tell_app_about_choice();
                }
                Ok(())
            },
        )
    }
}

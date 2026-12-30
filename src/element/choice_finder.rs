use anyhow::Result;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomation, IUIAutomationCacheRequest, IUIAutomationCondition, IUIAutomationElement,
    TreeScope_Element, TreeScope_Subtree, UIA_IsSelectionItemPatternAvailablePropertyId,
};

use super::element_snapshot::ElementSnapshot;
use super::helpers::{all_of, snapshot_request};
use super::models::{FoundElement, UiElement};
use super::mta_shared::MtaShared;
use crate::window::{WindowFinder, WindowId};

pub struct ChoiceFinder {
    automation: MtaShared<IUIAutomation>,
    element_request: MtaShared<IUIAutomationCacheRequest>,
    is_choice: MtaShared<IUIAutomationCondition>,
}

impl ChoiceFinder {
    pub fn new(automation: MtaShared<IUIAutomation>) -> Result<Self> {
        let can_be_chosen = [(
            UIA_IsSelectionItemPatternAvailablePropertyId,
            VARIANT::from(true),
        )];
        Ok(Self {
            element_request: MtaShared::new(snapshot_request(&automation, TreeScope_Element)?),
            is_choice: MtaShared::new(all_of(&automation, &can_be_chosen)?),
            automation,
        })
    }

    pub fn choices_of(&self, control: &UiElement, window: Option<WindowId>) -> Vec<FoundElement> {
        std::iter::once((**control).clone())
            .chain(Self::lists_controlled_by(control))
            .chain(self.popups_of(window))
            .map(|place| self.choices_in(&place))
            .find(|choices| !choices.is_empty())
            .unwrap_or_default()
    }

    fn lists_controlled_by(control: &UiElement) -> Vec<IUIAutomationElement> {
        unsafe { control.CurrentControllerFor() }
            .map(|lists| ElementSnapshot::items(&lists))
            .unwrap_or_default()
    }

    fn popups_of(&self, window: Option<WindowId>) -> Vec<IUIAutomationElement> {
        window
            .map(WindowFinder::popups_of)
            .unwrap_or_default()
            .iter()
            .filter_map(|popup| {
                unsafe { self.automation.ElementFromHandle(popup.id.handle()) }.ok()
            })
            .collect()
    }

    fn choices_in(&self, place: &IUIAutomationElement) -> Vec<FoundElement> {
        unsafe {
            place.FindAllBuildCache(TreeScope_Subtree, &*self.is_choice, &*self.element_request)
        }
        .map(|choices| ElementSnapshot::items(&choices))
        .unwrap_or_default()
        .into_iter()
        .map(|choice| FoundElement {
            info: ElementSnapshot::describe(&choice),
            element: UiElement::new(choice),
        })
        .collect()
    }
}

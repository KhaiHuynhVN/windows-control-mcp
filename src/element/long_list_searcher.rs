use std::time::Duration;

use anyhow::Result;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomation, IUIAutomationCacheRequest, IUIAutomationElement,
    IUIAutomationItemContainerPattern, TreeScope_Element, TreeScope_Subtree,
    UIA_IsItemContainerPatternAvailablePropertyId, UIA_IsOffscreenPropertyId,
    UIA_ItemContainerPatternId, UIA_NamePropertyId,
};

use super::constants::LIST_ITEM_ROLE;
use super::element_snapshot::ElementSnapshot;
use super::helpers::{all_of, answer_within, snapshot_request};
use super::models::{ElementInfo, FoundElement, UiElement};
use super::mta_shared::MtaShared;
use crate::text::spellings;

#[derive(Clone)]
pub struct LongListSearcher {
    automation: MtaShared<IUIAutomation>,
    element_request: MtaShared<IUIAutomationCacheRequest>,
}

impl LongListSearcher {
    const LONGEST_SEARCH: Duration = Duration::from_secs(3);

    pub fn new(automation: MtaShared<IUIAutomation>) -> Result<Self> {
        Ok(Self {
            element_request: MtaShared::new(snapshot_request(&automation, TreeScope_Element)?),
            automation,
        })
    }

    pub fn find(&self, window: HWND, name: &str) -> Vec<FoundElement> {
        let searcher = self.clone();
        let (window, spellings) = (MtaShared::new(window), spellings(name));
        answer_within(Self::LONGEST_SEARCH, move || {
            searcher.long_lists_in(*window).map(|lists| {
                lists
                    .iter()
                    .filter_map(|list| searcher.item_of(list, &spellings))
                    .collect()
            })
        })
        .and_then(windows::core::Result::ok)
        .unwrap_or_default()
    }

    pub fn find_in(&self, list: &UiElement, name: &str) -> Option<UiElement> {
        let (searcher, list, spellings) = (self.clone(), list.clone(), spellings(name));
        answer_within(Self::LONGEST_SEARCH, move || {
            searcher.item_of(&list, &spellings)
        })
        .flatten()
        .map(|item| item.element)
    }

    fn long_lists_in(&self, window: HWND) -> windows::core::Result<Vec<IUIAutomationElement>> {
        let finds_items_not_loaded_yet = all_of(
            &self.automation,
            &[
                (
                    UIA_IsItemContainerPatternAvailablePropertyId,
                    VARIANT::from(true),
                ),
                (UIA_IsOffscreenPropertyId, VARIANT::from(false)),
            ],
        )?;
        unsafe {
            self.automation
                .ElementFromHandle(window)?
                .FindAll(TreeScope_Subtree, &finds_items_not_loaded_yet)
        }
        .map(|lists| ElementSnapshot::items(&lists))
    }

    fn item_of(&self, list: &IUIAutomationElement, spellings: &[String]) -> Option<FoundElement> {
        let search = unsafe {
            list.GetCurrentPatternAs::<IUIAutomationItemContainerPattern>(
                UIA_ItemContainerPatternId,
            )
        }
        .ok()?;
        spellings
            .iter()
            .find_map(|spelling| {
                unsafe {
                    search.FindItemByProperty(
                        None,
                        UIA_NamePropertyId,
                        &VARIANT::from(spelling.as_str()),
                    )
                }
                .ok()
            })
            .and_then(|item| self.describe(item).ok())
    }

    fn describe(&self, item: IUIAutomationElement) -> windows::core::Result<FoundElement> {
        let snapshot = unsafe { item.BuildUpdatedCache(&*self.element_request) }?;
        let info = ElementSnapshot::describe(&snapshot);
        let is_only_a_placeholder = info.area.is_empty();
        let info = if is_only_a_placeholder {
            ElementInfo {
                role: LIST_ITEM_ROLE,
                is_enabled: true,
                ..info
            }
        } else {
            info
        };
        Ok(FoundElement {
            element: UiElement::new(snapshot),
            info,
        })
    }
}

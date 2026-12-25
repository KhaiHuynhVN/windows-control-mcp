use std::collections::{BTreeMap, HashMap};

use anyhow::{Context, Result};
use windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetLBound, SafeArrayGetUBound,
    SafeArrayUnaccessData,
};
use windows::Win32::UI::Accessibility::IUIAutomationElement;

use super::models::{ElementId, ElementIdentity, ElementInfo, FoundElement, UiElement};

#[derive(Default)]
pub struct ElementRegistry {
    ids: HashMap<ElementIdentity, ElementId>,
    elements: BTreeMap<ElementId, UiElement>,
    last_id: u32,
}

impl ElementRegistry {
    const CAPACITY: usize = 5000;

    pub fn remember_listing(&mut self, found: Vec<FoundElement>) -> Vec<ElementInfo> {
        let mut twin_counts: HashMap<ElementIdentity, usize> = HashMap::new();
        found
            .into_iter()
            .map(|FoundElement { element, info }| {
                let identity = Self::runtime_id(&element).map(|runtime_id| {
                    let first_of_its_kind = ElementIdentity {
                        runtime_id,
                        role: info.role,
                        automation_id: info.automation_id.clone(),
                        name: info.name.clone(),
                        earlier_twins: 0,
                    };
                    let count = twin_counts.entry(first_of_its_kind.clone()).or_default();
                    *count += 1;
                    ElementIdentity {
                        earlier_twins: *count - 1,
                        ..first_of_its_kind
                    }
                });
                ElementInfo {
                    id: self.remember(element, identity),
                    ..info
                }
            })
            .collect()
    }

    pub const fn last_id(&self) -> u32 {
        self.last_id
    }

    pub const fn continue_after(&mut self, last_id: u32) {
        self.last_id = last_id;
    }

    pub fn get(&self, id: ElementId) -> Result<UiElement> {
        self.elements
            .get(&id)
            .cloned()
            .with_context(|| format!("element {id} is unknown; list the elements again with look"))
    }

    fn remember(&mut self, element: UiElement, identity: Option<ElementIdentity>) -> ElementId {
        let known_id = identity
            .as_ref()
            .and_then(|identity| self.ids.get(identity))
            .copied();
        let id = known_id.unwrap_or_else(|| self.next_id());
        self.elements.insert(id, element);
        if let Some(identity) = identity {
            self.ids.insert(identity, id);
        }
        self.forget_oldest_beyond_capacity();
        id
    }

    const fn next_id(&mut self) -> ElementId {
        self.last_id += 1;
        ElementId(self.last_id)
    }

    fn forget_oldest_beyond_capacity(&mut self) {
        if self.elements.len() > Self::CAPACITY
            && let Some((oldest_id, _)) = self.elements.pop_first()
        {
            self.ids.retain(|_, id| *id != oldest_id);
        }
    }

    fn runtime_id(element: &IUIAutomationElement) -> Option<Vec<i32>> {
        unsafe {
            let array = element.GetRuntimeId().ok()?;
            let first = SafeArrayGetLBound(array, 1).ok()?;
            let last = SafeArrayGetUBound(array, 1).ok()?;
            let mut data = std::ptr::null_mut();
            SafeArrayAccessData(array, &mut data).ok()?;
            let parts = std::slice::from_raw_parts(data as *const i32, (last - first + 1) as usize)
                .to_vec();
            let _ = SafeArrayUnaccessData(array);
            let _ = SafeArrayDestroy(array);
            Some(parts)
        }
    }
}

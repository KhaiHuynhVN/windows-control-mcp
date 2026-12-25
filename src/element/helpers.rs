use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use anyhow::Result;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomation, IUIAutomationCacheRequest, IUIAutomationCondition, TreeScope, UIA_PROPERTY_ID,
};

use super::constants::{CACHED_PROPERTIES, MOST_TIMES_SMALLER_THAN_LARGEST_TEXT};
use super::models::{FoundElement, UiElement};

pub fn all_of(
    automation: &IUIAutomation,
    wanted: &[(UIA_PROPERTY_ID, VARIANT)],
) -> windows::core::Result<IUIAutomationCondition> {
    wanted
        .iter()
        .map(|(property, value)| unsafe { automation.CreatePropertyCondition(*property, value) })
        .reduce(|first, second| unsafe { automation.CreateAndCondition(&first?, &second?) })
        .unwrap_or_else(|| unsafe { automation.CreateTrueCondition() })
}

pub fn answer_within<T: Send + 'static>(
    limit: Duration,
    ask: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (report, answer) = mpsc::channel();
    thread::spawn(move || {
        let _ = report.send(ask());
    });
    answer.recv_timeout(limit).ok()
}

pub fn most_prominent(holders: Vec<FoundElement>) -> Option<UiElement> {
    let largest = holders
        .iter()
        .map(|holder| holder.info.area.pixel_count())
        .max()?;
    holders
        .into_iter()
        .max_by_key(|holder| {
            let size = holder.info.area.pixel_count();
            let is_in_use =
                holder.info.is_focused && size * MOST_TIMES_SMALLER_THAN_LARGEST_TEXT >= largest;
            (is_in_use, size)
        })
        .map(|holder| holder.element)
}

pub fn snapshot_request(
    automation: &IUIAutomation,
    scope: TreeScope,
) -> Result<IUIAutomationCacheRequest> {
    unsafe {
        let request = automation.CreateCacheRequest()?;
        CACHED_PROPERTIES
            .iter()
            .try_for_each(|&property| request.AddProperty(property))?;
        request.SetTreeScope(scope)?;
        request.SetTreeFilter(&automation.ControlViewCondition()?)?;
        Ok(request)
    }
}

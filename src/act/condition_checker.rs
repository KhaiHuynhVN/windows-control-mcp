use anyhow::{Result, ensure};

use super::models::{Condition, Focus};
use super::target_resolver::TargetResolver;
use crate::desktop::Desktop;
use crate::element::{Effort, ElementId};
use crate::text::{comparable, contains_start_of_words};
use crate::window::WindowFinder;

pub struct ConditionChecker;

impl ConditionChecker {
    pub fn ensure_complete(condition: &Condition) -> Result<()> {
        ensure!(
            condition.window.is_some()
                || condition.active.is_some()
                || condition.element.is_some()
                || condition.text.is_some(),
            "a condition needs window, active, element or text"
        );
        Ok(())
    }

    pub fn holds(desktop: &mut Desktop, focus: Focus, condition: &Condition) -> bool {
        let is_gone_wanted = condition.gone.unwrap_or_default();
        let checks = [
            condition.window.as_deref().map(WindowFinder::is_open),
            condition.active.as_deref().map(Self::is_active),
            condition
                .element
                .as_deref()
                .map(|label| Self::has_element(desktop, focus, label)),
            condition
                .text
                .as_deref()
                .map(|text| Self::shows_text(desktop, focus, text)),
        ];
        checks
            .into_iter()
            .flatten()
            .all(|is_present| is_present != is_gone_wanted)
    }

    fn is_active(wanted: &str) -> bool {
        WindowFinder::active().is_some_and(|window| {
            contains_start_of_words(&comparable(&window.title), &comparable(wanted.trim()))
        })
    }

    fn has_element(desktop: &mut Desktop, focus: Focus, label: &str) -> bool {
        if let Some(id) = ElementId::parse(label) {
            return desktop
                .elements
                .get(id)
                .and_then(|element| desktop.element_reader.refresh(&element))
                .is_ok_and(|info| !info.is_offscreen && !info.area.is_empty());
        }
        TargetResolver::find_control(desktop, focus, label, Effort::Full).is_some()
    }

    fn shows_text(desktop: &Desktop, focus: Focus, text: &str) -> bool {
        TargetResolver::spots_of_written_text(desktop, focus, text)
            .is_ok_and(|spots| !spots.is_empty())
    }
}

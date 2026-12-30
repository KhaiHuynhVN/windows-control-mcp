use std::time::Duration;

use anyhow::{Error, Result, anyhow, ensure};

use super::StepRunner;
use crate::act::models::Step;
use crate::act::target_resolver::TargetResolver;
use crate::element::{ElementActor, FoundElement, UiElement};

impl StepRunner<'_> {
    const PATIENCE_FOR_VALUE: Duration = Duration::from_millis(500);
    const VALUE_INTERVAL: Duration = Duration::from_millis(30);
    const PATIENCE_FOR_CHOICES: Duration = Duration::from_millis(1500);
    const CHOICES_INTERVAL: Duration = Duration::from_millis(50);
    const MOST_CHOICES_TO_TELL: usize = 30;
    const PATIENCE_FOR_FOCUS: Duration = Duration::from_millis(500);
    const FOCUS_CHECK_INTERVAL: Duration = Duration::from_millis(30);

    pub(super) fn set_value(&mut self, step: &Step) -> Result<()> {
        let value = Self::required(step.value.as_deref(), "value")?;
        let element = self.element(step)?;
        let outcome = ElementActor::set_value(&element, value);
        let other_value = match &outcome {
            Ok(()) => self.value_other_than(&element, value)?,
            Err(_) => None,
        };
        let is_settled = outcome.is_ok() && other_value.is_none();
        if !is_settled && ElementActor::offers_choices(&element) {
            return self.choose(&element, value);
        }
        outcome?;
        if let Some(other_value) = other_value {
            self.note(format!("the control shows \"{other_value}\" after that"));
        }
        Ok(())
    }

    pub(super) fn toggle(&mut self, step: &Step) -> Result<()> {
        let element = self.element(step)?;
        let state_before = ElementActor::toggle_state(&element);
        ElementActor::toggle(&element)?;
        let is_ignored = state_before.is_some()
            && !self.comes_true(|| ElementActor::toggle_state(&element) != state_before)?;
        if is_ignored {
            self.note("the app shows the same state after that; click it instead");
        }
        Ok(())
    }

    pub(super) fn select(&mut self, step: &Step) -> Result<()> {
        let element = self.element(step)?;
        ElementActor::select(&element)?;
        if !self.comes_true(|| ElementActor::is_selected(&element) != Some(false))? {
            self.note("the app does not show it as selected after that; click it instead");
        }
        Ok(())
    }

    pub(super) fn expand(&mut self, step: &Step) -> Result<()> {
        let element = self.element(step)?;
        ElementActor::expand(&element)?;
        if !self.comes_true(|| ElementActor::is_expanded(&element) != Some(false))? {
            self.note(
                "the app still shows it as collapsed; double-click it, or select it and press right",
            );
        }
        Ok(())
    }

    pub(super) fn collapse(&mut self, step: &Step) -> Result<()> {
        let element = self.element(step)?;
        ElementActor::collapse(&element)?;
        if !self.comes_true(|| ElementActor::is_expanded(&element) != Some(true))? {
            self.note(
                "the app still shows it as expanded; double-click it, or select it and press left",
            );
        }
        Ok(())
    }

    pub(super) fn reveal(&mut self, step: &Step) -> Result<()> {
        let target = Self::required(step.at.as_ref(), "at")?;
        let element = match TargetResolver::label_in(target) {
            Some(label) => self.wait_for_control_anywhere(label)?.innermost.element,
            None => self
                .desktop
                .elements
                .get(TargetResolver::element_id(target)?)?,
        };
        TargetResolver::bring_into_sight(&self.desktop.element_reader, &element, self.pacer)
            .map(|_| ())
    }

    pub(super) fn move_focus(&mut self, step: &Step) -> Result<()> {
        let element = self.element(step)?;
        ElementActor::focus(&element)?;
        self.pacer.forget_touch_in_same_app();
        let reader = &self.desktop.element_reader;
        let has_focus =
            self.pacer
                .wait_until(Self::PATIENCE_FOR_FOCUS, Self::FOCUS_CHECK_INTERVAL, || {
                    reader.has_focus_within(&element)
                })?;
        if !has_focus {
            let holder = reader
                .focused_control()
                .map_or_else(|| "nothing".to_owned(), |control| control.to_string());
            self.note(format!(
                "the element did not take the keyboard focus, {holder} has it; click the field instead"
            ));
        }
        Ok(())
    }

    fn comes_true(&self, has_app_reacted: impl FnMut() -> bool) -> Result<bool> {
        self.pacer.wait_until(
            Self::PATIENCE_FOR_VALUE,
            Self::VALUE_INTERVAL,
            has_app_reacted,
        )
    }

    fn value_other_than(&self, element: &UiElement, wanted: &str) -> Result<Option<String>> {
        let mut other_value = None;
        self.comes_true(|| {
            other_value = ElementActor::value_other_than(element, wanted);
            other_value.is_none()
        })?;
        Ok(other_value)
    }

    fn choose(&mut self, element: &UiElement, wanted: &str) -> Result<()> {
        let value_before = ElementActor::value_other_than(element, wanted);
        ElementActor::expand(element)?;
        let reader = &self.desktop.element_reader;
        let mut choices = Vec::new();
        let mut choice = None;
        self.pacer
            .wait_until(Self::PATIENCE_FOR_CHOICES, Self::CHOICES_INTERVAL, || {
                choices = reader.choices_of(element);
                choice = reader.choice_named(wanted, &choices, element);
                choice.is_some()
            })?;
        let outcome = choice.map_or_else(
            || Err(Self::no_such_choice(wanted, &choices)),
            |choice| self.pick(element, &choice, wanted, value_before.as_deref()),
        );
        let _ = ElementActor::collapse(element);
        outcome
    }

    fn pick(
        &self,
        element: &UiElement,
        choice: &UiElement,
        wanted: &str,
        value_before: Option<&str>,
    ) -> Result<()> {
        ElementActor::select(choice)?;
        let Some(value_before) = value_before else {
            return Ok(());
        };
        let has_value_changed =
            || ElementActor::value_other_than(element, wanted).as_deref() != Some(value_before);
        if self.comes_true(has_value_changed)? {
            return Ok(());
        }
        let _ = ElementActor::invoke(choice);
        ensure!(
            self.comes_true(has_value_changed)?,
            "the app ignored that and still shows \"{value_before}\"; click the control and then the item in its list"
        );
        Ok(())
    }

    fn no_such_choice(wanted: &str, choices: &[FoundElement]) -> Error {
        if choices.is_empty() {
            return anyhow!(
                "the list of choices did not open, so \"{wanted}\" was not chosen; click it instead"
            );
        }
        let names: Vec<String> = choices
            .iter()
            .take(Self::MOST_CHOICES_TO_TELL)
            .map(|choice| format!("\"{}\"", choice.info.name))
            .collect();
        let rest = choices.len() - names.len();
        let more = if rest > 0 {
            format!(" and {rest} more")
        } else {
            String::new()
        };
        anyhow!(
            "\"{wanted}\" is not among the choices: {}{more}. If the list is longer than that, click the control and scroll its list",
            names.join(", ")
        )
    }
}

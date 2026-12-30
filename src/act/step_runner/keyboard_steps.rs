use std::time::Duration;

use anyhow::{Context, Result};

use super::StepRunner;
use crate::act::models::{Action, Step, TypingMethod};
use crate::clipboard::Clipboard;
use crate::element::ElementActor;
use crate::input::{InputDriver, KeyChord, KeyParser, Pacer, UserGuard};
use crate::text::with_windows_line_breaks;
use crate::window::WindowFinder;

impl StepRunner<'_> {
    const PASTE_SETTLE: Duration = Duration::from_millis(300);
    const PATIENCE_FOR_PASTE: Duration = Duration::from_secs(5);
    const BUTTONS_TO_KEYS: Duration = Duration::from_millis(110);
    const PATIENCE_FOR_TEXT_FIELD: Duration = Duration::from_secs(1);
    const FOCUS_INTERVAL: Duration = Duration::from_millis(30);

    pub(super) fn type_text(&mut self, step: &Step) -> Result<()> {
        let text = Self::required(step.text.as_deref(), "text")?;
        if step.at.is_some() {
            let reserved = self.go_to_press(step.at.as_ref())?;
            self.work_in_window_under_pointer();
            self.desktop
                .input
                .click(step.button.unwrap_or_default(), 1, self.pacer)?;
            drop(reserved);
        }
        self.let_last_click_take_effect()?;
        self.pacer.give_way_before_keys()?;
        self.ensure_expected_window_is_in_front()?;
        Self::ensure_typing_reaches_window()?;
        self.wait_for_text_field()?;
        self.ensure_expected_window_is_in_front()?;
        if step.replace.unwrap_or_default() {
            self.select_whole_field()?;
            if text.is_empty() {
                return self.press("delete");
            }
        }
        match step.method.unwrap_or_default() {
            TypingMethod::Paste => self.paste(text),
            method => self.type_in_bursts(text, method),
        }
    }

    pub(super) fn press_keys(&mut self, step: &Step) -> Result<()> {
        let chords = KeyParser::chords(Self::required(step.keys.as_deref(), "keys")?)?;
        self.let_last_click_take_effect()?;
        if !chords[0].leaves_current_window() {
            self.ensure_expected_window_is_in_front()?;
        }
        Self::ensure_typing_reaches_window()?;
        let hold = Duration::from_millis(step.ms.unwrap_or_default());
        chords
            .iter()
            .try_for_each(|chord| self.press_chord(chord, hold))?;
        if chords.iter().any(KeyChord::leaves_current_window) {
            self.focus.front.work_in_whatever_comes();
        }
        Ok(())
    }

    pub(super) fn hold_keys(&mut self, step: &Step) -> Result<()> {
        self.let_last_click_take_effect()?;
        self.pacer.give_way_before_keys()?;
        self.ensure_expected_window_is_in_front()?;
        Self::ensure_typing_reaches_window()?;
        let keys = KeyParser::key_list(Self::required(step.keys.as_deref(), "keys")?)?;
        self.send_until_delivered(|input, _| keys.iter().try_for_each(|&key| input.press_key(key)))
    }

    pub(super) fn let_go_of_keys(&mut self, step: &Step) -> Result<()> {
        KeyParser::key_list(Self::required(step.keys.as_deref(), "keys")?)?
            .into_iter()
            .try_for_each(|key| self.desktop.input.release_key(key))
    }

    fn type_in_bursts(&mut self, text: &str, method: TypingMethod) -> Result<()> {
        let characters: Vec<char> = text
            .chars()
            .filter(|&character| character != '\r')
            .collect();
        let uses_real_keys = method == TypingMethod::Keys;
        let burst_length = if uses_real_keys {
            1
        } else {
            InputDriver::CHARACTERS_PER_BURST
        };
        let mut typed_count = 0;
        let mut type_everything = || -> Result<()> {
            while typed_count < characters.len() {
                let rest = &characters[typed_count..];
                let burst = &rest[..rest.len().min(burst_length)];
                let held_back_keys = self.send(|input, pacer| {
                    if uses_real_keys {
                        input.type_with_real_key(burst[0], pacer)
                    } else {
                        InputDriver::type_burst(burst)
                    }
                })?;
                typed_count += Self::count_delivered(burst, held_back_keys);
                self.pacer.pause(InputDriver::TYPING_INTERVAL)?;
            }
            Ok(())
        };
        type_everything().with_context(|| {
            format!(
                "{typed_count} of {} characters were typed",
                characters.len()
            )
        })
    }

    fn count_delivered(burst: &[char], held_back_keys: usize) -> usize {
        let count_keys = |characters: &[char]| -> usize {
            characters
                .iter()
                .map(|character| character.len_utf16())
                .sum()
        };
        let delivered_keys = count_keys(burst).saturating_sub(held_back_keys);
        (0..=burst.len())
            .rev()
            .find(|&count| count_keys(&burst[..count]) <= delivered_keys)
            .unwrap_or_default()
    }

    fn press_chord(&mut self, chord: &KeyChord, hold: Duration) -> Result<()> {
        self.send_until_delivered(|input, pacer| input.press_chord(chord, hold, pacer))
    }

    fn send_until_delivered(
        &mut self,
        send: impl Fn(&mut InputDriver, &Pacer) -> Result<()>,
    ) -> Result<()> {
        while self.send(&send)? > 0 {}
        Ok(())
    }

    fn send(&mut self, send: impl FnOnce(&mut InputDriver, &Pacer) -> Result<()>) -> Result<usize> {
        self.pacer.give_way_before_keys()?;
        let _ = UserGuard::take_held_back_agent_keys();
        send(&mut self.desktop.input, self.pacer)?;
        Ok(UserGuard::take_held_back_agent_keys())
    }

    fn let_last_click_take_effect(&self) -> Result<()> {
        let since_click = self.desktop.input.time_since_buttons_were_used();
        self.pacer
            .pause(Self::BUTTONS_TO_KEYS.saturating_sub(since_click))
    }

    fn wait_for_text_field(&mut self) -> Result<()> {
        let reader = &self.desktop.element_reader;
        let mut control_in_focus = None;
        self.pacer
            .wait_until(Self::PATIENCE_FOR_TEXT_FIELD, Self::FOCUS_INTERVAL, || {
                control_in_focus = reader.focused_control_that_takes_no_text();
                control_in_focus.is_none()
            })?;
        if let Some(control) = control_in_focus {
            self.note(format!(
                "the keyboard focus was on {control} while typing, not in a text field"
            ));
        }
        Ok(())
    }

    fn select_whole_field(&mut self) -> Result<()> {
        let is_selected = self
            .desktop
            .element_reader
            .focused_field_that_selects_at_once()
            .is_some_and(|field| ElementActor::select_all_text(&field).is_ok());
        if is_selected {
            return Ok(());
        }
        self.press("ctrl+a")
    }

    fn paste(&mut self, text: &str) -> Result<()> {
        self.pacer.give_way_before_keys()?;
        let users_content = Clipboard::set_aside().unwrap_or_default();
        Clipboard::write_text_without_history(&with_windows_line_breaks(text))?;
        let outcome = if ElementActor::paste_into_classic_field_in_focus() {
            Ok(())
        } else {
            self.press("ctrl+v")
                .and_then(|()| self.pacer.pause(Self::PASTE_SETTLE))
                .and_then(|()| self.wait_while_app_is_busy(Action::Type, Self::PATIENCE_FOR_PASTE))
        };
        if users_content.is_none() {
            self.note("what the user had copied could not be kept, so the clipboard is empty now");
        }
        outcome.and(Clipboard::put_back(&users_content.unwrap_or_default()))
    }

    fn press(&mut self, keys: &str) -> Result<()> {
        KeyParser::chords(keys)?
            .iter()
            .try_for_each(|chord| self.press_chord(chord, Duration::ZERO))
    }

    fn ensure_typing_reaches_window() -> Result<()> {
        WindowFinder::active().map_or(Ok(()), |window| Self::ensure_accepts_input(&window))
    }
}

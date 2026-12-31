use std::time::Duration;

use anyhow::{Context, Result, bail};

use super::StepRunner;
use crate::act::models::TypingMethod;
use crate::input::{InputDriver, KeyboardLayout, TypingPlanner};
use crate::window::{WindowFinder, WindowId};

impl StepRunner<'_> {
    pub(super) fn type_like_human(&mut self, text: &str, wanted: Option<Duration>) -> Result<()> {
        let characters = Self::characters_to_type(text);
        let window_to_type_in =
            WindowFinder::active_id().filter(|_| self.focus.front.working_window().is_some());
        let mut typed_count = 0;
        let mut stretch = None;
        InputDriver::make_input_methods_forget_unfinished_word()?;
        let mut type_everything = || -> Result<()> {
            while typed_count < characters.len() {
                self.pacer.give_way_before_keys()?;
                Self::ensure_no_stranger_came_to_front(window_to_type_in)?;
                let layout = KeyboardLayout::in_use();
                let plan = TypingPlanner::plan(&characters[typed_count..], &layout);
                let stretch = *stretch.get_or_insert_with(|| {
                    let usual_seconds = plan.last().map_or(0.0, |moment| moment.at);
                    wanted.map_or(1.0, |wanted| {
                        wanted.as_secs_f64() / usual_seconds.max(f64::EPSILON)
                    })
                });
                self.desktop
                    .input
                    .play(&plan, stretch, self.pacer, &mut typed_count)?;
            }
            Ok(())
        };
        let outcome = type_everything();
        let _ = InputDriver::make_input_methods_forget_unfinished_word();
        outcome.with_context(|| Self::describe_progress(typed_count, characters.len()))
    }

    pub(super) fn type_in_bursts(&mut self, text: &str, method: TypingMethod) -> Result<()> {
        let characters = Self::characters_to_type(text);
        let uses_real_keys = method == TypingMethod::Keys;
        let burst_length = if uses_real_keys {
            1
        } else {
            InputDriver::CHARACTERS_PER_BURST
        };
        let mut typed_count = 0;
        if uses_real_keys {
            InputDriver::make_input_methods_forget_unfinished_word()?;
        }
        let mut type_everything = || -> Result<()> {
            while typed_count < characters.len() {
                let rest = &characters[typed_count..];
                let burst = &rest[..rest.len().min(burst_length)];
                let held_back_keys = self.send(|input, pacer| {
                    if uses_real_keys {
                        input.type_with_real_keys(burst[0], pacer)
                    } else {
                        InputDriver::type_burst(burst)
                    }
                })?;
                typed_count += Self::count_delivered(burst, held_back_keys);
                self.pacer.pause(InputDriver::TYPING_INTERVAL)?;
            }
            Ok(())
        };
        let outcome = type_everything();
        if uses_real_keys {
            let _ = InputDriver::make_input_methods_forget_unfinished_word();
        }
        outcome.with_context(|| Self::describe_progress(typed_count, characters.len()))
    }

    fn characters_to_type(text: &str) -> Vec<char> {
        text.chars()
            .filter(|&character| character != '\r')
            .collect()
    }

    fn describe_progress(typed_count: usize, wanted_count: usize) -> String {
        format!("{typed_count} of {wanted_count} characters were typed")
    }

    fn ensure_no_stranger_came_to_front(window: Option<WindowId>) -> Result<()> {
        let front = WindowFinder::active();
        let is_stranger = window.zip(front.as_ref()).is_some_and(|(window, front)| {
            front.id != window && !WindowFinder::belong_to_same_process(front.id, window)
        });
        if let Some(stranger) = front.filter(|_| is_stranger) {
            bail!("{stranger} came to the front, so the rest was not typed into it");
        }
        Ok(())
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
}

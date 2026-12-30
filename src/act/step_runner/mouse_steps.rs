use std::time::Duration;

use anyhow::{Result, ensure};
use windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY;

use super::StepRunner;
use crate::act::models::{Step, Target};
use crate::input::{InputDriver, KeyParser};

impl StepRunner<'_> {
    pub(super) fn move_pointer(&mut self, step: &Step) -> Result<()> {
        let duration = step.ms.map(Duration::from_millis);
        if let Some(motion) = step.by {
            let _reserved = self.desktop.input.approach(None, self.pacer)?;
            return self.desktop.input.nudge(motion, duration, self.pacer);
        }
        if let Some(corners) = &step.path {
            let path = self.points(corners)?;
            let _reserved = self
                .desktop
                .input
                .approach(path.first().copied(), self.pacer)?;
            return self.desktop.input.glide(&path, duration, self.pacer);
        }
        let destination = self.uncover(Self::required(step.at.as_ref(), "at")?)?.point;
        self.desktop
            .input
            .travel_to(destination, duration, self.pacer)
    }

    pub(super) fn click(&mut self, step: &Step) -> Result<()> {
        let _reserved = self.go_to_press(step.at.as_ref())?;
        self.work_in_window_under_pointer();
        let (button, count, pacer) = (
            step.button.unwrap_or_default(),
            step.count.unwrap_or(1),
            self.pacer,
        );
        self.desktop
            .input
            .while_holding_with_mouse(&Self::modifiers(step)?, pacer, |input| {
                input.click(button, count, pacer)
            })
    }

    pub(super) fn hold_button(&mut self, step: &Step) -> Result<()> {
        let _reserved = self.go_to_press(step.at.as_ref())?;
        self.work_in_window_under_pointer();
        self.desktop
            .input
            .press_button(step.button.unwrap_or_default())
    }

    pub(super) fn let_go_of_button(&mut self, step: &Step) -> Result<()> {
        let _reserved = self.go_to(step.at.as_ref())?;
        self.desktop
            .input
            .release_button(step.button.unwrap_or_default())
    }

    pub(super) fn drag(&mut self, step: &Step) -> Result<()> {
        let path = if let Some(corners) = &step.path {
            ensure!(corners.len() > 1, "a drag needs at least two points");
            self.reach_to_press(&Target::Point(corners[0]))?;
            self.points(corners)?
        } else {
            let start = self.reach_to_press(Self::required(step.at.as_ref(), "at")?)?;
            let end = self.uncovered_spot(Self::required(step.to.as_ref(), "to")?)?;
            vec![start, end.point]
        };
        let _reserved = self.desktop.input.approach(Some(path[0]), self.pacer)?;
        self.work_in_window_under_pointer();
        let (button, duration, pacer) = (
            step.button.unwrap_or_default(),
            step.ms.map(Duration::from_millis),
            self.pacer,
        );
        self.desktop
            .input
            .while_holding_with_mouse(&Self::modifiers(step)?, pacer, |input| {
                input.drag(&path, button, duration, pacer)
            })
    }

    pub(super) fn scroll(&mut self, step: &Step) -> Result<()> {
        let (down, right) = (step.dy.unwrap_or_default(), step.dx.unwrap_or_default());
        ensure!(down != 0.0 || right != 0.0, "scroll needs dy or dx");
        let _reserved = self.go_to(step.at.as_ref())?;
        let pacer = self.pacer;
        self.desktop
            .input
            .while_holding_with_mouse(&Self::modifiers(step)?, pacer, |_| {
                InputDriver::scroll(down, right, pacer)
            })
    }

    fn modifiers(step: &Step) -> Result<Vec<VIRTUAL_KEY>> {
        step.mods
            .as_deref()
            .map_or_else(|| Ok(Vec::new()), KeyParser::key_list)
    }
}

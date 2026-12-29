use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};

use super::StepRunner;
use crate::act::models::{Step, Target};
use crate::act::spot_checker::SpotChecker;
use crate::act::target_resolver::TargetResolver;
use crate::element::{Effort, ElementReader, FoundElement, Landmark, UiElement};
use crate::geometry::Point;
use crate::input::{Hand, InputDriver, PointerReservation, UserGuard};
use crate::view::Spot;
use crate::window::{WindowController, WindowFinder};

impl StepRunner<'_> {
    const UNCOVER_SETTLE: Duration = Duration::from_millis(150);
    const PATIENCE_BEFORE_READING_PIXELS: Duration = Duration::from_millis(600);
    const PATIENCE_FOR_CONTROL: Duration = Duration::from_millis(1500);
    const CONTROL_INTERVAL: Duration = Duration::from_millis(100);
    const PATIENCE_FOR_POPUP: Duration = Duration::from_millis(800);
    const POPUP_INTERVAL: Duration = Duration::from_millis(30);
    const OUTDATED_ANSWERS_LAST: Duration = Duration::from_millis(80);

    pub(super) fn go_to(&mut self, target: Option<&Target>) -> Result<PointerReservation> {
        let destination = target.map(|target| self.reach(target)).transpose()?;
        let reservation = self.desktop.input.approach(destination, self.pacer)?;
        Self::ensure_pointer_reaches_window(InputDriver::cursor())?;
        Ok(reservation)
    }

    pub(super) fn reach(&mut self, target: &Target) -> Result<Point> {
        let spot = self.uncover(target)?;
        if !self.desktop.input.moves_like_human() || InputDriver::cursor() == spot.point {
            return Ok(spot.point);
        }
        let landmark = self.landmark_at(spot.point)?;
        self.desktop.input.travel_to(spot.point, None, self.pacer)?;
        let spot = self.where_it_is_now(spot, target)?;
        let point = self.bring_to_top(spot, target)?.point;
        if let Some(landmark) = landmark {
            self.ensure_still_there(&landmark, point, target)?;
        }
        Ok(point)
    }

    pub(super) fn uncover(&mut self, target: &Target) -> Result<Spot> {
        let mut spot = self.spot(target)?;
        if let Some(element) = &spot.element
            && self.wait_if_early_presses_are_ignored(element)?
        {
            spot = self.spot(target)?;
        }
        self.bring_to_top(spot, target)
    }

    pub(super) fn uncovered_spot(&mut self, target: &Target) -> Result<Spot> {
        let spot = self.spot(target)?;
        self.let_popup_pass(&spot)?;
        let reader = &self.desktop.element_reader;
        if SpotChecker::window_no_longer_on_top(reader, &spot).is_some() {
            let cover = WindowFinder::at(spot.point)
                .map_or_else(|| "something".to_owned(), |window| window.to_string());
            bail!("{cover} covers {target} now; look again");
        }
        Ok(spot)
    }

    pub(super) fn work_in_window_under_pointer(&mut self) {
        if let Some(window) = WindowFinder::id_at(InputDriver::cursor()) {
            self.focus.front.press_in(window);
        }
        self.pacer.forget_touch_in_same_app();
    }

    pub(super) fn points(&self, corners: &[[f64; 2]]) -> Result<Vec<Point>> {
        let view = self.desktop.views.resolve(self.focus.view)?;
        Ok(corners
            .iter()
            .map(|&[x, y]| view.point_on_screen(x, y))
            .collect())
    }

    pub(super) fn element(&mut self, step: &Step) -> Result<UiElement> {
        let target = Self::required(step.at.as_ref(), "at")?;
        let Some(label) = TargetResolver::label_in(target) else {
            return self
                .desktop
                .elements
                .get(TargetResolver::element_id(target)?);
        };
        let mut control = self.wait_for_control(label, Effort::Quick)?;
        if !Self::is_ready(control.as_ref()) {
            control = self.wait_for_control(label, Effort::Full)?;
        }
        let control = control
            .with_context(|| TargetResolver::no_such_control(self.desktop, self.focus, label))?;
        self.warn_if_disabled(label, &control);
        Ok(control.element)
    }

    pub(super) fn wait_if_early_presses_are_ignored(&self, element: &UiElement) -> Result<bool> {
        let must_wait = ElementReader::ignores_early_presses(element);
        if must_wait {
            self.pacer.pause(InputDriver::double_click_time())?;
        }
        Ok(must_wait)
    }

    fn bring_to_top(&mut self, spot: Spot, target: &Target) -> Result<Spot> {
        self.pacer.give_way(Hand::Mouse)?;
        self.let_popup_pass(&spot)?;
        let reader = &self.desktop.element_reader;
        let Some(window) = SpotChecker::window_no_longer_on_top(reader, &spot) else {
            Self::ensure_pointer_reaches_window(spot.point)?;
            return Ok(spot);
        };
        ensure!(
            WindowFinder::is_on_screen(window) && !WindowFinder::is_popup(window),
            "what was at {target} has closed or is behind another window now; look again"
        );
        WindowController::activate(window)?;
        self.pacer.pause(Self::UNCOVER_SETTLE)?;
        let spot = self.uncovered_spot(target)?;
        Self::ensure_pointer_reaches_window(spot.point)?;
        Ok(spot)
    }

    fn where_it_is_now(&mut self, spot: Spot, target: &Target) -> Result<Spot> {
        let Some(element) = &spot.element else {
            return Ok(spot);
        };
        TargetResolver::spot_of_element(self.desktop, element).or_else(|_| self.spot(target))
    }

    fn landmark_at(&self, point: Point) -> Result<Option<Landmark>> {
        if UserGuard::is_agent_holding_button() {
            return Ok(None);
        }
        let reader = &self.desktop.element_reader;
        let _outdated_answer = reader.landmark_at(point);
        self.pacer.pause(Self::OUTDATED_ANSWERS_LAST)?;
        Ok(reader.landmark_at(point))
    }

    fn ensure_still_there(&self, landmark: &Landmark, point: Point, target: &Target) -> Result<()> {
        let reader = &self.desktop.element_reader;
        let arrived_at = Instant::now();
        let is_still_there =
            self.pacer
                .wait_until(Self::PATIENCE_FOR_POPUP, Self::POPUP_INTERVAL, || {
                    reader.is_still_at(landmark, point)
                        && arrived_at.elapsed() >= Self::OUTDATED_ANSWERS_LAST
                })?;
        ensure!(
            is_still_there,
            "what is at {target} changed while the mouse was on its way there; look again"
        );
        Ok(())
    }

    fn let_popup_pass(&mut self, spot: &Spot) -> Result<()> {
        if !SpotChecker::is_under_passing_popup(&self.desktop.element_reader, spot) {
            return Ok(());
        }
        let _reserved = self.desktop.input.approach(Some(spot.point), self.pacer)?;
        let reader = &self.desktop.element_reader;
        self.pacer
            .wait_until(Self::PATIENCE_FOR_POPUP, Self::POPUP_INTERVAL, || {
                !SpotChecker::is_under_passing_popup(reader, spot)
            })?;
        Ok(())
    }

    fn spot(&mut self, target: &Target) -> Result<Spot> {
        match TargetResolver::label_in(target) {
            Some(label) => self.spot_of_label(label),
            None => TargetResolver::spot_without_label(self.desktop, self.focus, target),
        }
        .with_context(|| format!("cannot point at {target}"))
    }

    fn spot_of_label(&mut self, label: &str) -> Result<Spot> {
        let mut control = self.wait_for_control(label, Effort::Quick)?;
        if control.is_none()
            && let Some(spot) = self.spot_of_written_text(label)?
        {
            return Ok(spot);
        }
        if !Self::is_ready(control.as_ref()) {
            control = self.wait_for_control(label, Effort::Full)?;
        }
        if let Some(control) = control {
            self.warn_if_disabled(label, &control);
            return TargetResolver::spot_of_element(self.desktop, &control.element);
        }
        self.spot_of_written_text(label)?.with_context(|| {
            format!(
                "{} and the text is not readable in the picture either",
                TargetResolver::no_such_control(self.desktop, self.focus, label)
            )
        })
    }

    fn spot_of_written_text(&self, text: &str) -> Result<Option<Spot>> {
        TargetResolver::spot_of_written_text(self.desktop, self.focus, text)
    }

    fn wait_for_control(&mut self, label: &str, effort: Effort) -> Result<Option<FoundElement>> {
        self.ensure_controls_are_readable()?;
        let patience = match effort {
            Effort::Quick => Self::PATIENCE_BEFORE_READING_PIXELS,
            Effort::Full => Self::PATIENCE_FOR_CONTROL,
        };
        let (pacer, focus) = (self.pacer, self.focus);
        let mut found = None;
        pacer.wait_until(patience, Self::CONTROL_INTERVAL, || {
            found = TargetResolver::find_control(self.desktop, focus, label, effort);
            Self::is_ready(found.as_ref())
        })?;
        Ok(found)
    }

    fn is_ready(control: Option<&FoundElement>) -> bool {
        control.is_some_and(|control| control.info.is_enabled)
    }

    fn warn_if_disabled(&mut self, label: &str, control: &FoundElement) {
        if !control.info.is_enabled {
            self.note(format!("\"{label}\" is disabled, so this may do nothing"));
        }
    }

    fn ensure_controls_are_readable(&self) -> Result<()> {
        if TargetResolver::named_window(self.desktop, self.focus).is_none() {
            self.ensure_expected_window_is_in_front()?;
        }
        TargetResolver::windows_to_search(self.desktop, self.focus)
            .first()
            .map_or(Ok(()), Self::ensure_accepts_input)
    }

    fn ensure_pointer_reaches_window(point: Point) -> Result<()> {
        WindowFinder::at(point).map_or(Ok(()), |window| Self::ensure_accepts_input(&window))
    }
}

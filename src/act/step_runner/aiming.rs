use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};

use super::StepRunner;
use crate::act::models::{Step, Target};
use crate::act::spot_checker::SpotChecker;
use crate::act::target_resolver::TargetResolver;
use crate::element::{
    Effort, ElementActor, ElementReader, KnownElement, LabelFit, LabelMatch, UiElement,
};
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
    const TIME_FOR_PRECISE_ANSWER: Duration = Duration::from_millis(40);
    const TIME_FOR_HOVER_EFFECTS: Duration = Duration::from_millis(80);
    const LONGEST_LAG_OF_REPORTED_PLACE: Duration = Duration::from_millis(700);
    const HITS_THAT_CONFIRM_PLACE: u32 = 2;

    pub(super) fn go_to(&mut self, target: Option<&Target>) -> Result<PointerReservation> {
        let destination = target.map(|target| self.reach(target)).transpose()?;
        self.hold_pointer_at(destination)
    }

    pub(super) fn go_to_press(&mut self, target: Option<&Target>) -> Result<PointerReservation> {
        let destination = target
            .map(|target| self.reach_to_press(target))
            .transpose()?;
        self.hold_pointer_at(destination)
    }

    pub(super) fn reach_to_press(&mut self, target: &Target) -> Result<Point> {
        let spot = self.uncover(target)?;
        self.ensure_not_covered(&spot, target)?;
        if InputDriver::cursor() == spot.point {
            return Ok(spot.point);
        }
        let wanted_thing = self.thing_before_mouse_comes(spot.point)?;
        let point = self.travel(spot, target)?;
        if let Some(wanted_thing) = wanted_thing {
            self.ensure_nothing_else_came_up(&wanted_thing, point, target)?;
        }
        Ok(point)
    }

    fn reach(&mut self, target: &Target) -> Result<Point> {
        let spot = self.uncover(target)?;
        if self.desktop.input.moves_like_human() {
            self.travel(spot, target)
        } else {
            Ok(spot.point)
        }
    }

    fn travel(&mut self, spot: Spot, target: &Target) -> Result<Point> {
        self.desktop.input.travel_to(spot.point, None, self.pacer)?;
        let spot = self.where_it_is_now(spot, target)?;
        let spot = TargetResolver::with_reachable_point(self.desktop, spot);
        Ok(self.bring_to_top(spot, target)?.point)
    }

    fn hold_pointer_at(&mut self, destination: Option<Point>) -> Result<PointerReservation> {
        let reservation = self.desktop.input.approach(destination, self.pacer)?;
        Self::ensure_pointer_reaches_window(InputDriver::cursor())?;
        Ok(reservation)
    }

    pub(super) fn uncover(&mut self, target: &Target) -> Result<Spot> {
        let mut spot = self.spot(target)?;
        if let Some(element) = &spot.element
            && self.wait_if_early_presses_are_ignored(element)?
        {
            spot = self.spot(target)?;
        }
        let spot = self.bring_to_top(spot, target)?;
        self.follow_until_in_place(spot, target)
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
        self.follow_until_in_place(spot, target)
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
        let mut hidden_control = control
            .is_none()
            .then(|| self.control_waiting_out_of_sight(label))
            .flatten();
        if hidden_control.is_none() && !self.is_ready(control.as_ref()) {
            control = self.wait_for_control(label, Effort::Full)?;
        }
        if control.is_none() && hidden_control.is_none() {
            hidden_control = self.control_out_of_sight(label);
        }
        if let Some(hidden) = &hidden_control {
            let _ = ElementActor::scroll_to(&hidden.control.element);
        }
        let found = control.or(hidden_control).with_context(|| {
            format!(
                "{}; {}",
                TargetResolver::no_such_control(self.desktop, self.focus, label),
                TargetResolver::way_to_look_further(label)
            )
        })?;
        let found = self.only_one_that_fits(label, found)?;
        Ok(found.control.element)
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
        TargetResolver::spot_of_element(self.desktop, element, self.pacer)
            .or_else(|_| self.spot(target))
    }

    fn follow_until_in_place(&mut self, mut spot: Spot, target: &Target) -> Result<Spot> {
        let started_at = Instant::now();
        let mut times_hit = 0;
        while self.has_acted
            && times_hit < Self::HITS_THAT_CONFIRM_PLACE
            && started_at.elapsed() < Self::LONGEST_LAG_OF_REPORTED_PLACE
        {
            let Some(element) = &spot.element else {
                break;
            };
            let spots = self.desktop.element_reader.spots();
            if spots.is_hit_at(element, spot.point) {
                times_hit += 1;
            } else {
                times_hit = 0;
                spot = self.where_it_is_now(spot, target)?;
            }
            self.pacer.pause(Self::TIME_FOR_PRECISE_ANSWER)?;
        }
        if times_hit < Self::HITS_THAT_CONFIRM_PLACE {
            spot = TargetResolver::with_reachable_point(self.desktop, spot);
        }
        Ok(spot)
    }

    fn ensure_not_covered(&self, spot: &Spot, target: &Target) -> Result<()> {
        let Some(element) = &spot.element else {
            return Ok(());
        };
        let spots = self.desktop.element_reader.spots();
        if spots.control_covering(element, spot.point).is_none() {
            return Ok(());
        }
        self.pacer.pause(Self::TIME_FOR_PRECISE_ANSWER)?;
        spots
            .control_covering(element, spot.point)
            .map_or(Ok(()), |cover| {
                Err(anyhow!(
                    "{cover} covers {target}, so nothing was pressed; look again"
                ))
            })
    }

    fn thing_before_mouse_comes(&self, point: Point) -> Result<Option<KnownElement>> {
        let spots = self.desktop.element_reader.spots();
        let does_app_answer =
            !UserGuard::is_agent_holding_button() && spots.thing_at(point).is_some();
        if !does_app_answer {
            return Ok(None);
        }
        self.pacer.pause(Self::TIME_FOR_PRECISE_ANSWER)?;
        Ok(spots.thing_at(point))
    }

    fn ensure_nothing_else_came_up(
        &self,
        wanted_thing: &KnownElement,
        point: Point,
        target: &Target,
    ) -> Result<()> {
        let spots = self.desktop.element_reader.spots();
        let arrived_at = Instant::now();
        let mut other_thing = None;
        self.pacer
            .wait_until(Self::PATIENCE_FOR_POPUP, Self::POPUP_INTERVAL, || {
                other_thing = spots
                    .thing_at(point)
                    .filter(|thing| !spots.are_same_thing(thing, wanted_thing));
                other_thing.is_none() && arrived_at.elapsed() >= Self::TIME_FOR_HOVER_EFFECTS
            })?;
        other_thing.map_or(Ok(()), |thing| {
            Err(anyhow!(
                "{thing} came up at {target} where {wanted_thing} was, so nothing was pressed; look again"
            ))
        })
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
            None => {
                TargetResolver::spot_without_label(self.desktop, self.focus, target, self.pacer)
            }
        }
        .with_context(|| format!("cannot point at {target}"))
    }

    fn spot_of_label(&mut self, label: &str) -> Result<Spot> {
        let mut control = self.wait_for_control(label, Effort::Quick)?;
        if control.is_none()
            && let Ok([only_spot]) = <[Spot; 1]>::try_from(self.spots_of_written_text(label)?)
        {
            return Ok(only_spot);
        }
        if control.is_none() {
            control = self.control_waiting_out_of_sight(label);
        }
        if !self.is_ready(control.as_ref()) {
            control = self.wait_for_control(label, Effort::Full)?;
        }
        if control.is_none() {
            let mut spots = self.spots_of_written_text(label)?;
            ensure!(
                spots.len() < 2,
                TargetResolver::list_places(self.desktop, self.focus, label, &spots)
            );
            if let Some(only_spot) = spots.pop() {
                return Ok(only_spot);
            }
        }
        let found = control
            .or_else(|| self.control_out_of_sight(label))
            .with_context(|| {
                format!(
                    "{} and the text is not readable in the picture either; {}",
                    TargetResolver::no_such_control(self.desktop, self.focus, label),
                    TargetResolver::way_to_look_further(label)
                )
            })?;
        let found = self.only_one_that_fits(label, found)?;
        TargetResolver::spot_of_element(self.desktop, &found.innermost.element, self.pacer)
    }

    fn spots_of_written_text(&self, text: &str) -> Result<Vec<Spot>> {
        TargetResolver::spots_of_written_text(self.desktop, self.focus, text)
    }

    fn only_one_that_fits(&mut self, label: &str, found: LabelMatch) -> Result<LabelMatch> {
        ensure!(
            found.rivals.is_empty(),
            TargetResolver::list_all_that_fit(self.desktop, self.focus, label, found)
        );
        if !found.fit.is_enabled {
            self.note(format!("\"{label}\" is disabled, so this may do nothing"));
        }
        Ok(found)
    }

    fn wait_for_control(&mut self, label: &str, effort: Effort) -> Result<Option<LabelMatch>> {
        self.ensure_controls_are_readable()?;
        let patience = match effort {
            Effort::Quick if !self.has_acted => Duration::ZERO,
            Effort::Quick => Self::PATIENCE_BEFORE_READING_PIXELS,
            Effort::Full => Self::PATIENCE_FOR_CONTROL,
        };
        let (pacer, focus) = (self.pacer, self.focus);
        let mut found = None;
        pacer.wait_until(patience, Self::CONTROL_INTERVAL, || {
            found = TargetResolver::find_control(self.desktop, focus, label, effort);
            self.is_ready(found.as_ref())
        })?;
        Ok(found)
    }

    pub(super) fn wait_for_control_anywhere(&mut self, label: &str) -> Result<LabelMatch> {
        self.ensure_controls_are_readable()?;
        let (pacer, focus) = (self.pacer, self.focus);
        let mut found = None;
        pacer.wait_until(Self::PATIENCE_FOR_CONTROL, Self::CONTROL_INTERVAL, || {
            found = TargetResolver::find_control(self.desktop, focus, label, Effort::Quick)
                .or_else(|| TargetResolver::find_control_out_of_sight(self.desktop, focus, label));
            found.is_some()
        })?;
        let found = found
            .with_context(|| TargetResolver::no_such_control(self.desktop, self.focus, label))?;
        self.only_one_that_fits(label, found)
    }

    fn control_waiting_out_of_sight(&mut self, label: &str) -> Option<LabelMatch> {
        if self.has_acted {
            return None;
        }
        TargetResolver::find_control_out_of_sight(self.desktop, self.focus, label)
            .filter(|hidden| hidden.fit == LabelFit::PERFECT)
    }

    fn control_out_of_sight(&mut self, label: &str) -> Option<LabelMatch> {
        TargetResolver::find_control_out_of_sight(self.desktop, self.focus, label)
    }

    fn is_ready(&self, found: Option<&LabelMatch>) -> bool {
        let may_rivals_leave = self.has_acted;
        found.is_some_and(|found| {
            found.fit.is_enabled && (found.rivals.is_empty() || !may_rivals_leave)
        })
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

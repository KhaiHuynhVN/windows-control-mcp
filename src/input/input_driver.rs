use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetDoubleClickTime, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSE_EVENT_FLAGS,
    MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN,
    MOUSEEVENTF_XUP, MOUSEINPUT, SendInput, VIRTUAL_KEY, VK_ESCAPE, VK_MENU, VK_RETURN, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, SM_CXDOUBLECLK, SM_CYDOUBLECLK, SM_SWAPBUTTON, WHEEL_DELTA,
    XBUTTON1, XBUTTON2,
};

use super::chance::Chance;
use super::constants::{EXTENDED_KEYS, KEY_WITHOUT_MEANING};
use super::even_motion::EvenMotion;
use super::human_motion::HumanMotion;
use super::keyboard_layout::KeyboardLayout;
use super::models::{
    FinishedClick, Hand, HeldKey, KeyChord, KeyReach, Motion, MouseButton, TypingDeed, TypingMoment,
};
use super::pacer::Pacer;
use super::user_guard::{PointerReservation, UserGuard};
use crate::geometry::{Point, Route};
use crate::pointer::AgentPointer;
use crate::screen::{DisplayClock, Monitors};
use crate::window::WindowFinder;

#[derive(Default)]
pub struct InputDriver {
    pointer: Option<Point>,
    moves_like_human: bool,
    types_like_human: bool,
    held_buttons: Vec<MouseButton>,
    held_keys: Vec<VIRTUAL_KEY>,
    lets_go_of_keys_soon: bool,
    keys_let_go_soon: usize,
    last_click: Option<FinishedClick>,
    buttons_used_at: Option<Instant>,
}

impl InputDriver {
    pub const TYPING_INTERVAL: Duration = Duration::from_millis(8);
    pub const CHARACTERS_PER_BURST: usize = 20;
    const HOVER_BEFORE_PRESS: Duration = Duration::from_millis(20);
    const PRESS_DURATION: Duration = Duration::from_millis(20);
    const GAP_BETWEEN_CLICKS: Duration = Duration::from_millis(60);
    const DRAG_DWELL: Duration = Duration::from_millis(60);
    const USUAL_DRAG_DURATION: Duration = Duration::from_millis(300);
    const SECONDS_HUMANS_LINGER: [f64; 2] = [0.0, 0.10];
    const SECONDS_HUMANS_PRESS: [f64; 2] = [0.06, 0.13];
    const SECONDS_HUMANS_PRESS_KEY: [f64; 2] = [0.065, 0.12];
    const SECONDS_HUMANS_HOLD_MODIFIER_AROUND_KEY: [f64; 2] = [0.05, 0.12];
    const SECONDS_HUMANS_WAIT_BETWEEN_CHORDS: [f64; 2] = [0.09, 0.22];
    const LONGEST_NAP_WITH_KEY_DOWN: Duration = Duration::from_millis(3);
    const MOUSE_TO_KEY_RELEASE: Duration = Duration::from_millis(50);
    const MOTION_INTERVAL: Duration = Duration::from_millis(8);
    const LONGEST_STEP: Duration = Duration::from_millis(20);
    const TIME_FOR_APPS_TO_SEE_CORNER: Duration = Duration::from_millis(17);
    const WHEEL_INTERVAL: Duration = Duration::from_millis(12);
    const ABSOLUTE_RANGE: i64 = 65_536;

    pub fn cursor() -> Point {
        let mut position = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut position);
        }
        position.into()
    }

    pub fn double_click_time() -> Duration {
        Duration::from_millis(u64::from(unsafe { GetDoubleClickTime() }))
    }

    pub const fn forget_pointer(&mut self) {
        self.pointer = None;
    }

    pub const fn move_like_human(&mut self, is_wanted: bool) {
        self.moves_like_human = is_wanted;
    }

    pub const fn moves_like_human(&self) -> bool {
        self.moves_like_human
    }

    pub const fn type_like_human(&mut self, is_wanted: bool) {
        self.types_like_human = is_wanted;
    }

    pub const fn types_like_human(&self) -> bool {
        self.types_like_human
    }

    pub fn approach(
        &mut self,
        destination: Option<Point>,
        pacer: &Pacer,
    ) -> Result<PointerReservation> {
        let interference = pacer.give_way(Hand::Mouse)?;
        let place_before_user_moved = self.pointer.filter(|_| interference.has_moved_pointer);
        let goal = destination.or(place_before_user_moved);
        if self.moves_like_human
            && let Some(point) = goal
        {
            self.stroll_to(point, None, pacer)?;
        }
        let reservation = UserGuard::reserve_pointer();
        if let Some(point) = goal {
            self.move_to(point)?;
        }
        Ok(reservation)
    }

    pub fn travel_to(
        &mut self,
        destination: Point,
        wanted: Option<Duration>,
        pacer: &Pacer,
    ) -> Result<()> {
        Self::ensure_on_desktop(destination)?;
        if self.moves_like_human {
            pacer.give_way(Hand::Mouse)?;
            return self.stroll_to(destination, wanted, pacer);
        }
        let _reserved = self.approach(None, pacer)?;
        let route = Route::between(Self::cursor(), destination);
        self.trace(route, wanted, Duration::ZERO, pacer)
    }

    pub fn move_to(&mut self, point: Point) -> Result<()> {
        Self::ensure_on_desktop(point)?;
        AgentPointer::lead_to(point);
        self.place_pointer_at(point)
    }

    fn place_pointer_at(&mut self, point: Point) -> Result<()> {
        let desktop = Monitors::whole_desktop();
        let normalize = |position: i32, size: i32| {
            let size = i64::from(size);
            ((i64::from(position) * Self::ABSOLUTE_RANGE + size - 1) / size) as i32
        };
        self.pointer = Some(point);
        Self::send(&[Self::mouse_input(
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
            Point::new(
                normalize(point.x - desktop.left, desktop.width),
                normalize(point.y - desktop.top, desktop.height),
            ),
            0,
        )])
    }

    pub fn click(&mut self, button: MouseButton, count: u32, pacer: &Pacer) -> Result<()> {
        pacer.pause(self.time_to_hover(Self::HOVER_BEFORE_PRESS))?;
        self.keep_apart_from_last_click(count, pacer)?;
        (0..count.max(1)).try_for_each(|click| {
            if click > 0 {
                pacer.pause(self.time_to_press(Self::GAP_BETWEEN_CLICKS))?;
            }
            self.press_button(button)?;
            pacer.pause(self.time_to_press(Self::PRESS_DURATION))?;
            self.release_button(button)
        })?;
        self.last_click = Some(FinishedClick {
            point: Self::cursor(),
            count,
            finished_at: Instant::now(),
        });
        Ok(())
    }

    pub fn drag(
        &mut self,
        path: &[Point],
        button: MouseButton,
        wanted: Option<Duration>,
        pacer: &Pacer,
    ) -> Result<()> {
        let route = Route::through(path).context("the drag has no starting point")?;
        path.iter().copied().try_for_each(Self::ensure_on_desktop)?;
        self.move_to(route.start())?;
        pacer.pause(self.time_to_hover(Self::DRAG_DWELL))?;
        self.press_button(button)?;
        pacer.pause(self.time_to_hover(Self::DRAG_DWELL))?;
        self.trace(route, wanted, Self::USUAL_DRAG_DURATION, pacer)?;
        pacer.pause(self.time_to_hover(Self::DRAG_DWELL))?;
        self.release_button(button)
    }

    pub fn glide(&mut self, path: &[Point], wanted: Option<Duration>, pacer: &Pacer) -> Result<()> {
        let route = Route::through(path).context("the movement has no end point")?;
        path.iter().copied().try_for_each(Self::ensure_on_desktop)?;
        self.trace(route, wanted, Duration::ZERO, pacer)
    }

    pub fn nudge(
        &mut self,
        [right, down]: [i32; 2],
        wanted: Option<Duration>,
        pacer: &Pacer,
    ) -> Result<()> {
        let route = Route::between(Point::new(0, 0), Point::new(right, down));
        let motion: Box<dyn Motion> = if self.moves_like_human {
            Box::new(HumanMotion::towards(route, wanted, Self::scale_here()))
        } else {
            Box::new(EvenMotion::along(route, wanted.unwrap_or_default()))
        };
        let mut elapsed = Duration::ZERO;
        let mut sent = Point::new(0, 0);
        loop {
            let moved_at = Instant::now();
            let reached = motion.place_at(elapsed);
            let step = Point::new(reached.x - sent.x, reached.y - sent.y);
            if step != Point::new(0, 0) {
                Self::send(&[Self::mouse_input(MOUSEEVENTF_MOVE, step, 0)])?;
                AgentPointer::lead_to(Self::cursor());
                sent = reached;
            }
            if elapsed >= motion.duration() {
                self.pointer = Some(Self::cursor());
                return Ok(());
            }
            elapsed += Self::time_until_next_place(moved_at, pacer)?;
        }
    }

    pub fn scroll(notches_down: f64, notches_right: f64, pacer: &Pacer) -> Result<()> {
        let largest_distance = notches_down.abs().max(notches_right.abs());
        let event_count = largest_distance.ceil().max(1.0) as u32;
        (0..event_count).try_for_each(|_| {
            let share_of = |notches: f64| {
                (notches * f64::from(WHEEL_DELTA) / f64::from(event_count)).round() as i32
            };
            let events = [
                (MOUSEEVENTF_WHEEL, -share_of(notches_down)),
                (MOUSEEVENTF_HWHEEL, share_of(notches_right)),
            ];
            events
                .iter()
                .filter(|(_, amount)| *amount != 0)
                .try_for_each(|&(direction, amount)| {
                    Self::send(&[Self::mouse_input(direction, Point::new(0, 0), amount)])
                })?;
            pacer.pause(Self::WHEEL_INTERVAL)
        })
    }

    pub fn press_button(&mut self, button: MouseButton) -> Result<()> {
        let (press, _, extra) = Self::button_events(button);
        Self::send(&[Self::mouse_input(press, Point::new(0, 0), extra)])?;
        self.held_buttons.push(button);
        self.buttons_used_at = Some(Instant::now());
        UserGuard::note_agent_button(true);
        Ok(())
    }

    pub fn release_button(&mut self, button: MouseButton) -> Result<()> {
        let (_, release, extra) = Self::button_events(button);
        self.held_buttons.retain(|held| *held != button);
        let outcome = Self::send(&[Self::mouse_input(release, Point::new(0, 0), extra)]);
        self.buttons_used_at = Some(Instant::now());
        UserGuard::note_agent_button(!self.held_buttons.is_empty());
        outcome
    }

    pub fn time_since_buttons_were_used(&self) -> Duration {
        self.buttons_used_at
            .map_or(Duration::MAX, |moment| moment.elapsed())
    }

    pub fn press_key(&mut self, key: VIRTUAL_KEY) -> Result<()> {
        self.press_marked_key(key, UserGuard::AGENT_INPUT_MARK)
    }

    pub fn release_key(&mut self, key: VIRTUAL_KEY) -> Result<()> {
        self.release_marked_key(key, UserGuard::AGENT_INPUT_MARK)
    }

    pub fn press_chord(&mut self, chord: &KeyChord, hold: Duration, pacer: &Pacer) -> Result<()> {
        let around_key = if chord.modifiers.is_empty() {
            Duration::ZERO
        } else {
            self.time_of_human_hand(Self::SECONDS_HUMANS_HOLD_MODIFIER_AROUND_KEY)
        };
        let press_duration =
            Self::PRESS_DURATION.max(self.time_of_human_hand(Self::SECONDS_HUMANS_PRESS_KEY));
        self.while_letting_go_of_keys_soon(|driver| {
            driver.while_holding(&chord.modifiers, UserGuard::AGENT_INPUT_MARK, |driver| {
                pacer.pause(around_key)?;
                driver.press_key(chord.key)?;
                Self::pause_unless_user_steps_in(hold.max(press_duration), pacer)?;
                driver.release_key(chord.key)?;
                pacer.pause(around_key / 2)
            })
        })
    }

    pub fn time_between_chords(&self) -> Duration {
        self.time_of_human_hand(Self::SECONDS_HUMANS_WAIT_BETWEEN_CHORDS)
    }

    pub fn while_holding_with_mouse(
        &mut self,
        keys: &[VIRTUAL_KEY],
        pacer: &Pacer,
        act: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        if keys.is_empty() {
            return act(self);
        }
        self.while_holding(keys, UserGuard::AGENT_KEY_FOR_APP_ONLY_MARK, |driver| {
            act(driver)?;
            pacer.pause(Self::MOUSE_TO_KEY_RELEASE)
        })
    }

    pub fn type_burst(burst: &[char]) -> Result<()> {
        let events: Vec<INPUT> = Self::events_that_make_input_methods_forget_unfinished_word()
            .into_iter()
            .chain(
                burst
                    .iter()
                    .flat_map(|&character| Self::character_events(character)),
            )
            .collect();
        Self::send(&events)
    }

    pub fn type_with_real_keys(&mut self, character: char, pacer: &Pacer) -> Result<()> {
        let chords = KeyboardLayout::in_use()
            .chords_for(character)
            .with_context(|| {
                format!(
                    "the current keyboard layout has no key for '{character}'; leave method out to send it directly"
                )
            })?;
        Self::protect_from_input_methods()?;
        chords
            .iter()
            .try_for_each(|chord| self.press_chord(chord, Self::PRESS_DURATION, pacer))
    }

    pub fn play(
        &mut self,
        plan: &[TypingMoment],
        stretch: f64,
        pacer: &Pacer,
        typed_count: &mut usize,
    ) -> Result<()> {
        let mut held: Vec<HeldKey> = Vec::new();
        self.while_letting_go_of_keys_soon(|driver| {
            let outcome =
                driver.play_until_interrupted(plan, stretch, pacer, typed_count, &mut held);
            held.iter().rev().for_each(|&key| {
                let _ = driver.release_marked_key(key.key, Self::mark_for(key.reach));
            });
            outcome
        })
    }

    fn play_until_interrupted(
        &mut self,
        plan: &[TypingMoment],
        stretch: f64,
        pacer: &Pacer,
        typed_count: &mut usize,
        held: &mut Vec<HeldKey>,
    ) -> Result<()> {
        let started_at = Instant::now();
        let window = WindowFinder::active_id();
        let _ = UserGuard::take_held_back_agent_keys();
        for moment in plan {
            let due = Duration::from_secs_f64(moment.at * stretch);
            Self::pause_unless_user_steps_in(due.saturating_sub(started_at.elapsed()), pacer)?;
            let must_stop =
                UserGuard::has_user_reached_an_app() || WindowFinder::active_id() != window;
            if must_stop {
                return Ok(());
            }
            match moment.deed {
                TypingDeed::Press(key) => {
                    Self::protect_from_input_methods()?;
                    self.press_marked_key(key.key, Self::mark_for(key.reach))?;
                    held.push(key);
                }
                TypingDeed::Release(key) => {
                    held.retain(|other| *other != key);
                    self.release_marked_key(key.key, Self::mark_for(key.reach))?;
                }
                TypingDeed::Send(character) => Self::send(&Self::character_events(character))?,
            }
            if UserGuard::take_held_back_agent_keys() > 0 {
                return Ok(());
            }
            if moment.ends_character {
                *typed_count += 1;
            }
        }
        Ok(())
    }

    fn pause_unless_user_steps_in(duration: Duration, pacer: &Pacer) -> Result<()> {
        let started_at = Instant::now();
        loop {
            let rest = duration.saturating_sub(started_at.elapsed());
            if rest.is_zero() || UserGuard::has_user_reached_an_app() {
                return pacer.checkpoint();
            }
            pacer.pause(rest.min(Self::LONGEST_NAP_WITH_KEY_DOWN))?;
        }
    }

    pub fn make_input_methods_forget_unfinished_word() -> Result<()> {
        Self::send(&Self::events_that_make_input_methods_forget_unfinished_word())
    }

    fn protect_from_input_methods() -> Result<()> {
        if UserGuard::has_met_input_method() {
            Self::make_input_methods_forget_unfinished_word()
        } else {
            Ok(())
        }
    }

    const fn mark_for(reach: KeyReach) -> usize {
        match reach {
            KeyReach::Everything => UserGuard::AGENT_INPUT_MARK,
            KeyReach::OtherHooksOnly => UserGuard::AGENT_KEY_FOR_OTHER_HOOKS_ONLY_MARK,
        }
    }

    pub const fn is_holding_anything(&self) -> bool {
        !self.held_buttons.is_empty() || !self.held_keys.is_empty()
    }

    pub fn release_everything(&mut self) {
        self.held_buttons.clone().into_iter().for_each(|button| {
            let _ = self.release_button(button);
        });
        self.held_keys.clone().into_iter().rev().for_each(|key| {
            let _ = self.release_key(key);
        });
    }

    pub fn send_motionless_input() {
        let _ = Self::send(&[Self::mouse_input(
            MOUSE_EVENT_FLAGS::default(),
            Point::new(0, 0),
            0,
        )]);
    }

    pub fn switch_to_next_window() {
        let [press_alt, release_alt] = Self::key_tap(VK_MENU, UserGuard::AGENT_INPUT_MARK);
        let [press_escape, release_escape] = Self::key_tap(VK_ESCAPE, UserGuard::AGENT_INPUT_MARK);
        let _ = Self::send(&[press_alt, press_escape, release_escape, release_alt]);
    }

    fn stroll_to(&mut self, goal: Point, wanted: Option<Duration>, pacer: &Pacer) -> Result<()> {
        Self::ensure_on_desktop(goal)?;
        while Self::cursor() != goal {
            let route = Route::between(Self::cursor(), goal);
            let motion = if self.held_buttons.is_empty() {
                HumanMotion::towards(route, wanted, Self::scale_here())
            } else {
                HumanMotion::tracing(route, wanted, Self::scale_here())
            };
            let has_arrived = {
                let _travelling = UserGuard::begin_pointer_travel();
                self.follow(&motion, pacer, Self::is_user_reaching_for_mouse)?
            };
            if has_arrived {
                break;
            }
            pacer.give_way(Hand::Mouse)?;
        }
        Ok(())
    }

    fn trace(
        &mut self,
        route: Route,
        wanted: Option<Duration>,
        usual: Duration,
        pacer: &Pacer,
    ) -> Result<()> {
        let motion: Box<dyn Motion> = if self.moves_like_human {
            Box::new(HumanMotion::tracing(route, wanted, Self::scale_here()))
        } else {
            Box::new(EvenMotion::along(route, wanted.unwrap_or(usual)))
        };
        self.follow(&*motion, pacer, || false).map(|_| ())
    }

    fn follow(
        &mut self,
        motion: &dyn Motion,
        pacer: &Pacer,
        must_give_way: impl Fn() -> bool,
    ) -> Result<bool> {
        let desktop = Monitors::whole_desktop();
        let clock = DisplayClock::read();
        let mut elapsed = Duration::ZERO;
        let mut travelled = 0.0;
        loop {
            let seen_at = elapsed + DisplayClock::time_until_cursor_is_seen();
            let outline_seen_at = elapsed + clock.time_until_window_is_seen();
            let [place, place_of_outline] = [seen_at, outline_seen_at]
                .map(|moment| desktop.nearest_point_to(motion.place_at(moment)));
            let distance = motion.distance_at(seen_at);
            let corners = motion.route().corners_cut_between(travelled, distance);
            self.turn_at(&corners, pacer)?;
            travelled = distance.max(travelled);
            let moved_at = Instant::now();
            AgentPointer::lead_to(place_of_outline);
            self.place_pointer_at(place)?;
            if seen_at >= motion.duration() {
                return Ok(true);
            }
            pacer.pause(clock.time_until_step(Self::MOTION_INTERVAL))?;
            elapsed += moved_at.elapsed().min(Self::LONGEST_STEP);
            if must_give_way() {
                return Ok(false);
            }
        }
    }

    fn turn_at(&mut self, corners: &[Point], pacer: &Pacer) -> Result<()> {
        corners.iter().try_for_each(|&corner| {
            self.move_to(corner)?;
            pacer.pause(Self::TIME_FOR_APPS_TO_SEE_CORNER)
        })
    }

    fn time_until_next_place(moved_at: Instant, pacer: &Pacer) -> Result<Duration> {
        pacer.pause(Self::MOTION_INTERVAL)?;
        Ok(moved_at.elapsed().min(Self::LONGEST_STEP))
    }

    fn is_user_reaching_for_mouse() -> bool {
        !UserGuard::is_agent_holding_button() && !UserGuard::is_out_of_the_way(Hand::Mouse)
    }

    fn time_to_hover(&self, usual: Duration) -> Duration {
        if self.moves_like_human {
            let extra = Chance::new().between(Self::SECONDS_HUMANS_LINGER);
            usual + Duration::from_secs_f64(extra)
        } else {
            usual
        }
    }

    fn time_to_press(&self, usual: Duration) -> Duration {
        if self.moves_like_human {
            let unhurried = Chance::new().between(Self::SECONDS_HUMANS_PRESS);
            Duration::from_secs_f64(unhurried).min(Self::double_click_time() / 4)
        } else {
            usual
        }
    }

    fn time_of_human_hand(&self, seconds: [f64; 2]) -> Duration {
        if self.types_like_human {
            Duration::from_secs_f64(Chance::new().between(seconds))
        } else {
            Duration::ZERO
        }
    }

    fn scale_here() -> u32 {
        Monitors::scale_percent_at(Self::cursor())
    }

    fn ensure_on_desktop(point: Point) -> Result<()> {
        ensure!(
            Monitors::whole_desktop().contains(point),
            "point {},{} is outside every monitor",
            point.x,
            point.y
        );
        Ok(())
    }

    fn while_holding(
        &mut self,
        keys: &[VIRTUAL_KEY],
        mark: usize,
        act: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        let newly_held: Vec<VIRTUAL_KEY> = keys
            .iter()
            .copied()
            .filter(|key| !self.held_keys.contains(key))
            .collect();
        let outcome = newly_held
            .iter()
            .try_for_each(|&key| self.press_marked_key(key, mark))
            .and_then(|()| act(self));
        newly_held.iter().rev().for_each(|&key| {
            let _ = self.release_marked_key(key, mark);
        });
        outcome
    }

    fn while_letting_go_of_keys_soon(
        &mut self,
        act: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        self.lets_go_of_keys_soon = true;
        let outcome = act(self);
        self.lets_go_of_keys_soon = false;
        self.note_keys_let_go_soon(0);
        outcome
    }

    fn note_keys_let_go_soon(&mut self, count: usize) {
        self.keys_let_go_soon = count;
        UserGuard::note_keys_agent_lets_go_soon(count);
    }

    fn press_marked_key(&mut self, key: VIRTUAL_KEY, mark: usize) -> Result<()> {
        if self.lets_go_of_keys_soon {
            self.note_keys_let_go_soon(self.keys_let_go_soon + 1);
        }
        Self::send(&[Self::key_input(key, KEYBD_EVENT_FLAGS::default(), mark)])?;
        self.held_keys.push(key);
        Ok(())
    }

    fn release_marked_key(&mut self, key: VIRTUAL_KEY, mark: usize) -> Result<()> {
        self.held_keys.retain(|held| *held != key);
        let outcome = Self::send(&[Self::key_input(key, KEYEVENTF_KEYUP, mark)]);
        if self.lets_go_of_keys_soon {
            self.note_keys_let_go_soon(self.keys_let_go_soon.saturating_sub(1));
        }
        outcome
    }

    fn keep_apart_from_last_click(&self, count: u32, pacer: &Pacer) -> Result<()> {
        let Some(last) = self.last_click else {
            return Ok(());
        };
        let here = Self::cursor();
        let [width, height] = [SM_CXDOUBLECLK, SM_CYDOUBLECLK]
            .map(|double_click_size| unsafe { GetSystemMetrics(double_click_size) });
        let is_same_place =
            (here.x - last.point.x).abs() <= width && (here.y - last.point.y).abs() <= height;
        if is_same_place && count.max(last.count) > 1 {
            pacer.pause(Self::double_click_time().saturating_sub(last.finished_at.elapsed()))?;
        }
        Ok(())
    }

    fn events_that_make_input_methods_forget_unfinished_word() -> [INPUT; 2] {
        Self::key_tap(
            KEY_WITHOUT_MEANING,
            UserGuard::AGENT_KEY_FOR_OTHER_HOOKS_ONLY_MARK,
        )
    }

    fn character_events(character: char) -> Vec<INPUT> {
        let key = match character {
            '\n' => Some(VK_RETURN),
            '\t' => Some(VK_TAB),
            _ => None,
        };
        if let Some(key) = key {
            return Self::key_tap(key, UserGuard::AGENT_INPUT_MARK).to_vec();
        }
        let mut units = [0u16; 2];
        character
            .encode_utf16(&mut units)
            .iter()
            .flat_map(|&unit| {
                [
                    Self::unicode_input(unit, KEYEVENTF_UNICODE),
                    Self::unicode_input(unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP),
                ]
            })
            .collect()
    }

    fn button_events(button: MouseButton) -> (MOUSE_EVENT_FLAGS, MOUSE_EVENT_FLAGS, i32) {
        let are_buttons_swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
        match (button, are_buttons_swapped) {
            (MouseButton::Left, false) | (MouseButton::Right, true) => {
                (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0)
            }
            (MouseButton::Right, false) | (MouseButton::Left, true) => {
                (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, 0)
            }
            (MouseButton::Middle, _) => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, 0),
            (MouseButton::Back, _) => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, XBUTTON1 as i32),
            (MouseButton::Forward, _) => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, XBUTTON2 as i32),
        }
    }

    fn mouse_input(flags: MOUSE_EVENT_FLAGS, motion: Point, extra: i32) -> INPUT {
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: motion.x,
                    dy: motion.y,
                    mouseData: extra as u32,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: UserGuard::sign_for_this_process(UserGuard::AGENT_INPUT_MARK),
                },
            },
        }
    }

    fn key_tap(key: VIRTUAL_KEY, mark: usize) -> [INPUT; 2] {
        [KEYBD_EVENT_FLAGS::default(), KEYEVENTF_KEYUP]
            .map(|direction| Self::key_input(key, direction, mark))
    }

    fn key_input(key: VIRTUAL_KEY, direction: KEYBD_EVENT_FLAGS, mark: usize) -> INPUT {
        let reach = if EXTENDED_KEYS.contains(&key) {
            KEYEVENTF_EXTENDEDKEY
        } else {
            KEYBD_EVENT_FLAGS::default()
        };
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: key,
                    wScan: KeyboardLayout::scan_code_in_use(key),
                    dwFlags: direction | reach,
                    time: 0,
                    dwExtraInfo: UserGuard::sign_for_this_process(mark),
                },
            },
        }
    }

    fn unicode_input(unit: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0),
                    wScan: unit,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: UserGuard::sign_for_this_process(UserGuard::AGENT_INPUT_MARK),
                },
            },
        }
    }

    fn send(events: &[INPUT]) -> Result<()> {
        let accepted = unsafe { SendInput(events, size_of::<INPUT>() as i32) };
        UserGuard::note_agent_input();
        ensure!(
            accepted as usize == events.len(),
            "Windows blocked the input; the lock screen or a UAC prompt may be showing, which only the user can deal with"
        );
        Ok(())
    }
}

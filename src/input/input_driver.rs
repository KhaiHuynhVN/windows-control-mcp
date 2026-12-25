use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetDoubleClickTime, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC, MOUSE_EVENT_FLAGS,
    MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN,
    MOUSEEVENTF_XUP, MOUSEINPUT, MapVirtualKeyW, SendInput, VIRTUAL_KEY, VK_RETURN, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, SM_CXDOUBLECLK, SM_CYDOUBLECLK, SM_SWAPBUTTON, WHEEL_DELTA,
    XBUTTON1, XBUTTON2,
};

use super::constants::{EXTENDED_KEYS, KEY_WITHOUT_MEANING};
use super::key_parser::KeyParser;
use super::models::{FinishedClick, Hand, KeyChord, MouseButton};
use super::pacer::Pacer;
use super::user_guard::{PointerReservation, UserGuard};
use crate::geometry::Point;
use crate::screen::Monitors;

#[derive(Default)]
pub struct InputDriver {
    pointer: Option<Point>,
    held_buttons: Vec<MouseButton>,
    held_keys: Vec<VIRTUAL_KEY>,
    last_click: Option<FinishedClick>,
}

impl InputDriver {
    pub const TYPING_INTERVAL: Duration = Duration::from_millis(8);
    pub const CHARACTERS_PER_BURST: usize = 20;
    const HOVER_BEFORE_PRESS: Duration = Duration::from_millis(20);
    const PRESS_DURATION: Duration = Duration::from_millis(20);
    const GAP_BETWEEN_CLICKS: Duration = Duration::from_millis(60);
    const DRAG_DWELL: Duration = Duration::from_millis(60);
    const MOUSE_TO_KEY_RELEASE: Duration = Duration::from_millis(50);
    const MOTION_INTERVAL: Duration = Duration::from_millis(8);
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

    pub fn approach(
        &mut self,
        destination: Option<Point>,
        pacer: &Pacer,
    ) -> Result<PointerReservation> {
        let interference = pacer.give_way(Hand::Mouse)?;
        let reservation = UserGuard::reserve_pointer();
        let place_before_user_moved = self.pointer.filter(|_| interference.has_moved_pointer);
        if let Some(point) = destination.or(place_before_user_moved) {
            self.move_to(point)?;
        }
        Ok(reservation)
    }

    pub fn move_to(&mut self, point: Point) -> Result<()> {
        let desktop = Monitors::whole_desktop();
        ensure!(
            desktop.contains(point),
            "point {},{} is outside every monitor",
            point.x,
            point.y
        );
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
        pacer.pause(Self::HOVER_BEFORE_PRESS)?;
        self.keep_apart_from_last_click(count, pacer)?;
        (0..count.max(1)).try_for_each(|click| {
            if click > 0 {
                pacer.pause(Self::GAP_BETWEEN_CLICKS)?;
            }
            self.press_button(button)?;
            pacer.pause(Self::PRESS_DURATION)?;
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
        duration: Duration,
        pacer: &Pacer,
    ) -> Result<()> {
        let start = *path.first().context("the drag has no starting point")?;
        self.move_to(start)?;
        pacer.pause(Self::DRAG_DWELL)?;
        self.press_button(button)?;
        pacer.pause(Self::DRAG_DWELL)?;
        self.glide(path, duration, pacer)?;
        pacer.pause(Self::DRAG_DWELL)?;
        self.release_button(button)
    }

    pub fn glide(&mut self, path: &[Point], duration: Duration, pacer: &Pacer) -> Result<()> {
        let end = *path.last().context("the movement has no end point")?;
        let started_at = Instant::now();
        while started_at.elapsed() < duration {
            let progress = started_at.elapsed().as_secs_f64() / duration.as_secs_f64();
            self.move_to(Self::point_along(path, progress))?;
            pacer.pause(Self::MOTION_INTERVAL)?;
        }
        self.move_to(end)
    }

    pub fn nudge(
        &mut self,
        [right, down]: [i32; 2],
        duration: Duration,
        pacer: &Pacer,
    ) -> Result<()> {
        let started_at = Instant::now();
        let mut sent = Point::new(0, 0);
        loop {
            let progress = if duration.is_zero() {
                1.0
            } else {
                (started_at.elapsed().as_secs_f64() / duration.as_secs_f64()).min(1.0)
            };
            let reached = Point::new(
                (f64::from(right) * progress).round() as i32,
                (f64::from(down) * progress).round() as i32,
            );
            let motion = Point::new(reached.x - sent.x, reached.y - sent.y);
            if motion != Point::new(0, 0) {
                Self::send(&[Self::mouse_input(MOUSEEVENTF_MOVE, motion, 0)])?;
                sent = reached;
            }
            if progress >= 1.0 {
                self.pointer = Some(Self::cursor());
                return Ok(());
            }
            pacer.pause(Self::MOTION_INTERVAL)?;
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
        UserGuard::note_agent_button(true);
        Ok(())
    }

    pub fn release_button(&mut self, button: MouseButton) -> Result<()> {
        let (_, release, extra) = Self::button_events(button);
        self.held_buttons.retain(|held| *held != button);
        let outcome = Self::send(&[Self::mouse_input(release, Point::new(0, 0), extra)]);
        UserGuard::note_agent_button(!self.held_buttons.is_empty());
        outcome
    }

    pub fn press_key(&mut self, key: VIRTUAL_KEY) -> Result<()> {
        self.press_marked_key(key, UserGuard::AGENT_INPUT_MARK)
    }

    pub fn release_key(&mut self, key: VIRTUAL_KEY) -> Result<()> {
        self.release_marked_key(key, UserGuard::AGENT_INPUT_MARK)
    }

    pub fn press_chord(&mut self, chord: &KeyChord, hold: Duration, pacer: &Pacer) -> Result<()> {
        self.while_holding(&chord.modifiers, UserGuard::AGENT_INPUT_MARK, |driver| {
            driver.press_key(chord.key)?;
            pacer.pause(hold.max(Self::PRESS_DURATION))?;
            driver.release_key(chord.key)
        })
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

    pub fn type_with_real_key(&mut self, character: char, pacer: &Pacer) -> Result<()> {
        let chord = match character {
            '\n' => KeyChord {
                modifiers: Vec::new(),
                key: VK_RETURN,
            },
            '\t' => KeyChord {
                modifiers: Vec::new(),
                key: VK_TAB,
            },
            _ => KeyParser::chord_for_character(character)?,
        };
        Self::send(&Self::events_that_make_input_methods_forget_unfinished_word())?;
        self.press_chord(&chord, Self::PRESS_DURATION, pacer)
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

    fn press_marked_key(&mut self, key: VIRTUAL_KEY, mark: usize) -> Result<()> {
        Self::send(&[Self::key_input(key, KEYBD_EVENT_FLAGS::default(), mark)])?;
        self.held_keys.push(key);
        Ok(())
    }

    fn release_marked_key(&mut self, key: VIRTUAL_KEY, mark: usize) -> Result<()> {
        self.held_keys.retain(|held| *held != key);
        Self::send(&[Self::key_input(key, KEYEVENTF_KEYUP, mark)])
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

    fn point_along(path: &[Point], progress: f64) -> Point {
        let lengths: Vec<f64> = path
            .windows(2)
            .map(|leg| f64::from(leg[1].x - leg[0].x).hypot(f64::from(leg[1].y - leg[0].y)))
            .collect();
        let mut remaining = lengths.iter().sum::<f64>() * progress.clamp(0.0, 1.0);
        for (leg, &length) in path.windows(2).zip(&lengths) {
            if remaining <= length && length > 0.0 {
                let share = remaining / length;
                let between =
                    |from: i32, to: i32| from + (f64::from(to - from) * share).round() as i32;
                return Point::new(between(leg[0].x, leg[1].x), between(leg[0].y, leg[1].y));
            }
            remaining -= length;
        }
        path[path.len() - 1]
    }

    fn events_that_make_input_methods_forget_unfinished_word() -> [INPUT; 2] {
        [KEYBD_EVENT_FLAGS::default(), KEYEVENTF_KEYUP].map(|direction| {
            Self::key_input(
                KEY_WITHOUT_MEANING,
                direction,
                UserGuard::AGENT_KEY_FOR_OTHER_HOOKS_ONLY_MARK,
            )
        })
    }

    fn character_events(character: char) -> Vec<INPUT> {
        let key = match character {
            '\n' => Some(VK_RETURN),
            '\t' => Some(VK_TAB),
            _ => None,
        };
        if let Some(key) = key {
            return [KEYBD_EVENT_FLAGS::default(), KEYEVENTF_KEYUP]
                .map(|direction| Self::key_input(key, direction, UserGuard::AGENT_INPUT_MARK))
                .to_vec();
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

    const fn mouse_input(flags: MOUSE_EVENT_FLAGS, motion: Point, extra: i32) -> INPUT {
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: motion.x,
                    dy: motion.y,
                    mouseData: extra as u32,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: UserGuard::AGENT_INPUT_MARK,
                },
            },
        }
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
                    wScan: unsafe { MapVirtualKeyW(u32::from(key.0), MAPVK_VK_TO_VSC) } as u16,
                    dwFlags: direction | reach,
                    time: 0,
                    dwExtraInfo: mark,
                },
            },
        }
    }

    const fn unicode_input(unit: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0),
                    wScan: unit,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: UserGuard::AGENT_INPUT_MARK,
                },
            },
        }
    }

    fn send(events: &[INPUT]) -> Result<()> {
        let accepted = unsafe { SendInput(events, size_of::<INPUT>() as i32) };
        UserGuard::note_agent_input();
        ensure!(
            accepted as usize == events.len(),
            "Windows blocked the input; the lock screen or a UAC prompt may be showing"
        );
        Ok(())
    }
}

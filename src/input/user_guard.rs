use std::process;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::atomic::{AtomicU32, AtomicU64};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetLastInputInfo, LASTINPUTINFO, MAPVK_VK_TO_CHAR, MapVirtualKeyW,
    VIRTUAL_KEY, VK_CONTROL, VK_ESCAPE, VK_F1, VK_F24, VK_LBUTTON, VK_LCONTROL, VK_LMENU,
    VK_LSHIFT, VK_LWIN, VK_MBUTTON, VK_MENU, VK_RBUTTON, VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN,
    VK_SHIFT, VK_XBUTTON1, VK_XBUTTON2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetCursorPos, GetForegroundWindow, HC_ACTION, HOOKPROC, KBDLLHOOKSTRUCT,
    LLKHF_INJECTED, LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE, PeekMessageW, WH_KEYBOARD_LL,
    WH_MOUSE_LL, WINDOWS_HOOK_ID, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN,
    WM_MBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_XBUTTONDOWN,
    WM_XBUTTONUP,
};

use super::block_switch::BlockSwitch;
use super::constants::KEYS_THAT_LEAVE_TYPING_PLACE;
use super::hook_thread::HookThread;
use super::models::{GuardState, Hand, Interference};
use crate::pointer::AgentPointer;
use crate::window::{WindowFinder, WindowId, WindowInfo};

static STATE: GuardState = GuardState::new();
static HOTKEY_HOOK: [(WINDOWS_HOOK_ID, HOOKPROC); 1] =
    [(WH_KEYBOARD_LL, Some(UserGuard::on_keyboard))];
static ACT_HOOKS: [(WINDOWS_HOOK_ID, HOOKPROC); 2] = [
    (WH_KEYBOARD_LL, Some(UserGuard::on_keyboard)),
    (WH_MOUSE_LL, Some(UserGuard::on_mouse)),
];

pub struct UserGuard;

pub struct ActWatch {
    _hooks: HookThread,
}

pub struct PointerReservation;

pub struct PointerTravel;

impl UserGuard {
    pub const AGENT_INPUT_MARK: usize = 0x5743_4D43;
    pub const AGENT_KEY_FOR_APP_ONLY_MARK: usize = 0x5743_4D44;
    pub const AGENT_KEY_FOR_OTHER_HOOKS_ONLY_MARK: usize = 0x5743_4D45;
    const AGENT_MARKS: [usize; 3] = [
        Self::AGENT_INPUT_MARK,
        Self::AGENT_KEY_FOR_APP_ONLY_MARK,
        Self::AGENT_KEY_FOR_OTHER_HOOKS_ONLY_MARK,
    ];
    const BITS_OF_MARK: u32 = 32;
    const NO_WAY_TO_CANCEL: &'static str = "the user could not cancel with Esc";
    const IDLE_AFTER_MOUSE_MS: u64 = 500;
    const IDLE_AFTER_KEYS_MS: u64 = 1000;
    const JITTER_PIXELS: i32 = 5;
    const TRAVEL_MEMORY_MS: u64 = 400;
    const CLOCK_TOLERANCE_MS: u64 = 60;
    const TIME_TO_READ_KEYS_MS: u64 = 80;
    const NAP_BETWEEN_HOOK_CALLS: Duration = Duration::from_millis(1);
    const LEFT_BUTTON: u32 = 1;
    const RIGHT_BUTTON: u32 = 2;
    const MIDDLE_BUTTON: u32 = 4;
    const EXTRA_BUTTONS: u32 = 8;
    const ANY_BUTTON: u32 = 15;
    const CONTROL: u32 = 1;
    const ALT: u32 = 2;
    const SHIFT: u32 = 4;
    const WINDOWS: u32 = 8;
    const COMMAND_MODIFIERS: u32 = Self::CONTROL | Self::ALT | Self::WINDOWS;
    const MOUSE_KEYS: [VIRTUAL_KEY; 5] =
        [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2];
    const MODIFIER_KEYS: [VIRTUAL_KEY; 5] = [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN];
    const COMMAND_KEYS: [VIRTUAL_KEY; 4] = [VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN];
    const TIME_FOR_LATE_ANSWERS_MS: u64 = 60;
    const LET_THROUGH: LRESULT = LRESULT(0);
    const HOLD_BACK: LRESULT = LRESULT(1);

    pub fn listen_for_hotkey() -> Result<HookThread> {
        BlockSwitch::prepare()?;
        HookThread::start(&HOTKEY_HOOK).context(Self::NO_WAY_TO_CANCEL)
    }

    pub fn sign_for_this_process(mark: usize) -> usize {
        mark | (process::id() as usize) << Self::BITS_OF_MARK
    }

    pub fn begin_act() -> Result<ActWatch> {
        BlockSwitch::prepare()?;
        STATE.is_cancelled.store(false, SeqCst);
        STATE.has_taken_hands.store(false, SeqCst);
        STATE.window_left_in_front.store(0, SeqCst);
        STATE.is_pointer_reserved.store(false, SeqCst);
        STATE.is_pointer_travelling.store(false, SeqCst);
        STATE.has_user_moved.store(false, SeqCst);
        STATE.has_user_clicked.store(false, SeqCst);
        STATE.has_user_typed.store(false, SeqCst);
        STATE.has_user_left_typing_place.store(false, SeqCst);
        STATE.held_back_agent_keys.store(0, SeqCst);
        let watch = ActWatch {
            _hooks: HookThread::start(&ACT_HOOKS).context(Self::NO_WAY_TO_CANCEL)?,
        };
        STATE.is_acting.store(true, SeqCst);
        Self::learn_what_user_did_before();
        Ok(watch)
    }

    pub fn is_cancelled() -> bool {
        STATE.is_cancelled.load(SeqCst)
    }

    pub fn has_user_acted_within(duration: Duration) -> bool {
        let last_action = [&STATE.last_user_click_ms, &STATE.last_user_key_ms]
            .map(|moment| moment.load(SeqCst))
            .into_iter()
            .max()
            .unwrap_or_default();
        u128::from(Self::now_ms().saturating_sub(last_action)) < duration.as_millis()
    }

    pub fn is_out_of_the_way(hand: Hand) -> bool {
        let now = Self::now_ms();
        let is_idle = |last_input: &AtomicU64, needed_ms: u64| {
            now.saturating_sub(last_input.load(SeqCst)) >= needed_ms
        };
        is_idle(&STATE.last_user_key_ms, Self::IDLE_AFTER_KEYS_MS)
            && is_idle(&STATE.last_user_click_ms, Self::IDLE_AFTER_MOUSE_MS)
            && (hand == Hand::Keyboard
                || is_idle(&STATE.last_user_move_ms, Self::IDLE_AFTER_MOUSE_MS))
            && !Self::is_really_holding(&STATE.user_buttons, &Self::MOUSE_KEYS)
            && !Self::is_really_holding(&STATE.user_modifiers, &Self::MODIFIER_KEYS)
    }

    pub fn take_interference(hand: Hand) -> Interference {
        Interference {
            has_moved_pointer: hand == Hand::Mouse && STATE.has_user_moved.swap(false, SeqCst),
            has_clicked: STATE.has_user_clicked.swap(false, SeqCst),
            has_typed: STATE.has_user_typed.swap(false, SeqCst),
            has_left_typing_place: STATE.has_user_left_typing_place.swap(false, SeqCst),
        }
    }

    pub fn take_held_back_agent_keys() -> usize {
        STATE.held_back_agent_keys.swap(0, SeqCst)
    }

    pub fn is_agent_in_control() -> bool {
        STATE.has_taken_hands.load(SeqCst)
    }

    pub fn take_hands() {
        STATE.has_taken_hands.store(true, SeqCst);
        Self::store_front_window();
        AgentPointer::show();
    }

    pub fn remember_front_window() {
        if Self::is_agent_in_control() && !Self::has_user_reached_an_app() {
            Self::store_front_window();
        }
    }

    pub fn window_user_switched_to() -> Option<WindowInfo> {
        Self::is_user_elsewhere()
            .then(WindowFinder::active)
            .flatten()
    }

    pub fn has_user_just_left() -> bool {
        Self::is_agent_in_control() && Self::has_user_reached_an_app() && Self::is_user_elsewhere()
    }

    pub fn reserve_pointer() -> PointerReservation {
        STATE.is_pointer_reserved.store(true, SeqCst);
        PointerReservation
    }

    pub fn begin_pointer_travel() -> PointerTravel {
        STATE.is_pointer_travelling.store(true, SeqCst);
        PointerTravel
    }

    pub fn note_agent_button(is_held: bool) {
        STATE.is_agent_holding_button.store(is_held, SeqCst);
    }

    pub fn is_agent_holding_button() -> bool {
        STATE.is_agent_holding_button.load(SeqCst)
    }

    pub fn note_keys_agent_lets_go_soon(count: usize) {
        STATE.keys_agent_lets_go_soon.store(count, SeqCst);
    }

    pub fn note_agent_input() {
        STATE.last_agent_input_ms.store(Self::now_ms(), SeqCst);
    }

    fn learn_what_user_did_before() {
        let mut last_input = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        let is_known = unsafe { GetLastInputInfo(&mut last_input) }.as_bool();
        let now = Self::now_ms();
        let age = u64::from((now as u32).wrapping_sub(last_input.dwTime));
        let happened_at = now.saturating_sub(age);
        let agents_last = STATE.last_agent_input_ms.load(SeqCst) + Self::CLOCK_TOLERANCE_MS;
        if is_known && happened_at > agents_last {
            STATE.last_user_click_ms.fetch_max(happened_at, SeqCst);
        }
        if !Self::is_agent_holding_button() && Self::is_any_down(&Self::MOUSE_KEYS) {
            STATE.user_buttons.store(Self::ANY_BUTTON, SeqCst);
        }
    }

    pub fn has_user_reached_an_app() -> bool {
        STATE.has_user_clicked.load(SeqCst) || STATE.has_user_typed.load(SeqCst)
    }

    pub fn is_user_elsewhere() -> bool {
        !Self::is_agents_app_in_front() || Self::is_sister_window_in_front()
    }

    fn is_agents_app_in_front() -> bool {
        let [front, left_there] = Self::windows_in_front_now_and_before();
        STATE.window_left_in_front.load(SeqCst) == 0
            || front == left_there
            || WindowFinder::belong_to_same_process(front, left_there)
    }

    fn is_sister_window_in_front() -> bool {
        let [front, left_there] = Self::windows_in_front_now_and_before();
        front != left_there
            && [front, left_there]
                .into_iter()
                .all(WindowFinder::is_open_main_window)
    }

    fn windows_in_front_now_and_before() -> [WindowId; 2] {
        [
            Self::front_window(),
            STATE.window_left_in_front.load(SeqCst),
        ]
        .map(|handle| WindowId::from(HWND(handle as *mut _)))
    }

    fn is_really_holding(claimed: &AtomicU32, keys: &[VIRTUAL_KEY]) -> bool {
        if claimed.load(SeqCst) == 0 {
            return false;
        }
        let is_down = Self::is_any_down(keys);
        if !is_down {
            claimed.store(0, SeqCst);
        }
        is_down
    }

    fn is_any_down(keys: &[VIRTUAL_KEY]) -> bool {
        keys.iter()
            .any(|key| unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0)
    }

    unsafe extern "system" fn on_mouse(code: i32, message: WPARAM, details: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            let event = unsafe { &*(details.0 as *const MSLLHOOKSTRUCT) };
            if !Self::is_from_agent(event.dwExtraInfo)
                && Self::must_hold_back_mouse(event, message.0 as u32)
            {
                return LRESULT(1);
            }
        }
        unsafe { CallNextHookEx(None, code, message, details) }
    }

    unsafe extern "system" fn on_keyboard(code: i32, message: WPARAM, details: LPARAM) -> LRESULT {
        let ask_next_hook = || unsafe { CallNextHookEx(None, code, message, details) };
        if code != HC_ACTION as i32 {
            return ask_next_hook();
        }
        let event = unsafe { &*(details.0 as *const KBDLLHOOKSTRUCT) };
        let is_press = matches!(message.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        let Some(mark) = Self::agent_mark_in(event.dwExtraInfo) else {
            let must_hold_back =
                Self::answers_agents_key(event) || Self::must_hold_back_key(event, is_press);
            return if must_hold_back {
                Self::HOLD_BACK
            } else {
                Self::ask_about_key(false, ask_next_hook)
            };
        };
        let is_from_another_process = event.dwExtraInfo != Self::sign_for_this_process(mark);
        let is_judged_already = STATE.is_asking_about_agents_key.load(SeqCst);
        if is_from_another_process || is_judged_already {
            return ask_next_hook();
        }
        let key = VIRTUAL_KEY(event.vkCode as u16);
        match mark {
            Self::AGENT_KEY_FOR_OTHER_HOOKS_ONLY_MARK => {
                Self::ask_about_key(true, ask_next_hook);
                Self::HOLD_BACK
            }
            Self::AGENT_KEY_FOR_APP_ONLY_MARK => {
                if Self::is_only_modifier_held(key) {
                    Self::ask_about_key(true, ask_next_hook);
                }
                Self::LET_THROUGH
            }
            _ => Self::judge_agents_key(key, is_press, ask_next_hook),
        }
    }

    fn judge_agents_key(
        key: VIRTUAL_KEY,
        is_press: bool,
        ask_next_hook: impl Fn() -> LRESULT,
    ) -> LRESULT {
        if is_press && Self::must_hold_back_agent_key() {
            return Self::HOLD_BACK;
        }
        let answer = Self::ask_about_key(true, ask_next_hook);
        let has_user_stepped_in_meanwhile = is_press && Self::must_hold_back_agent_key();
        if has_user_stepped_in_meanwhile {
            return Self::HOLD_BACK;
        }
        let is_taken = answer.0 != 0;
        let is_typing = Self::types_a_character(key);
        let has_input_method_answered = STATE.has_input_method_answered.load(SeqCst);
        if is_taken && is_typing {
            STATE.has_met_input_method.store(true, SeqCst);
            if !has_input_method_answered {
                STATE
                    .late_answers_until_ms
                    .store(Self::now_ms() + Self::TIME_FOR_LATE_ANSWERS_MS, SeqCst);
            }
        }
        if is_typing || has_input_method_answered {
            Self::LET_THROUGH
        } else {
            answer
        }
    }

    fn ask_about_key(is_from_agent: bool, ask_next_hook: impl Fn() -> LRESULT) -> LRESULT {
        if is_from_agent {
            STATE.has_input_method_answered.store(false, SeqCst);
        }
        let was_asking = STATE.is_asking_about_agents_key.swap(is_from_agent, SeqCst);
        let answer = ask_next_hook();
        STATE.is_asking_about_agents_key.store(was_asking, SeqCst);
        answer
    }

    fn answers_agents_key(event: &KBDLLHOOKSTRUCT) -> bool {
        if Self::is_from_keyboard(event) {
            return false;
        }
        let is_answer = STATE.is_asking_about_agents_key.load(SeqCst);
        if is_answer {
            STATE.has_input_method_answered.store(true, SeqCst);
        }
        is_answer || Self::now_ms() < STATE.late_answers_until_ms.load(SeqCst)
    }

    pub fn has_met_input_method() -> bool {
        STATE.has_met_input_method.load(SeqCst)
    }

    pub fn is_from_agent(signature: usize) -> bool {
        Self::agent_mark_in(signature).is_some()
    }

    fn agent_mark_in(signature: usize) -> Option<usize> {
        Self::AGENT_MARKS
            .into_iter()
            .find(|&mark| signature & u32::MAX as usize == mark)
    }

    fn types_a_character(key: VIRTUAL_KEY) -> bool {
        let character = unsafe { MapVirtualKeyW(u32::from(key.0), MAPVK_VK_TO_CHAR) };
        character >= u32::from(b' ') && !Self::is_any_down(&Self::COMMAND_KEYS)
    }

    fn is_only_modifier_held(key: VIRTUAL_KEY) -> bool {
        let modifier = Self::modifier_of(key);
        let is_other_modifier_held = Self::MODIFIER_KEYS
            .into_iter()
            .filter(|&other| Self::modifier_of(other) != modifier)
            .any(|other| Self::is_any_down(&[other]));
        modifier != 0 && !is_other_modifier_held
    }

    const fn modifier_of(key: VIRTUAL_KEY) -> u32 {
        match key {
            VK_CONTROL | VK_LCONTROL | VK_RCONTROL => Self::CONTROL,
            VK_MENU | VK_LMENU | VK_RMENU => Self::ALT,
            VK_SHIFT | VK_LSHIFT | VK_RSHIFT => Self::SHIFT,
            VK_LWIN | VK_RWIN => Self::WINDOWS,
            _ => 0,
        }
    }

    fn must_hold_back_mouse(event: &MSLLHOOKSTRUCT, message: u32) -> bool {
        let is_travelling = STATE.is_pointer_travelling.load(SeqCst);
        let is_reserved = is_travelling
            || STATE.is_pointer_reserved.load(SeqCst)
            || STATE.is_agent_holding_button.load(SeqCst);
        let is_noticed = is_travelling || !is_reserved;
        if message == WM_MOUSEMOVE {
            let is_physical = event.flags & LLMHF_INJECTED == 0;
            if is_physical && is_noticed {
                Self::note_travel(event.pt);
            }
            return is_physical && is_reserved;
        }
        let (button, is_press) = match message {
            WM_LBUTTONDOWN => (Self::LEFT_BUTTON, true),
            WM_LBUTTONUP => (Self::LEFT_BUTTON, false),
            WM_RBUTTONDOWN => (Self::RIGHT_BUTTON, true),
            WM_RBUTTONUP => (Self::RIGHT_BUTTON, false),
            WM_MBUTTONDOWN => (Self::MIDDLE_BUTTON, true),
            WM_MBUTTONUP => (Self::MIDDLE_BUTTON, false),
            WM_XBUTTONDOWN => (Self::EXTRA_BUTTONS, true),
            WM_XBUTTONUP => (Self::EXTRA_BUTTONS, false),
            _ => {
                if is_noticed {
                    STATE.last_user_move_ms.store(Self::now_ms(), SeqCst);
                }
                return is_reserved;
            }
        };
        if !is_press && STATE.held_back_buttons.load(SeqCst) & button != 0 {
            STATE.held_back_buttons.fetch_and(!button, SeqCst);
            return true;
        }
        if is_press && is_reserved {
            STATE.held_back_buttons.fetch_or(button, SeqCst);
            if is_travelling {
                STATE.last_user_click_ms.store(Self::now_ms(), SeqCst);
            }
            return true;
        }
        if is_press {
            STATE.user_buttons.fetch_or(button, SeqCst);
            STATE.has_user_clicked.store(true, SeqCst);
            Self::let_agent_finish_its_keys(true);
        } else {
            STATE.user_buttons.fetch_and(!button, SeqCst);
        }
        STATE.last_user_click_ms.store(Self::now_ms(), SeqCst);
        false
    }

    fn let_agent_finish_its_keys(may_focus_move: bool) {
        let deadline = Self::now_ms() + Self::TIME_TO_READ_KEYS_MS;
        while Self::now_ms() < deadline {
            let since_last_key =
                Self::now_ms().saturating_sub(STATE.last_agent_key_ms.load(SeqCst));
            let has_app_read_keys = since_last_key >= Self::TIME_TO_READ_KEYS_MS;
            let has_agent_let_go = STATE.keys_agent_lets_go_soon.load(SeqCst) == 0;
            if has_agent_let_go && (has_app_read_keys || !may_focus_move) {
                return;
            }
            Self::let_other_hook_calls_through();
            thread::sleep(Self::NAP_BETWEEN_HOOK_CALLS);
        }
    }

    fn let_other_hook_calls_through() {
        let mut message = MSG::default();
        unsafe {
            let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        }
    }

    fn must_hold_back_agent_key() -> bool {
        let may_focus_have_moved =
            STATE.has_user_clicked.load(SeqCst) || STATE.has_user_left_typing_place.load(SeqCst);
        if may_focus_have_moved {
            STATE.held_back_agent_keys.fetch_add(1, SeqCst);
        } else {
            STATE.last_agent_key_ms.store(Self::now_ms(), SeqCst);
        }
        may_focus_have_moved
    }

    fn must_hold_back_key(event: &KBDLLHOOKSTRUCT, is_press: bool) -> bool {
        let key = VIRTUAL_KEY(event.vkCode as u16);
        if key == VK_ESCAPE {
            return Self::must_hold_back_escape(is_press);
        }
        let modifier = Self::modifier_of(key);
        if is_press {
            STATE.user_modifiers.fetch_or(modifier, SeqCst);
        } else {
            STATE.user_modifiers.fetch_and(!modifier, SeqCst);
        }
        if is_press && Self::is_from_keyboard(event) {
            STATE.last_user_key_ms.store(Self::now_ms(), SeqCst);
            STATE.has_user_typed.store(true, SeqCst);
            let may_move_focus = Self::leaves_typing_place(key, modifier);
            if may_move_focus {
                STATE.has_user_left_typing_place.store(true, SeqCst);
            }
            Self::let_agent_finish_its_keys(may_move_focus);
        }
        false
    }

    fn is_from_keyboard(event: &KBDLLHOOKSTRUCT) -> bool {
        !event.flags.contains(LLKHF_INJECTED)
    }

    fn leaves_typing_place(key: VIRTUAL_KEY, modifier: u32) -> bool {
        let opens_menu_bar = modifier == Self::ALT;
        let is_command =
            modifier == 0 && STATE.user_modifiers.load(SeqCst) & Self::COMMAND_MODIFIERS != 0;
        let is_function_key = (VK_F1.0..=VK_F24.0).contains(&key.0);
        opens_menu_bar
            || is_command
            || is_function_key
            || KEYS_THAT_LEAVE_TYPING_PLACE.contains(&key)
    }

    fn must_hold_back_escape(is_press: bool) -> bool {
        if !is_press {
            return STATE.is_escape_held_back.swap(false, SeqCst);
        }
        if STATE.is_escape_held_back.load(SeqCst) {
            return true;
        }
        let modifiers = STATE.user_modifiers.load(SeqCst);
        let is_acting = STATE.is_acting.load(SeqCst);
        if modifiers == Self::CONTROL | Self::ALT {
            BlockSwitch::flip();
            STATE.is_cancelled.store(is_acting, SeqCst);
            STATE.is_escape_held_back.store(true, SeqCst);
            return true;
        }
        let is_meant_for_agent =
            is_acting && STATE.has_taken_hands.load(SeqCst) && Self::is_agents_app_in_front();
        if !is_meant_for_agent {
            return false;
        }
        STATE.is_cancelled.store(true, SeqCst);
        let is_plain_escape = modifiers == 0;
        STATE.is_escape_held_back.store(is_plain_escape, SeqCst);
        is_plain_escape
    }

    fn note_travel(next_position: POINT) {
        let mut current_position = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut current_position);
        }
        let now = Self::now_ms();
        let last_travel = STATE.last_user_travel_ms.swap(now, SeqCst);
        if now.saturating_sub(last_travel) > Self::TRAVEL_MEMORY_MS {
            STATE.user_travel.store(0, SeqCst);
        }
        let distance = (next_position.x - current_position.x).abs()
            + (next_position.y - current_position.y).abs();
        STATE.has_user_moved.store(true, SeqCst);
        if STATE.user_travel.fetch_add(distance, SeqCst) + distance >= Self::JITTER_PIXELS {
            STATE.last_user_move_ms.store(now, SeqCst);
        }
    }

    fn store_front_window() {
        let front = Self::front_window();
        if front != 0 {
            STATE.window_left_in_front.store(front, SeqCst);
        }
    }

    fn front_window() -> isize {
        unsafe { GetForegroundWindow() }.0 as isize
    }

    fn now_ms() -> u64 {
        unsafe { GetTickCount64() }
    }
}

impl Drop for ActWatch {
    fn drop(&mut self) {
        STATE.is_acting.store(false, SeqCst);
        STATE.has_taken_hands.store(false, SeqCst);
        STATE.is_pointer_reserved.store(false, SeqCst);
        STATE.is_pointer_travelling.store(false, SeqCst);
        AgentPointer::hide();
    }
}

impl Drop for PointerReservation {
    fn drop(&mut self) {
        STATE.is_pointer_reserved.store(false, SeqCst);
    }
}

impl Drop for PointerTravel {
    fn drop(&mut self) {
        STATE.is_pointer_travelling.store(false, SeqCst);
    }
}

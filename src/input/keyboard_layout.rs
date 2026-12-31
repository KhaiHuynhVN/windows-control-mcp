use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::Ime::{IME_CMODE_NATIVE, ImmGetDefaultIMEWnd};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, GetKeyboardLayout, HKL, MAPVK_VK_TO_VSC, MapVirtualKeyExW, ToUnicodeEx,
    VIRTUAL_KEY, VK_CAPITAL, VK_CONTROL, VK_MENU, VK_RETURN, VK_SHIFT, VK_SPACE, VK_TAB,
    VkKeyScanExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId,
    SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_IME_CONTROL,
};

use super::models::{KeyChord, KeyReach, Keystrokes, Tap};
use super::telex::Telex;

pub struct KeyboardLayout {
    handle: HKL,
    is_caps_lock_on: bool,
    does_input_method_compose: bool,
}

impl KeyboardLayout {
    const SHIFT: u8 = 1;
    const SHIFT_STATES: [(u8, VIRTUAL_KEY); 3] =
        [(Self::SHIFT, VK_SHIFT), (2, VK_CONTROL), (4, VK_MENU)];
    const IS_DOWN: u8 = 0x80;
    const IS_ON: u8 = 1;
    const LEAVE_DEAD_KEYS_ALONE: u32 = 4;
    const IS_INPUT_METHOD_OPEN: usize = 5;
    const MODE_OF_INPUT_METHOD: usize = 1;
    const PATIENCE_WITH_INPUT_METHOD_MS: u32 = 100;

    pub fn in_use() -> Self {
        let window = Self::window_with_focus();
        Self {
            handle: Self::handle_in(window),
            is_caps_lock_on: unsafe { GetKeyState(i32::from(VK_CAPITAL.0)) } & 1 != 0,
            does_input_method_compose: Self::does_input_method_compose_in(window),
        }
    }

    pub fn scan_code_in_use(key: VIRTUAL_KEY) -> u16 {
        Self::scan_code(key, Self::handle_in(Self::window_with_focus()))
    }

    pub fn chord_in_use_for(character: char) -> Option<KeyChord> {
        let unit = Self::single_unit(character)?;
        Self::scan(unit, Self::handle_in(Self::window_with_focus()))
            .map(|(key, shift_state)| Self::chord(key, shift_state))
            .or_else(|| Self::chord_on_latin_keyboard(character))
    }

    pub fn scan_code_of(&self, key: VIRTUAL_KEY) -> u16 {
        Self::scan_code(key, self.handle)
    }

    pub fn keystrokes_for(&self, character: char) -> Keystrokes {
        let taps_with = |chords: Vec<KeyChord>, reach: KeyReach| {
            chords
                .into_iter()
                .map(|chord| Tap { chord, reach })
                .collect()
        };
        let would_be_composed = self.does_input_method_compose && !character.is_whitespace();
        let real_chords = self.chords_for(character).filter(|_| !would_be_composed);
        if let Some(chords) = real_chords {
            return Keystrokes {
                taps: taps_with(chords, KeyReach::Everything),
                character_sent_directly: None,
            };
        }
        let chords_shown = Telex::keys_for(character)
            .and_then(|keys| {
                keys.into_iter()
                    .map(|key| self.chords_for(key))
                    .collect::<Option<Vec<_>>>()
            })
            .unwrap_or_default();
        Keystrokes {
            taps: taps_with(chords_shown.concat(), KeyReach::OtherHooksOnly),
            character_sent_directly: Some(character),
        }
    }

    pub fn chords_for(&self, character: char) -> Option<Vec<KeyChord>> {
        let plain = |key| KeyChord {
            modifiers: Vec::new(),
            key,
        };
        match character {
            '\n' => return Some(vec![plain(VK_RETURN)]),
            '\t' => return Some(vec![plain(VK_TAB)]),
            _ => {}
        }
        let unit = Self::single_unit(character)?;
        let (key, shift_state) = Self::scan(unit, self.handle)?;
        [shift_state, shift_state ^ Self::SHIFT]
            .into_iter()
            .find_map(|shift_state| {
                let (typed, waits_for_next_key) = self.outcome_of(key, shift_state)?;
                let chord = Self::chord(key, shift_state);
                (typed == unit).then(|| {
                    if waits_for_next_key {
                        vec![chord, plain(VK_SPACE)]
                    } else {
                        vec![chord]
                    }
                })
            })
    }

    fn outcome_of(&self, key: VIRTUAL_KEY, shift_state: u8) -> Option<(u16, bool)> {
        let mut keyboard = [0u8; 256];
        Self::keys_held_in(shift_state)
            .for_each(|held| keyboard[usize::from(held.0)] = Self::IS_DOWN);
        if self.is_caps_lock_on {
            keyboard[usize::from(VK_CAPITAL.0)] = Self::IS_ON;
        }
        let mut typed = [0u16; 4];
        let count = unsafe {
            ToUnicodeEx(
                u32::from(key.0),
                u32::from(self.scan_code_of(key)),
                &keyboard,
                &mut typed,
                Self::LEAVE_DEAD_KEYS_ALONE,
                Some(self.handle),
            )
        };
        let is_dead_key = count < 0;
        (is_dead_key || count == 1).then_some((typed[0], is_dead_key))
    }

    fn scan(unit: u16, handle: HKL) -> Option<(VIRTUAL_KEY, u8)> {
        let result = unsafe { VkKeyScanExW(unit, handle) };
        let [code, shift_state] = result.to_le_bytes();
        (result != -1).then_some((VIRTUAL_KEY(u16::from(code)), shift_state))
    }

    fn chord(key: VIRTUAL_KEY, shift_state: u8) -> KeyChord {
        KeyChord {
            modifiers: Self::keys_held_in(shift_state).collect(),
            key,
        }
    }

    fn chord_on_latin_keyboard(character: char) -> Option<KeyChord> {
        character
            .is_ascii_alphanumeric()
            .then(|| character.to_ascii_uppercase())
            .and_then(Self::single_unit)
            .map(|unit| Self::chord(VIRTUAL_KEY(unit), 0))
    }

    fn keys_held_in(shift_state: u8) -> impl Iterator<Item = VIRTUAL_KEY> {
        Self::SHIFT_STATES
            .into_iter()
            .filter(move |(bit, _)| shift_state & bit != 0)
            .map(|(_, key)| key)
    }

    fn single_unit(character: char) -> Option<u16> {
        u16::try_from(u32::from(character)).ok()
    }

    fn scan_code(key: VIRTUAL_KEY, handle: HKL) -> u16 {
        let code = unsafe { MapVirtualKeyExW(u32::from(key.0), MAPVK_VK_TO_VSC, Some(handle)) };
        code as u16
    }

    fn handle_in(window: HWND) -> HKL {
        unsafe { GetKeyboardLayout(GetWindowThreadProcessId(window, None)) }
    }

    fn window_with_focus() -> HWND {
        let mut thread = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        let is_known = unsafe { GetGUIThreadInfo(0, &mut thread) }.is_ok();
        if is_known && !thread.hwndFocus.is_invalid() {
            thread.hwndFocus
        } else {
            unsafe { GetForegroundWindow() }
        }
    }

    fn does_input_method_compose_in(window: HWND) -> bool {
        let input_method = unsafe { ImmGetDefaultIMEWnd(window) };
        if input_method.is_invalid() {
            return false;
        }
        let ask = |question: usize| {
            let mut answer = 0usize;
            let is_answered = unsafe {
                SendMessageTimeoutW(
                    input_method,
                    WM_IME_CONTROL,
                    WPARAM(question),
                    LPARAM(0),
                    SMTO_ABORTIFHUNG,
                    Self::PATIENCE_WITH_INPUT_METHOD_MS,
                    Some(&mut answer),
                )
            };
            if is_answered.0 == 0 { 0 } else { answer }
        };
        ask(Self::IS_INPUT_METHOD_OPEN) != 0
            && ask(Self::MODE_OF_INPUT_METHOD) & IME_CMODE_NATIVE.0 as usize != 0
    }
}

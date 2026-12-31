use std::f64::consts::TAU;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU32, AtomicU64, AtomicUsize};
use std::time::{Duration, Instant};

use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};
use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_ESCAPE};

use super::constants::{ALT_KEYS, CONTROL_KEYS, KEYS_THAT_SWITCH_WINDOWS_WITH_ALT, WINDOWS_KEYS};
use super::key_place::KeyPlace;
use crate::geometry::{Point, Route};

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    #[default]
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

#[derive(Clone, Copy, Debug)]
pub struct FinishedClick {
    pub point: Point,
    pub count: u32,
    pub finished_at: Instant,
}

pub trait Motion {
    fn route(&self) -> &Route;
    fn duration(&self) -> Duration;
    fn distance_at(&self, elapsed: Duration) -> f64;
    fn place_at(&self, elapsed: Duration) -> Point;
}

pub struct PushStyle {
    pub length: [f64; 2],
    pub seconds: [f64; 2],
    pub stray_per_length: [f64; 2],
    pub farthest_stray: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Stroke {
    pub along: f64,
    pub aside: f64,
    pub starts_at: f64,
    pub lasts: f64,
}

impl Stroke {
    pub fn ends_at(&self) -> f64 {
        self.starts_at + self.lasts
    }

    pub fn offset_at(&self, seconds: f64) -> [f64; 2] {
        let progress = ((seconds - self.starts_at) / self.lasts).clamp(0.0, 1.0);
        let done = progress.powi(3) * (10.0 + progress * (6.0 * progress - 15.0));
        [self.along * done, self.aside * done]
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Shake {
    pub weight: f64,
    pub hertz: f64,
    pub phase: f64,
    pub direction: f64,
}

impl Shake {
    pub fn swing_at(&self, seconds: f64) -> [f64; 2] {
        let swing = self.weight * (TAU * self.hertz * seconds + self.phase).sin();
        [swing * self.direction.cos(), swing * self.direction.sin()]
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyChord {
    pub modifiers: Vec<VIRTUAL_KEY>,
    pub key: VIRTUAL_KEY,
}

impl KeyChord {
    pub fn leaves_current_window(&self) -> bool {
        let holds_any_of = |keys: &[VIRTUAL_KEY]| {
            self.modifiers
                .iter()
                .any(|modifier| keys.contains(modifier))
        };
        WINDOWS_KEYS.contains(&self.key)
            || holds_any_of(&WINDOWS_KEYS)
            || (holds_any_of(&ALT_KEYS) && KEYS_THAT_SWITCH_WINDOWS_WITH_ALT.contains(&self.key))
            || (holds_any_of(&CONTROL_KEYS) && self.key == VK_ESCAPE)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyReach {
    Everything,
    OtherHooksOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeldKey {
    pub key: VIRTUAL_KEY,
    pub reach: KeyReach,
}

#[derive(Clone, Debug)]
pub struct Tap {
    pub chord: KeyChord,
    pub reach: KeyReach,
}

#[derive(Clone, Debug)]
pub struct Keystrokes {
    pub taps: Vec<Tap>,
    pub character_sent_directly: Option<char>,
}

#[derive(Clone, Copy, Debug)]
pub struct PressedFinger {
    pub key: HeldKey,
    pub place: KeyPlace,
    pub pressed_at: f64,
    pub lifts_at: f64,
}

#[derive(Clone, Copy, Debug)]
pub enum TypingDeed {
    Press(HeldKey),
    Release(HeldKey),
    Send(char),
}

#[derive(Clone, Copy, Debug)]
pub struct TypingMoment {
    pub at: f64,
    pub deed: TypingDeed,
    pub ends_character: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hand {
    Mouse,
    Keyboard,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Interference {
    pub has_moved_pointer: bool,
    pub has_clicked: bool,
    pub has_typed: bool,
    pub has_left_typing_place: bool,
}

impl Interference {
    pub const fn together_with(self, other: Self) -> Self {
        Self {
            has_moved_pointer: self.has_moved_pointer || other.has_moved_pointer,
            has_clicked: self.has_clicked || other.has_clicked,
            has_typed: self.has_typed || other.has_typed,
            has_left_typing_place: self.has_left_typing_place || other.has_left_typing_place,
        }
    }
}

pub struct GuardState {
    pub is_acting: AtomicBool,
    pub is_cancelled: AtomicBool,
    pub has_taken_hands: AtomicBool,
    pub window_left_in_front: AtomicIsize,
    pub is_pointer_reserved: AtomicBool,
    pub is_pointer_travelling: AtomicBool,
    pub is_agent_holding_button: AtomicBool,
    pub last_agent_input_ms: AtomicU64,
    pub last_agent_key_ms: AtomicU64,
    pub held_back_agent_keys: AtomicUsize,
    pub keys_agent_lets_go_soon: AtomicUsize,
    pub is_asking_about_agents_key: AtomicBool,
    pub has_input_method_answered: AtomicBool,
    pub has_met_input_method: AtomicBool,
    pub late_answers_until_ms: AtomicU64,
    pub is_escape_held_back: AtomicBool,
    pub held_back_buttons: AtomicU32,
    pub user_buttons: AtomicU32,
    pub user_modifiers: AtomicU32,
    pub user_travel: AtomicI32,
    pub last_user_travel_ms: AtomicU64,
    pub last_user_move_ms: AtomicU64,
    pub last_user_click_ms: AtomicU64,
    pub last_user_key_ms: AtomicU64,
    pub has_user_moved: AtomicBool,
    pub has_user_clicked: AtomicBool,
    pub has_user_typed: AtomicBool,
    pub has_user_left_typing_place: AtomicBool,
}

impl GuardState {
    pub const fn new() -> Self {
        Self {
            is_acting: AtomicBool::new(false),
            is_cancelled: AtomicBool::new(false),
            has_taken_hands: AtomicBool::new(false),
            window_left_in_front: AtomicIsize::new(0),
            is_pointer_reserved: AtomicBool::new(false),
            is_pointer_travelling: AtomicBool::new(false),
            is_agent_holding_button: AtomicBool::new(false),
            last_agent_input_ms: AtomicU64::new(0),
            last_agent_key_ms: AtomicU64::new(0),
            held_back_agent_keys: AtomicUsize::new(0),
            keys_agent_lets_go_soon: AtomicUsize::new(0),
            is_asking_about_agents_key: AtomicBool::new(false),
            has_input_method_answered: AtomicBool::new(false),
            has_met_input_method: AtomicBool::new(false),
            late_answers_until_ms: AtomicU64::new(0),
            is_escape_held_back: AtomicBool::new(false),
            held_back_buttons: AtomicU32::new(0),
            user_buttons: AtomicU32::new(0),
            user_modifiers: AtomicU32::new(0),
            user_travel: AtomicI32::new(0),
            last_user_travel_ms: AtomicU64::new(0),
            last_user_move_ms: AtomicU64::new(0),
            last_user_click_ms: AtomicU64::new(0),
            last_user_key_ms: AtomicU64::new(0),
            has_user_moved: AtomicBool::new(false),
            has_user_clicked: AtomicBool::new(false),
            has_user_typed: AtomicBool::new(false),
            has_user_left_typing_place: AtomicBool::new(false),
        }
    }
}

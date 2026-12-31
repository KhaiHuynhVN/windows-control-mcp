use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_LSHIFT, VK_RSHIFT, VK_SHIFT};

use super::chance::Chance;
use super::key_place::KeyPlace;
use super::keyboard_layout::KeyboardLayout;
use super::models::{HeldKey, PressedFinger, Tap, TypingDeed, TypingMoment};

pub struct TypingPlanner<'layout> {
    layout: &'layout KeyboardLayout,
    chance: Chance,
    tempo: f64,
    tempo_of_word: f64,
    keys_left_in_run: u32,
    moments: Vec<TypingMoment>,
    now: f64,
    last_press_at: f64,
    fingers: Vec<PressedFinger>,
    modifiers: Vec<HeldKey>,
    last_character: Option<char>,
    last_visible_character: Option<char>,
}

impl<'layout> TypingPlanner<'layout> {
    const TEMPO: [f64; 2] = [0.92, 1.25];
    const TEMPO_OF_WORD: [f64; 2] = [0.68, 1.4];
    const LETTERS_IN_RUN: [f64; 2] = [2.0, 6.5];
    const TEMPO_WITHIN_RUN: [f64; 2] = [0.7, 0.95];
    const TEMPO_BETWEEN_RUNS: [f64; 2] = [1.3, 2.3];
    const UNEVENNESS: f64 = 0.26;

    const SECONDS_BEFORE_FIRST_KEY: [f64; 2] = [0.0, 0.05];
    const SECONDS_TO_OTHER_HAND: f64 = 0.095;
    const SECONDS_TO_SAME_HAND: f64 = 0.105;
    const SECONDS_TO_SAME_FINGER: f64 = 0.145;
    const SECONDS_TO_SAME_KEY: f64 = 0.155;
    const SECONDS_PER_KEY_OF_DISTANCE: f64 = 0.007;
    const SECONDS_TO_TOP_ROW: [f64; 2] = [0.02, 0.08];
    const SECONDS_TO_FIND_MODIFIER: [f64; 2] = [0.03, 0.08];
    const SECONDS_WITHOUT_KEY: [f64; 2] = [0.12, 0.24];

    const SECONDS_OF_PRESS: [f64; 2] = [0.055, 0.12];
    const SECONDS_BETWEEN_PRESSES_OF_FINGER: [f64; 2] = [0.018, 0.04];
    const SHORTEST_PRESS: f64 = 0.03;
    const SHORTEST_GAP: f64 = 0.04;
    const SHORTEST_GAP_OF_FINGER: f64 = 0.078;
    const SECONDS_FROM_MODIFIER_TO_KEY: [f64; 2] = [0.045, 0.11];
    const SECONDS_FROM_KEY_TO_MODIFIER: [f64; 2] = [0.04, 0.1];
    const LARGEST_SHARE_OF_GAP: f64 = 0.45;

    const PAUSES_BEFORE_WORD: [(f64, [f64; 2]); 3] = [
        (0.58, [0.0, 0.09]),
        (0.28, [0.1, 0.32]),
        (0.14, [0.35, 1.0]),
    ];
    const PAUSES_AFTER: [(&'static str, [f64; 2]); 2] =
        [(".!?…", [0.35, 1.2]), (",;:", [0.12, 0.5])];
    const SECONDS_AFTER_LINE: [f64; 2] = [0.45, 1.4];
    const CHANCE_OF_HESITATION: f64 = 0.018;
    const SECONDS_OF_HESITATION: [f64; 2] = [0.18, 0.55];

    pub fn plan(text: &[char], layout: &'layout KeyboardLayout) -> Vec<TypingMoment> {
        let mut chance = Chance::new();
        let mut planner = Self {
            layout,
            tempo: chance.between(Self::TEMPO),
            tempo_of_word: chance.between(Self::TEMPO_OF_WORD),
            keys_left_in_run: 0,
            chance,
            moments: Vec::new(),
            now: 0.0,
            last_press_at: 0.0,
            fingers: Vec::new(),
            modifiers: Vec::new(),
            last_character: None,
            last_visible_character: None,
        };
        text.iter()
            .for_each(|&character| planner.type_character(character));
        planner.take_hands_off();
        planner
            .moments
            .sort_by(|one, other| one.at.total_cmp(&other.at));
        planner.moments
    }

    fn type_character(&mut self, character: char) {
        self.now += self.seconds_to_think_before(character);
        let keystrokes = self.layout.keystrokes_for(character);
        if keystrokes.taps.is_empty() {
            self.now += self.chance.between(Self::SECONDS_WITHOUT_KEY) * self.tempo;
        }
        let is_sent_directly = keystrokes.character_sent_directly.is_some();
        let tap_count = keystrokes.taps.len();
        keystrokes.taps.iter().enumerate().for_each(|(index, tap)| {
            self.press(tap, !is_sent_directly && index + 1 == tap_count);
        });
        if let Some(character) = keystrokes.character_sent_directly {
            self.add(self.now, TypingDeed::Send(character), true);
        }
        self.last_character = Some(character);
        if !character.is_whitespace() {
            self.last_visible_character = Some(character);
        }
    }

    fn press(&mut self, tap: &Tap, ends_character: bool) {
        let key = HeldKey {
            key: tap.chord.key,
            reach: tap.reach,
        };
        let place = KeyPlace::of(self.layout.scan_code_of(key.key));
        let wanted_modifiers = self.modifiers_for(tap, place);
        let needs_modifier = wanted_modifiers
            .iter()
            .any(|modifier| !self.modifiers.contains(modifier));
        let mut seconds = self.seconds_to_reach(key.key, place);
        if needs_modifier {
            seconds += self.chance.between(Self::SECONDS_TO_FIND_MODIFIER);
        }
        let earliest = self.earliest_press_with(place);
        let pressed_at = (self.now + seconds * self.tempo * self.tempo_of_word).max(earliest);
        self.lift_fingers_before(place, pressed_at);
        self.change_modifiers(wanted_modifiers, pressed_at);
        self.add(pressed_at, TypingDeed::Press(key), ends_character);
        let seconds_of_press = self.chance.between(Self::SECONDS_OF_PRESS) * self.tempo;
        self.fingers.push(PressedFinger {
            key,
            place,
            pressed_at,
            lifts_at: pressed_at + seconds_of_press,
        });
        self.now = pressed_at;
        self.last_press_at = pressed_at;
    }

    fn earliest_press_with(&self, place: KeyPlace) -> f64 {
        self.fingers
            .iter()
            .map(|finger| {
                finger.pressed_at
                    + if place.is_for_same_finger_as(finger.place) {
                        Self::SHORTEST_GAP_OF_FINGER
                    } else {
                        Self::SHORTEST_GAP
                    }
            })
            .fold(self.now, f64::max)
    }

    fn seconds_to_reach(&mut self, key: VIRTUAL_KEY, place: KeyPlace) -> f64 {
        let Some(&finger) = self.fingers.last() else {
            return self.chance.between(Self::SECONDS_BEFORE_FIRST_KEY);
        };
        let travel = place.distance_to(finger.place) * Self::SECONDS_PER_KEY_OF_DISTANCE;
        let usual = if finger.key.key == key {
            Self::SECONDS_TO_SAME_KEY
        } else if place.is_for_same_finger_as(finger.place) {
            Self::SECONDS_TO_SAME_FINGER + travel
        } else if place.is_for_same_hand_as(finger.place) {
            Self::SECONDS_TO_SAME_HAND + travel
        } else {
            Self::SECONDS_TO_OTHER_HAND
        };
        let extra = if place.is_in_top_row() {
            self.chance.between(Self::SECONDS_TO_TOP_ROW)
        } else {
            0.0
        };
        usual * self.tempo_of_run() * self.chance.around_one(Self::UNEVENNESS) + extra
    }

    fn tempo_of_run(&mut self) -> f64 {
        if self.keys_left_in_run > 0 {
            self.keys_left_in_run -= 1;
            return self.chance.between(Self::TEMPO_WITHIN_RUN);
        }
        self.keys_left_in_run = self.chance.between(Self::LETTERS_IN_RUN) as u32;
        self.chance.between(Self::TEMPO_BETWEEN_RUNS)
    }

    fn seconds_to_think_before(&mut self, next: char) -> f64 {
        let Some(last) = self.last_character else {
            return 0.0;
        };
        if next.is_whitespace() || !last.is_whitespace() {
            return if self.chance.happens(Self::CHANCE_OF_HESITATION) {
                self.chance.between(Self::SECONDS_OF_HESITATION)
            } else {
                0.0
            };
        }
        self.tempo_of_word = self.chance.between(Self::TEMPO_OF_WORD);
        self.keys_left_in_run = self.chance.between(Self::LETTERS_IN_RUN) as u32;
        let pause_after_sign = Self::PAUSES_AFTER
            .iter()
            .find(|(signs, _)| {
                self.last_visible_character
                    .is_some_and(|sign| signs.contains(sign))
            })
            .map(|&(_, seconds)| seconds);
        let seconds = if last == '\n' {
            Self::SECONDS_AFTER_LINE
        } else {
            pause_after_sign
                .or_else(|| self.chance.pick(&Self::PAUSES_BEFORE_WORD))
                .unwrap_or_default()
        };
        self.chance.between(seconds)
    }

    fn modifiers_for(&self, tap: &Tap, place: KeyPlace) -> Vec<HeldKey> {
        let shift_of_other_hand = if place.is_for_left_hand() {
            VK_RSHIFT
        } else {
            VK_LSHIFT
        };
        let shift_held_already = self
            .modifiers
            .iter()
            .find(|held| held.reach == tap.reach && [VK_LSHIFT, VK_RSHIFT].contains(&held.key))
            .map(|held| held.key);
        tap.chord
            .modifiers
            .iter()
            .map(|&modifier| HeldKey {
                key: if modifier == VK_SHIFT {
                    shift_held_already.unwrap_or(shift_of_other_hand)
                } else {
                    modifier
                },
                reach: tap.reach,
            })
            .collect()
    }

    fn change_modifiers(&mut self, wanted: Vec<HeldKey>, pressed_at: f64) {
        let longest = (pressed_at - self.last_press_at) * Self::LARGEST_SHARE_OF_GAP;
        let let_go_at = self.last_press_at
            + self
                .chance
                .between(Self::SECONDS_FROM_KEY_TO_MODIFIER)
                .min(longest);
        let held_from = pressed_at
            - self
                .chance
                .between(Self::SECONDS_FROM_MODIFIER_TO_KEY)
                .min(longest);
        let held_before = std::mem::replace(&mut self.modifiers, wanted.clone());
        held_before
            .iter()
            .rev()
            .filter(|held| !wanted.contains(held))
            .for_each(|&held| self.add(let_go_at, TypingDeed::Release(held), false));
        wanted
            .iter()
            .filter(|modifier| !held_before.contains(modifier))
            .for_each(|&modifier| self.add(held_from, TypingDeed::Press(modifier), false));
    }

    fn lift_fingers_before(&mut self, next_place: KeyPlace, pressed_at: f64) {
        let last_finger = self.fingers.len().saturating_sub(1);
        let latest = pressed_at - self.chance.between(Self::SECONDS_BETWEEN_PRESSES_OF_FINGER);
        let fingers = std::mem::take(&mut self.fingers);
        fingers.into_iter().enumerate().for_each(|(index, finger)| {
            let must_lift = index < last_finger || next_place.is_for_same_finger_as(finger.place);
            let may_stay_down = !must_lift && finger.lifts_at > pressed_at;
            if may_stay_down {
                self.fingers.push(finger);
                return;
            }
            let lifts_at = if must_lift {
                finger
                    .lifts_at
                    .min(latest)
                    .max(finger.pressed_at + Self::SHORTEST_PRESS)
            } else {
                finger.lifts_at
            };
            self.add(lifts_at, TypingDeed::Release(finger.key), false);
        });
    }

    fn take_hands_off(&mut self) {
        std::mem::take(&mut self.fingers)
            .into_iter()
            .for_each(|finger| {
                self.add(finger.lifts_at, TypingDeed::Release(finger.key), false);
            });
        let let_go_at =
            self.last_press_at + self.chance.between(Self::SECONDS_FROM_KEY_TO_MODIFIER);
        std::mem::take(&mut self.modifiers)
            .into_iter()
            .rev()
            .for_each(|held| self.add(let_go_at, TypingDeed::Release(held), false));
    }

    fn add(&mut self, at: f64, deed: TypingDeed, ends_character: bool) {
        self.moments.push(TypingMoment {
            at,
            deed,
            ends_character,
        });
    }
}

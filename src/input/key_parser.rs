use anyhow::{Context, Result, bail, ensure};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayout, VIRTUAL_KEY, VK_CONTROL, VK_MENU, VK_SHIFT, VkKeyScanExW,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use super::constants::NAMED_KEYS;
use super::models::KeyChord;

pub struct KeyParser;

impl KeyParser {
    const SEPARATOR: char = '+';
    const WORD_JOINER: char = '_';
    const SHIFT_STATES: [(u8, VIRTUAL_KEY); 3] = [(1, VK_SHIFT), (2, VK_CONTROL), (4, VK_MENU)];

    pub fn chords(text: &str) -> Result<Vec<KeyChord>> {
        let chords = text
            .split_whitespace()
            .map(Self::chord)
            .collect::<Result<Vec<_>>>()?;
        ensure!(!chords.is_empty(), "\"keys\" is empty");
        Ok(chords)
    }

    pub fn key_list(text: &str) -> Result<Vec<VIRTUAL_KEY>> {
        Ok(Self::chords(text)?
            .into_iter()
            .flat_map(|chord| [chord.modifiers, vec![chord.key]].concat())
            .collect())
    }

    pub fn chord_for_character(character: char) -> Result<KeyChord> {
        let mut units = [0u16; 2];
        let scan = match character.encode_utf16(&mut units) {
            [unit] => Self::scan(*unit),
            _ => None,
        };
        let (code, shift_state) = scan.with_context(|| {
            format!("the current keyboard layout has no key for '{character}'; use do=type instead")
        })?;
        Ok(KeyChord {
            modifiers: Self::SHIFT_STATES
                .iter()
                .filter(|(bit, _)| shift_state & bit != 0)
                .map(|&(_, key)| key)
                .collect(),
            key: VIRTUAL_KEY(u16::from(code)),
        })
    }

    fn chord(text: &str) -> Result<KeyChord> {
        let parts = Self::split(text);
        let (last, held) = parts.split_last().context("a key name is missing")?;
        let held_keys = held
            .iter()
            .map(|name| Self::key(name).map(|chord| chord.key))
            .collect::<Result<Vec<_>>>()?;
        let main = Self::key(last)?;
        let extra_modifiers = main
            .modifiers
            .iter()
            .copied()
            .filter(|modifier| !held_keys.contains(modifier))
            .collect::<Vec<_>>();
        Ok(KeyChord {
            modifiers: [held_keys, extra_modifiers].concat(),
            key: main.key,
        })
    }

    fn split(text: &str) -> Vec<&str> {
        let Some(before_plus_key) = text.strip_suffix(Self::SEPARATOR) else {
            return text.split(Self::SEPARATOR).collect();
        };
        before_plus_key
            .split(Self::SEPARATOR)
            .filter(|part| !part.is_empty())
            .chain(["plus"])
            .collect()
    }

    fn key(name: &str) -> Result<KeyChord> {
        let lowercase_name = name.to_lowercase();
        let joined_name = lowercase_name.replace(Self::WORD_JOINER, "");
        if let Some(&(_, key)) = NAMED_KEYS
            .iter()
            .find(|(known_name, _)| *known_name == joined_name)
        {
            return Ok(KeyChord {
                modifiers: Vec::new(),
                key,
            });
        }
        let mut characters = lowercase_name.chars();
        match (characters.next(), characters.next()) {
            (Some(character), None) => Self::chord_for_character(character),
            _ => bail!(
                "unknown key \"{name}\"; examples: ctrl+s, alt+f4, win+d, shift+tab, enter, esc, f5, pagedown"
            ),
        }
    }

    fn scan(unit: u16) -> Option<(u8, u8)> {
        let result = unsafe {
            let thread = GetWindowThreadProcessId(GetForegroundWindow(), None);
            VkKeyScanExW(unit, GetKeyboardLayout(thread))
        };
        let [code, shift_state] = result.to_le_bytes();
        (result != -1).then_some((code, shift_state))
    }
}

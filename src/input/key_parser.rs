use anyhow::{Context, Result, bail, ensure};
use windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY;

use super::constants::NAMED_KEYS;
use super::keyboard_layout::KeyboardLayout;
use super::models::KeyChord;

pub struct KeyParser;

impl KeyParser {
    const SEPARATOR: char = '+';
    const WORD_JOINER: char = '_';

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
            (Some(character), None) => KeyboardLayout::chord_in_use_for(character)
                .with_context(|| {
                    format!(
                        "the current keyboard layout has no key for '{character}'; use do=type instead"
                    )
                }),
            _ => bail!(
                "unknown key \"{name}\"; examples: ctrl+s, alt+f4, win+d, shift+tab, enter, esc, f5, pagedown"
            ),
        }
    }
}

use crate::text::with_separate_marks;

pub struct Telex;

impl Telex {
    const STROKED_LETTERS: [(char, char); 2] = [('đ', 'd'), ('Đ', 'D')];
    const KEY_OF_STROKE: char = 'd';
    const CIRCUMFLEX: char = '\u{0302}';
    const KEYS_OF_HORN_AND_BREVE: [(char, char); 2] = [('\u{0306}', 'w'), ('\u{031B}', 'w')];
    const KEYS_OF_TONES: [(char, char); 5] = [
        ('\u{0300}', 'f'),
        ('\u{0301}', 's'),
        ('\u{0303}', 'x'),
        ('\u{0309}', 'r'),
        ('\u{0323}', 'j'),
    ];

    pub fn keys_for(letter: char) -> Option<Vec<char>> {
        if let Some(plain) = Self::look_up(&Self::STROKED_LETTERS, letter) {
            return Some(vec![plain, Self::KEY_OF_STROKE]);
        }
        let spelled_out = with_separate_marks(&letter.to_string());
        let mut parts = spelled_out.chars();
        let base = parts.next().filter(char::is_ascii_alphabetic)?;
        let mut marks: Vec<char> = parts.collect();
        if marks.is_empty() {
            return None;
        }
        marks.sort_by_key(|&mark| Self::look_up(&Self::KEYS_OF_TONES, mark).is_some());
        marks
            .into_iter()
            .map(|mark| Self::key_of(mark, base))
            .collect::<Option<Vec<_>>>()
            .map(|keys| [vec![base], keys].concat())
    }

    fn key_of(mark: char, base: char) -> Option<char> {
        if mark == Self::CIRCUMFLEX {
            return Some(base.to_ascii_lowercase());
        }
        Self::look_up(&Self::KEYS_OF_HORN_AND_BREVE, mark)
            .or_else(|| Self::look_up(&Self::KEYS_OF_TONES, mark))
    }

    fn look_up(table: &[(char, char)], wanted: char) -> Option<char> {
        table
            .iter()
            .find(|(sign, _)| *sign == wanted)
            .map(|&(_, key)| key)
    }
}

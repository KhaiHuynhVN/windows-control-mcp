use windows::Win32::Globalization::{
    NORM_FORM, NormalizationC, NormalizationD, NormalizationKC, NormalizeString,
};

use super::constants::{
    COMBINING_MARKS, INVISIBLE_CHARACTERS, LETTERS_WITH_FIXED_STROKE, PLACE_OF_EMBEDDED_OBJECT,
    SCRIPTS_WITHOUT_SPACES, VOWEL_SHAPE_MARKS,
};

pub fn with_joined_marks(text: String) -> String {
    let has_loose_mark = text
        .chars()
        .any(|character| COMBINING_MARKS.contains(&character));
    if has_loose_mark {
        normalize(&text, NormalizationC)
    } else {
        text
    }
}

pub fn with_separate_marks(text: &str) -> String {
    normalize(text, NormalizationD)
}

pub fn with_tidy_lines(text: &str) -> String {
    text.replace(PLACE_OF_EMBEDDED_OBJECT, "")
        .trim_end()
        .replace("\r\n", "\n")
        .split(['\n', '\r'])
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn with_windows_line_breaks(text: &str) -> String {
    text.replace("\r\n", "\n")
        .split(['\n', '\r'])
        .collect::<Vec<_>>()
        .join("\r\n")
}

pub fn position_after_same_letters(text: &str, beginning: &str) -> usize {
    let is_letter = |character: &char| !character.is_whitespace();
    let letter_count = with_tidy_lines(beginning).chars().filter(is_letter).count();
    text.chars()
        .enumerate()
        .filter(|(_, character)| is_letter(character))
        .nth(letter_count)
        .map_or_else(|| text.chars().count(), |(position, _)| position)
}

pub fn comparable(text: &str) -> String {
    normalize(&only_visible(text), NormalizationKC).to_lowercase()
}

pub fn only_visible(text: &str) -> String {
    text.chars()
        .filter(|character| {
            !INVISIBLE_CHARACTERS
                .iter()
                .any(|range| range.contains(character))
        })
        .collect()
}

pub fn without_marks(text: &str) -> String {
    normalize(text, NormalizationD)
        .chars()
        .filter(|character| !COMBINING_MARKS.contains(character))
        .map(|character| {
            LETTERS_WITH_FIXED_STROKE
                .iter()
                .find(|(stroked, _)| *stroked == character)
                .map_or(character, |&(_, plain)| plain)
        })
        .collect()
}

pub fn contains_text(text: &str, wanted: &str) -> bool {
    comparable(text).contains(&comparable(wanted))
}

pub fn contains_words(comparable_text: &str, comparable_words: &str) -> bool {
    has_match(comparable_text, comparable_words, |before, after| {
        !continues_word(before, comparable_words.chars().next())
            && !continues_word(comparable_words.chars().next_back(), after)
    })
}

pub fn contains_start_of_words(comparable_text: &str, comparable_words: &str) -> bool {
    has_match(comparable_text, comparable_words, |before, _| {
        !continues_word(before, comparable_words.chars().next())
    })
}

pub fn spellings(text: &str) -> Vec<String> {
    let decomposed = normalize(text, NormalizationD);
    let forms = [
        text.to_owned(),
        normalize(text, NormalizationC),
        with_loose_tone_marks(&decomposed),
        decomposed,
    ];
    forms.into_iter().fold(Vec::new(), |mut distinct, form| {
        if !distinct.contains(&form) {
            distinct.push(form);
        }
        distinct
    })
}

fn has_match(
    text: &str,
    wanted: &str,
    fits_between: impl Fn(Option<char>, Option<char>) -> bool,
) -> bool {
    !wanted.is_empty()
        && text.match_indices(wanted).any(|(start, matched)| {
            let before = text[..start].chars().next_back();
            let after = text[start + matched.len()..].chars().next();
            fits_between(before, after)
        })
}

fn continues_word(left: Option<char>, right: Option<char>) -> bool {
    let is_letter_of_spaced_word = |character: char| {
        character.is_alphabetic()
            && !SCRIPTS_WITHOUT_SPACES
                .iter()
                .any(|script| script.contains(&character))
    };
    left.zip(right).is_some_and(|(left, right)| {
        (left.is_numeric() && right.is_numeric())
            || (is_letter_of_spaced_word(left) && is_letter_of_spaced_word(right))
    })
}

fn with_loose_tone_marks(decomposed: &str) -> String {
    let mut clusters: Vec<(String, String)> = Vec::new();
    decomposed.chars().for_each(|character| {
        let is_mark = COMBINING_MARKS.contains(&character);
        match clusters.last_mut() {
            Some((letter, _)) if VOWEL_SHAPE_MARKS.contains(&character) => letter.push(character),
            Some((_, tones)) if is_mark => tones.push(character),
            _ => clusters.push((character.to_string(), String::new())),
        }
    });
    clusters
        .into_iter()
        .map(|(letter, tones)| normalize(&letter, NormalizationC) + &tones)
        .collect()
}

fn normalize(text: &str, form: NORM_FORM) -> String {
    let source: Vec<u16> = text.encode_utf16().collect();
    if source.is_empty() {
        return String::new();
    }
    let mut buffer = vec![0u16; source.len() * 4 + 16];
    let length = unsafe { NormalizeString(form, &source, Some(&mut buffer)) };
    usize::try_from(length)
        .ok()
        .filter(|&length| length > 0)
        .map_or_else(
            || text.to_owned(),
            |length| String::from_utf16_lossy(&buffer[..length]),
        )
}

use crate::geometry::Area;
use crate::text::{comparable, contains_words, without_marks};

#[derive(Clone, Debug)]
pub struct RecognizedWord {
    pub text: String,
    pub area: Area,
}

#[derive(Clone, Debug)]
pub struct RecognizedLine {
    pub words: Vec<RecognizedWord>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextFit {
    pub is_whole: bool,
    pub fills_line: bool,
    pub has_same_marks: bool,
}

#[derive(Clone, Debug)]
pub struct WrittenText {
    pub fit: TextFit,
    pub area: Area,
    pub whole_line: String,
}

impl RecognizedLine {
    const WIDEST_GAP_PER_HEIGHT: f64 = 1.2;

    pub fn split_at_wide_gaps(words: Vec<RecognizedWord>) -> Vec<Self> {
        words
            .into_iter()
            .fold(Vec::new(), |mut lines: Vec<Self>, word| {
                match lines.last_mut().filter(|line| line.goes_on_with(&word)) {
                    Some(line) => line.words.push(word),
                    None => lines.push(Self { words: vec![word] }),
                }
                lines
            })
    }

    pub fn text(&self) -> String {
        self.words
            .iter()
            .map(|word| word.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn area(&self) -> Option<Area> {
        Self::enclosing(&self.words)
    }

    pub fn locate(&self, wanted: &str) -> Option<WrittenText> {
        let wanted: String = comparable(wanted).split_whitespace().collect();
        if wanted.is_empty() {
            return None;
        }
        let (fit, area) = (0..self.words.len())
            .flat_map(|start| Self::passages_as_long_as(&self.words[start..], &wanted))
            .filter_map(|words| Some((self.compare(words, &wanted)?, Self::enclosing(words)?)))
            .reduce(|best, next| if next.0 > best.0 { next } else { best })?;
        Some(WrittenText {
            fit,
            area,
            whole_line: self.text(),
        })
    }

    fn goes_on_with(&self, word: &RecognizedWord) -> bool {
        self.area().is_some_and(|area| {
            let gap = f64::from(word.area.left - area.right());
            let height = f64::from(area.height.max(word.area.height));
            gap <= height * Self::WIDEST_GAP_PER_HEIGHT
        })
    }

    fn passages_as_long_as<'line>(
        words: &'line [RecognizedWord],
        wanted: &str,
    ) -> impl Iterator<Item = &'line [RecognizedWord]> + use<'line> {
        let wanted_length = wanted.chars().count();
        let mut length = 0;
        let shortest = words
            .iter()
            .position(|word| {
                length += word.text.chars().count();
                length >= wanted_length
            })
            .map_or(words.len(), |position| position + 1);
        (shortest..=words.len().min(shortest + 1)).map(|count| &words[..count])
    }

    fn compare(&self, words: &[RecognizedWord], wanted: &str) -> Option<TextFit> {
        let written: String = words
            .iter()
            .map(|word| comparable(&word.text))
            .collect::<String>()
            .split_whitespace()
            .collect();
        let (bare_written, bare_wanted) = (without_marks(&written), without_marks(wanted));
        [
            (written.as_str(), wanted, true),
            (bare_written.as_str(), bare_wanted.as_str(), false),
        ]
        .into_iter()
        .filter_map(|(written, wanted, has_same_marks)| {
            contains_words(written, wanted).then(|| TextFit {
                is_whole: written == wanted,
                fills_line: words.len() == self.words.len(),
                has_same_marks,
            })
        })
        .max()
    }

    fn enclosing(words: &[RecognizedWord]) -> Option<Area> {
        words.iter().map(|word| word.area).reduce(Area::enclosing)
    }
}

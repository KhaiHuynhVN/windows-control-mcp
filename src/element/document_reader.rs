use std::time::{Duration, Instant};

use windows::Win32::UI::Accessibility::{
    IUIAutomationElement, IUIAutomationTextPattern, IUIAutomationTextRange,
    TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start, TextUnit_Character,
    TextUnit_Paragraph, UIA_TextPatternId,
};
use windows::core::Result;

use super::constants::{
    CLASS_THAT_CUTS_LONG_ANSWERS, FRAMEWORK_THAT_FREEZES_WHILE_LISTING_VISIBLE_LINES,
    FRAMEWORK_THAT_RUNS_PARAGRAPHS_TOGETHER,
};
use crate::geometry::Area;
use crate::text::with_tidy_lines;

pub struct DocumentReader<'element> {
    element: &'element IUIAutomationElement,
    pattern: IUIAutomationTextPattern,
    framework: String,
    class: String,
}

impl<'element> DocumentReader<'element> {
    const WHOLE_TEXT: i32 = -1;
    const LONGEST_READING_BY_PARAGRAPHS: Duration = Duration::from_secs(3);
    const SHORTEST_ANSWER_THAT_MAY_BE_CUT: usize = 32_000;
    const END_OF_CELL: char = '\u{7}';
    const ENDS_OF_PARAGRAPH: [char; 2] = ['\r', Self::END_OF_CELL];
    const END_OF_ROW: &'static str = "\u{7}\u{7}";

    pub fn of(element: &'element IUIAutomationElement) -> Result<Self> {
        unsafe {
            Ok(Self {
                element,
                pattern: element.GetCurrentPatternAs(UIA_TextPatternId)?,
                framework: element
                    .CurrentFrameworkId()
                    .map(|framework| framework.display().to_string())
                    .unwrap_or_default(),
                class: element
                    .CurrentClassName()
                    .map(|class| class.display().to_string())
                    .unwrap_or_default(),
            })
        }
    }

    pub fn text(&self) -> Result<String> {
        let document = unsafe { self.pattern.DocumentRange() }?;
        let text = if self.framework == FRAMEWORK_THAT_RUNS_PARAGRAPHS_TOGETHER {
            Self::paragraphs_of(&document)?.join("\n")
        } else {
            self.text_of(&document)?
        };
        Ok(with_tidy_lines(&text))
    }

    pub fn text_above_view(&self, shown_area: Area) -> Result<String> {
        let above_view = unsafe {
            let above_view = self.pattern.DocumentRange()?;
            above_view.MoveEndpointByRange(
                TextPatternRangeEndpoint_End,
                &self.range_in_view(shown_area)?,
                TextPatternRangeEndpoint_Start,
            )?;
            above_view
        };
        self.text_of(&above_view)
    }

    fn text_of(&self, range: &IUIAutomationTextRange) -> Result<String> {
        if self.class == CLASS_THAT_CUTS_LONG_ANSWERS {
            Self::text_in_parts(range)
        } else {
            Self::raw_text_of(range)
        }
    }

    fn text_in_parts(range: &IUIAutomationTextRange) -> Result<String> {
        let unread = unsafe { range.Clone() }?;
        let mut text = String::new();
        loop {
            let answer = Self::raw_text_of(&unread)?;
            let may_be_cut = answer.chars().count() >= Self::SHORTEST_ANSWER_THAT_MAY_BE_CUT;
            let read_length = if may_be_cut {
                Self::skip_what_was_read(&unread, &answer)?
            } else {
                None
            };
            text.push_str(&answer[..read_length.unwrap_or(answer.len())]);
            if read_length.is_none() {
                return Ok(text
                    .replace(Self::END_OF_ROW, "\n")
                    .replace(Self::END_OF_CELL, "\t"));
            }
        }
    }

    fn skip_what_was_read(unread: &IUIAutomationTextRange, answer: &str) -> Result<Option<usize>> {
        let length_of = |text: &str| text.encode_utf16().count() as i32;
        let ends: Vec<usize> = answer
            .match_indices(Self::ENDS_OF_PARAGRAPH)
            .map(|(position, _)| position + 1)
            .collect();
        unsafe {
            if let [.., end_before_last_paragraph, _] = *ends.as_slice() {
                let last_paragraph = unread.Clone()?;
                let finished_paragraphs = ends.len() as i32 - 1;
                let skipped_paragraphs = last_paragraph.MoveEndpointByUnit(
                    TextPatternRangeEndpoint_Start,
                    TextUnit_Paragraph,
                    finished_paragraphs,
                )?;
                let expected = &answer[end_before_last_paragraph..];
                let found = last_paragraph.GetText(length_of(expected))?;
                if skipped_paragraphs == finished_paragraphs
                    && found.display().to_string() == expected
                {
                    unread.MoveEndpointByRange(
                        TextPatternRangeEndpoint_Start,
                        &last_paragraph,
                        TextPatternRangeEndpoint_Start,
                    )?;
                    return Ok(Some(end_before_last_paragraph));
                }
            }
            let skipped_characters = unread.MoveEndpointByUnit(
                TextPatternRangeEndpoint_Start,
                TextUnit_Character,
                length_of(answer),
            )?;
            Ok((skipped_characters > 0).then_some(answer.len()))
        }
    }

    fn range_in_view(&self, shown_area: Area) -> Result<IUIAutomationTextRange> {
        unsafe {
            if self.framework == FRAMEWORK_THAT_FREEZES_WHILE_LISTING_VISIBLE_LINES {
                let whole_area = Area::from(self.element.CurrentBoundingRectangle()?);
                let view = whole_area.intersection(shown_area).unwrap_or(whole_area);
                self.pattern.RangeFromPoint(view.center().into())
            } else {
                let visible_parts = self.pattern.GetVisibleRanges()?;
                visible_parts.GetElement(visible_parts.Length()? / 2)
            }
        }
    }

    fn paragraphs_of(range: &IUIAutomationTextRange) -> Result<Vec<String>> {
        let started_at = Instant::now();
        let mut paragraphs = Vec::new();
        unsafe {
            let unread_part = range.Clone()?;
            let paragraph = range.Clone()?;
            paragraph.MoveEndpointByRange(
                TextPatternRangeEndpoint_End,
                range,
                TextPatternRangeEndpoint_Start,
            )?;
            paragraph.ExpandToEnclosingUnit(TextUnit_Paragraph)?;
            while paragraph.CompareEndpoints(
                TextPatternRangeEndpoint_End,
                range,
                TextPatternRangeEndpoint_End,
            )? < 0
            {
                paragraphs.push(Self::raw_text_of(&paragraph)?);
                unread_part.MoveEndpointByRange(
                    TextPatternRangeEndpoint_Start,
                    &paragraph,
                    TextPatternRangeEndpoint_End,
                )?;
                let is_out_of_time = started_at.elapsed() >= Self::LONGEST_READING_BY_PARAGRAPHS;
                if is_out_of_time || paragraph.Move(TextUnit_Paragraph, 1)? == 0 {
                    break;
                }
            }
            paragraphs.push(Self::raw_text_of(&unread_part)?);
        }
        Ok(paragraphs
            .iter()
            .map(|paragraph| paragraph.trim_end_matches(['\r', '\n']).to_owned())
            .collect())
    }

    fn raw_text_of(range: &IUIAutomationTextRange) -> Result<String> {
        unsafe { range.GetText(Self::WHOLE_TEXT) }.map(|text| text.display().to_string())
    }
}

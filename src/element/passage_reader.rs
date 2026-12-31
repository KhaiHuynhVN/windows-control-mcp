use std::time::Duration;

use windows::Win32::UI::Accessibility::{
    IUIAutomationTextPattern, IUIAutomationTextRange, TextPatternRangeEndpoint_End,
    TextPatternRangeEndpoint_Start, TextUnit_Paragraph, UIA_TextPatternId,
};
use windows::core::Result;

use super::helpers::answer_within;
use super::models::Passage;
use super::spot_inspector::SpotInspector;
use crate::geometry::Point;
use crate::text::with_tidy_lines;

#[derive(Clone)]
pub struct PassageReader {
    spots: SpotInspector,
}

impl PassageReader {
    const LONGEST_WAIT: Duration = Duration::from_millis(800);
    const PARAGRAPHS_ABOVE: i32 = 4;
    const PARAGRAPHS_BELOW: i32 = 12;
    const MOST_CHARACTERS_READ: i32 = 20_000;
    const MOST_CHARACTERS_POINTED_AT: usize = 4_000;
    const MOST_CHARACTERS_BESIDE: usize = 800;
    const SIGN_OF_LEFT_OUT_TEXT: &'static str = "…";

    pub const fn new(spots: SpotInspector) -> Self {
        Self { spots }
    }

    pub fn around(&self, point: Point) -> Option<Passage> {
        let reader = self.clone();
        answer_within(Self::LONGEST_WAIT, move || {
            reader
                .text_around(point)
                .or_else(|| reader.control_at(point))
        })
        .flatten()
    }

    fn text_around(&self, point: Point) -> Option<Passage> {
        let surface = self.spots.element_at(point)?;
        let document: IUIAutomationTextPattern = self
            .spots
            .with_ancestors(&surface)
            .find_map(|layer| unsafe { layer.GetCurrentPatternAs(UIA_TextPatternId) }.ok())?;
        Self::passage_in(&document, point)
            .ok()
            .filter(|passage| !passage.is_empty())
    }

    fn control_at(&self, point: Point) -> Option<Passage> {
        self.spots.thing_at(point).map(|control| Passage {
            pointed_at: vec![control.to_string()],
            ..Passage::default()
        })
    }

    fn passage_in(document: &IUIAutomationTextPattern, point: Point) -> Result<Passage> {
        unsafe {
            let pointed_at = document.RangeFromPoint(point.into())?;
            pointed_at.ExpandToEnclosingUnit(TextUnit_Paragraph)?;
            let above = pointed_at.Clone()?;
            above.MoveEndpointByRange(
                TextPatternRangeEndpoint_End,
                &pointed_at,
                TextPatternRangeEndpoint_Start,
            )?;
            above.MoveEndpointByUnit(
                TextPatternRangeEndpoint_Start,
                TextUnit_Paragraph,
                -Self::PARAGRAPHS_ABOVE,
            )?;
            let below = pointed_at.Clone()?;
            below.MoveEndpointByRange(
                TextPatternRangeEndpoint_Start,
                &pointed_at,
                TextPatternRangeEndpoint_End,
            )?;
            below.MoveEndpointByUnit(
                TextPatternRangeEndpoint_End,
                TextUnit_Paragraph,
                Self::PARAGRAPHS_BELOW,
            )?;
            Ok(Passage {
                above: Self::readable_lines(&Self::end_of(
                    &Self::text_of(&above)?,
                    Self::MOST_CHARACTERS_BESIDE,
                )),
                pointed_at: Self::readable_lines(&Self::start_of(
                    &Self::text_of(&pointed_at)?,
                    Self::MOST_CHARACTERS_POINTED_AT,
                )),
                below: Self::readable_lines(&Self::start_of(
                    &Self::text_of(&below)?,
                    Self::MOST_CHARACTERS_BESIDE,
                )),
            })
        }
    }

    fn text_of(range: &IUIAutomationTextRange) -> Result<String> {
        unsafe { range.GetText(Self::MOST_CHARACTERS_READ) }
            .map(|text| with_tidy_lines(&text.display().to_string()))
    }

    fn start_of(text: &str, longest: usize) -> String {
        text.char_indices().nth(longest).map_or_else(
            || text.to_owned(),
            |(end, _)| format!("{}{}", &text[..end], Self::SIGN_OF_LEFT_OUT_TEXT),
        )
    }

    fn end_of(text: &str, longest: usize) -> String {
        let left_out = text.chars().count().saturating_sub(longest);
        text.char_indices()
            .nth(left_out)
            .filter(|_| left_out > 0)
            .map_or_else(
                || text.to_owned(),
                |(start, _)| format!("{}{}", Self::SIGN_OF_LEFT_OUT_TEXT, &text[start..]),
            )
    }

    fn readable_lines(text: &str) -> Vec<String> {
        text.lines()
            .map(str::trim)
            .filter(|line| line.chars().any(char::is_alphanumeric))
            .map(str::to_owned)
            .collect()
    }
}

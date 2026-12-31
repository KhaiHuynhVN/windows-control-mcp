use anyhow::{Context, Result};

use super::letter_edge::LetterEdge;
use super::models::{Place, Sheet, ShowTextRequest};
use super::text_measurer::TextMeasurer;
use crate::geometry::Area;
use crate::screen::{Monitor, Monitors};

pub struct SheetMaker;

impl SheetMaker {
    const MARGIN: f64 = 12.0;
    const PADDING: f64 = 16.0;
    const DEFAULT_WIDTH_PERCENT: f64 = 50.0;
    const DEFAULT_HEIGHT_PERCENT: f64 = 35.0;
    const DEFAULT_FONT_SIZE: f64 = 16.0;
    const FOOTER_FONT_SIZE: f64 = 13.0;
    const MANY_PAGES: u32 = 999;
    const DEFAULT_OPACITY: f64 = 0.0;
    const CHINESE_OR_JAPANESE_CHARACTERS_PER_WORD: f64 = 2.0;

    pub fn make(text: &str, request: &ShowTextRequest) -> Result<Sheet> {
        let monitor = Self::monitor(request.monitor)?;
        let in_pixels =
            |length: f64| (length * f64::from(monitor.scale_percent) / 100.0).round() as i32;
        let room = monitor.work_area.grown_by(-in_pixels(Self::MARGIN));
        let font_height = in_pixels(
            request
                .font_size
                .unwrap_or(Self::DEFAULT_FONT_SIZE)
                .clamp(10.0, 120.0),
        );
        let letter_edge = LetterEdge::for_letters_of_height(font_height);
        let padding = in_pixels(Self::PADDING).max(letter_edge.thickness());
        let widest = Self::part_of(
            room.width,
            request
                .width_percent
                .unwrap_or(Self::DEFAULT_WIDTH_PERCENT)
                .clamp(10.0, 100.0),
        );
        let tallest = Self::part_of(
            room.height,
            request
                .height_percent
                .unwrap_or(Self::DEFAULT_HEIGHT_PERCENT)
                .clamp(5.0, 100.0),
        );
        let measurer = TextMeasurer::new(font_height)?;
        let line_height = measurer.line_height();
        let lines = measurer.wrap(text, widest - 2 * padding);
        let text_width = lines
            .iter()
            .map(|line| measurer.width_of(line))
            .max()
            .unwrap_or_default();
        let text_height = lines.len() as i32 * line_height;
        let room_for_text = tallest - 2 * padding;
        let footer_font_height = in_pixels(Self::FOOTER_FONT_SIZE);
        let [visible_lines, footer_width, footer_height] = if text_height <= room_for_text {
            [lines.len() as i32, 0, 0]
        } else {
            let measurer = TextMeasurer::new(footer_font_height)?;
            let longest_footer = Sheet::footer(Self::MANY_PAGES, Self::MANY_PAGES);
            let footer: Vec<u16> = longest_footer.encode_utf16().collect();
            let footer_height = measurer.line_height();
            [
                ((room_for_text - footer_height) / line_height).max(1),
                measurer.width_of(&footer),
                footer_height,
            ]
        };
        let width = text_width.max(footer_width) + 2 * padding;
        let height = visible_lines * line_height + footer_height + 2 * padding;
        Ok(Sheet {
            area: Self::area_in(room, [width, height], request.place.unwrap_or_default()),
            background_opacity: Self::opacity(request.opacity),
            pixels_per_second: request
                .words_per_minute
                .map(|speed| f64::from(text_height) / Self::seconds_to_read(text, speed)),
            lines,
            line_height,
            font_height,
            padding,
            visible_lines,
            footer_font_height,
            footer_height,
            stays_for: None,
        })
    }

    fn monitor(wanted_index: Option<usize>) -> Result<Monitor> {
        let monitors = Monitors::list();
        let count = monitors.len();
        monitors
            .into_iter()
            .find(|monitor| wanted_index.is_none_or(|index| monitor.index == index))
            .with_context(|| format!("that monitor does not exist; there are {count} monitors"))
    }

    fn part_of(length: i32, percent: f64) -> i32 {
        (f64::from(length) * percent / 100.0) as i32
    }

    fn area_in(room: Area, [width, height]: [i32; 2], place: Place) -> Area {
        let on_the_left = f64::from(room.width - width) * place.share_of_room_on_the_left();
        let above = f64::from(room.height - height) * place.share_of_room_above();
        Area::new(
            room.left + on_the_left as i32,
            room.top + above as i32,
            width,
            height,
        )
    }

    fn opacity(wanted: Option<f64>) -> u8 {
        let share = wanted.unwrap_or(Self::DEFAULT_OPACITY).clamp(0.0, 1.0);
        (share * f64::from(u8::MAX)).round() as u8
    }

    fn seconds_to_read(text: &str, words_per_minute: f64) -> f64 {
        let words: f64 = text.split_whitespace().map(Self::words_in).sum();
        words * 60.0 / words_per_minute.clamp(20.0, 1000.0)
    }

    fn words_in(text_between_spaces: &str) -> f64 {
        let characters = text_between_spaces
            .chars()
            .filter(|&character| Self::is_chinese_or_japanese(character))
            .count();
        (characters as f64 / Self::CHINESE_OR_JAPANESE_CHARACTERS_PER_WORD).max(1.0)
    }

    const fn is_chinese_or_japanese(character: char) -> bool {
        matches!(
            character,
            '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}'
        )
    }
}

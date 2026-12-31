use std::array;
use std::time::{Duration, Instant};

use anyhow::Result;
use windows::Win32::Foundation::COLORREF;
use windows::Win32::Graphics::Gdi::{
    BitBlt, HDC, SRCCOPY, SetBkMode, SetTextColor, TRANSPARENT, TextOutW,
};

use super::font::Font;
use super::letter_edge::LetterEdge;
use super::models::Sheet;
use crate::screen::{BitmapCanvas, Frame};

pub struct SheetPainter {
    sheet: Sheet,
    canvas: BitmapCanvas,
    text_font: Font,
    footer_font: Font,
    letter_edge: LetterEdge,
    visible_since: Option<Instant>,
    visible_before: Duration,
    offset_at_start: i32,
    offset: i32,
}

impl SheetPainter {
    const FULL_INK: COLORREF = COLORREF(0x00FF_FFFF);
    const WHITE: [u8; 3] = [255, 255, 255];
    const LIGHT_GRAY: [u8; 3] = [222, 214, 210];
    const DARK: [u8; 3] = [28, 22, 20];

    pub fn new(sheet: Sheet) -> Result<Self> {
        let canvas = BitmapCanvas::new(sheet.area.width, sheet.area.height)?;
        unsafe {
            SetBkMode(canvas.context(), TRANSPARENT);
            SetTextColor(canvas.context(), Self::FULL_INK);
        }
        Ok(Self {
            canvas,
            text_font: Font::of_height(sheet.font_height),
            footer_font: Font::of_height(sheet.footer_font_height),
            letter_edge: LetterEdge::for_letters_of_height(sheet.font_height),
            sheet,
            visible_since: None,
            visible_before: Duration::ZERO,
            offset_at_start: 0,
            offset: 0,
        })
    }

    pub fn has_pages(&self) -> bool {
        self.sheet.has_pages()
    }

    pub fn is_scrolling(&self) -> bool {
        self.sheet.pixels_per_second.is_some() && self.offset < self.sheet.farthest_offset()
    }

    pub fn resume_scrolling(&mut self) {
        self.visible_since.get_or_insert_with(Instant::now);
    }

    pub fn pause_scrolling(&mut self) {
        self.visible_before = self.visible_time();
        self.visible_since = None;
    }

    pub fn scroll_to_now(&mut self) -> bool {
        let offset = self
            .sheet
            .offset_after_scrolling_from(self.offset_at_start, self.visible_time());
        let has_moved = offset != self.offset;
        self.offset = offset;
        has_moved
    }

    pub fn turn(&mut self, pages: i32) {
        self.offset = self.sheet.offset_after_turning(pages, self.offset);
        self.offset_at_start = self.offset;
        self.visible_before = Duration::ZERO;
        self.visible_since = self.visible_since.map(|_| Instant::now());
    }

    fn visible_time(&self) -> Duration {
        self.visible_before
            + self
                .visible_since
                .map_or(Duration::ZERO, |moment| moment.elapsed())
    }

    pub fn paint_onto(&mut self, target: HDC) {
        self.canvas.pixels_mut().fill(0);
        self.write_visible_lines();
        self.erase_lines_beyond_text_area();
        if self.has_pages() {
            self.write_footer();
        }
        self.color_letters_and_what_is_behind_them();
        unsafe {
            let _ = BitBlt(
                target,
                0,
                0,
                self.sheet.area.width,
                self.sheet.area.height,
                Some(self.canvas.context()),
                0,
                0,
                SRCCOPY,
            );
        }
    }

    fn write_visible_lines(&self) {
        let Sheet {
            lines,
            line_height,
            padding,
            area,
            ..
        } = &self.sheet;
        self.text_font.select_into(self.canvas.context());
        lines
            .iter()
            .zip(0..)
            .map(|(line, index)| (line, padding + index * line_height - self.offset))
            .filter(|&(_, top)| top + line_height > 0 && top < area.height)
            .for_each(|(line, top)| unsafe {
                let _ = TextOutW(self.canvas.context(), *padding, top, line);
            });
    }

    fn erase_lines_beyond_text_area(&mut self) {
        let bytes_above = self.pixels_above(self.sheet.padding) * Frame::BYTES_PER_PIXEL;
        let bytes_until_end = self.pixels_until_end_of_text_area() * Frame::BYTES_PER_PIXEL;
        let pixels = self.canvas.pixels_mut();
        pixels[..bytes_above].fill(0);
        pixels[bytes_until_end..].fill(0);
    }

    fn write_footer(&self) {
        let Sheet {
            area,
            padding,
            footer_height,
            ..
        } = self.sheet;
        let footer: Vec<u16> =
            Sheet::footer(self.sheet.page_at(self.offset), self.sheet.page_count())
                .encode_utf16()
                .collect();
        self.footer_font.select_into(self.canvas.context());
        unsafe {
            let _ = TextOutW(
                self.canvas.context(),
                padding,
                area.height - footer_height - padding / 2,
                &footer,
            );
        }
    }

    fn color_letters_and_what_is_behind_them(&mut self) {
        let pixels_until_footer = self.pixels_until_end_of_text_area();
        let background_opacity = self.sheet.background_opacity;
        let pixels = self.canvas.pixels_mut();
        let letters: Vec<u8> = pixels
            .iter()
            .step_by(Frame::BYTES_PER_PIXEL)
            .copied()
            .collect();
        let edges = self
            .letter_edge
            .darkness_around(&letters, self.sheet.area.width as usize);
        pixels
            .chunks_exact_mut(Frame::BYTES_PER_PIXEL)
            .zip(letters.into_iter().zip(edges))
            .enumerate()
            .for_each(|(index, (pixel, (letter, edge)))| {
                let letter_color = if index < pixels_until_footer {
                    Self::WHITE
                } else {
                    Self::LIGHT_GRAY
                };
                let seen_through = Self::share_of(u8::MAX - edge, u8::MAX - background_opacity);
                pixel.copy_from_slice(&Self::letter_on_dark(
                    letter_color,
                    letter,
                    u8::MAX - seen_through,
                ));
            });
    }

    fn letter_on_dark(letter_color: [u8; 3], letter: u8, darkness: u8) -> [u8; 4] {
        let dark = Self::share_of(u8::MAX - letter, darkness);
        let [blue, green, red] = array::from_fn(|channel| {
            Self::share_of(letter_color[channel], letter)
                + Self::share_of(Self::DARK[channel], dark)
        });
        [blue, green, red, letter + dark]
    }

    fn share_of(value: u8, share: u8) -> u8 {
        let whole = u16::from(u8::MAX);
        ((u16::from(value) * u16::from(share) + whole / 2) / whole) as u8
    }

    fn pixels_until_end_of_text_area(&self) -> usize {
        let text_height = self.sheet.visible_lines * self.sheet.line_height;
        self.pixels_above(self.sheet.padding + text_height)
    }

    const fn pixels_above(&self, row: i32) -> usize {
        row as usize * self.sheet.area.width as usize
    }
}

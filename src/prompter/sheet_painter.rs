use std::time::Instant;

use anyhow::Result;
use windows::Win32::Foundation::COLORREF;
use windows::Win32::Graphics::Gdi::{
    BitBlt, HDC, SRCCOPY, SetBkMode, SetTextColor, TRANSPARENT, TextOutW,
};

use super::font::Font;
use super::models::Sheet;
use crate::screen::{BitmapCanvas, Frame};

pub struct SheetPainter {
    sheet: Sheet,
    canvas: BitmapCanvas,
    _selected_font: Font,
    shown_at: Instant,
    offset: i32,
}

impl SheetPainter {
    const DARK_BACKGROUND: [u8; Frame::BYTES_PER_PIXEL] = [28, 22, 20, u8::MAX];
    const WHITE: COLORREF = COLORREF(0x00FF_FFFF);

    pub fn new(sheet: Sheet) -> Result<Self> {
        let canvas = BitmapCanvas::new(sheet.area.width, sheet.area.height)?;
        let font = Font::of_height(sheet.font_height);
        font.select_into(canvas.context());
        unsafe {
            SetBkMode(canvas.context(), TRANSPARENT);
            SetTextColor(canvas.context(), Self::WHITE);
        }
        Ok(Self {
            sheet,
            canvas,
            _selected_font: font,
            shown_at: Instant::now(),
            offset: 0,
        })
    }

    pub fn has_more_to_scroll(&self) -> bool {
        self.offset < self.sheet.farthest_offset()
    }

    pub fn scroll_to_now(&mut self) -> bool {
        let offset = self.sheet.offset_after(self.shown_at.elapsed());
        let has_moved = offset != self.offset;
        self.offset = offset;
        has_moved
    }

    pub fn paint_onto(&mut self, target: HDC) {
        self.canvas
            .pixels_mut()
            .chunks_exact_mut(Frame::BYTES_PER_PIXEL)
            .for_each(|pixel| pixel.copy_from_slice(&Self::DARK_BACKGROUND));
        self.write_visible_lines();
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
        lines
            .iter()
            .zip(0..)
            .map(|(line, index)| (line, padding + index * line_height - self.offset))
            .filter(|&(_, top)| top + line_height > 0 && top < area.height)
            .for_each(|(line, top)| unsafe {
                let _ = TextOutW(self.canvas.context(), *padding, top, line);
            });
    }
}

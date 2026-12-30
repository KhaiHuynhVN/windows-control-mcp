use anyhow::Result;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    GetTextExtentExPointW, GetTextExtentPoint32W, GetTextMetricsW, TEXTMETRICW,
};
use windows::core::PCWSTR;

use super::font::Font;
use crate::screen::BitmapCanvas;

pub struct TextMeasurer {
    canvas: BitmapCanvas,
    _selected_font: Font,
}

impl TextMeasurer {
    const LONGEST_LINE: usize = 1000;
    const SPACE: u16 = b' ' as u16;
    const TAB_AS_SPACES: &'static str = "    ";

    pub fn new(font_height: i32) -> Result<Self> {
        let canvas = BitmapCanvas::new(1, 1)?;
        let font = Font::of_height(font_height);
        font.select_into(canvas.context());
        Ok(Self {
            canvas,
            _selected_font: font,
        })
    }

    pub fn line_height(&self) -> i32 {
        let mut metrics = TEXTMETRICW::default();
        unsafe {
            let _ = GetTextMetricsW(self.canvas.context(), &mut metrics);
        }
        (metrics.tmHeight + metrics.tmExternalLeading).max(1)
    }

    pub fn width_of(&self, line: &[u16]) -> i32 {
        let mut size = SIZE::default();
        unsafe {
            let _ = GetTextExtentPoint32W(self.canvas.context(), line, &mut size);
        }
        size.cx
    }

    pub fn wrap(&self, text: &str, width: i32) -> Vec<Vec<u16>> {
        text.replace('\t', Self::TAB_AS_SPACES)
            .lines()
            .flat_map(|paragraph| self.wrap_paragraph(paragraph, width))
            .collect()
    }

    fn wrap_paragraph(&self, paragraph: &str, width: i32) -> Vec<Vec<u16>> {
        let mut rest: Vec<u16> = paragraph.trim_end().encode_utf16().collect();
        let mut lines = Vec::new();
        loop {
            let fitting = self.fitting_length(&rest, width);
            if fitting >= rest.len() {
                lines.push(rest);
                return lines;
            }
            let line_end = rest[..=fitting]
                .iter()
                .rposition(|&unit| unit == Self::SPACE)
                .filter(|&position| position > 0)
                .unwrap_or(fitting.max(1));
            let next = rest.split_off(line_end);
            lines.push(rest);
            rest = next
                .into_iter()
                .skip_while(|&unit| unit == Self::SPACE)
                .collect();
        }
    }

    fn fitting_length(&self, text: &[u16], width: i32) -> usize {
        let measured_length = text.len().min(Self::LONGEST_LINE);
        let mut fitting = 0;
        let mut size = SIZE::default();
        unsafe {
            let _ = GetTextExtentExPointW(
                self.canvas.context(),
                PCWSTR(text.as_ptr()),
                measured_length as i32,
                width,
                Some(&mut fitting),
                None,
                &mut size,
            );
        }
        fitting as usize
    }
}

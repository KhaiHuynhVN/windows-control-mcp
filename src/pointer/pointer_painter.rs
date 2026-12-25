use std::array;

use anyhow::Result;
use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, DEFAULT_CHARSET, DT_CENTER, DT_NOPREFIX,
    DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW, FW_SEMIBOLD, OUT_DEFAULT_PRECIS,
    SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::core::w;

use super::helpers::{center_of_pixel, distance_between, distance_to_pill, rounded_outward};
use super::models::{CursorImage, CursorPixel, PointerPicture};
use crate::geometry::{Area, Point};
use crate::screen::{BitmapCanvas, Frame};

pub struct PointerPainter<'image> {
    cursor: Option<&'image CursorImage>,
    outline: Vec<Point>,
    has_bright_part: bool,
    label: [f64; 4],
    scale: f64,
}

impl<'image> PointerPainter<'image> {
    const LABEL: &'static str = "Esc để huỷ";
    const LABEL_SIZE: [f64; 2] = [84.0, 21.0];
    const LABEL_OFFSET: f64 = 20.0;
    const LABEL_OFFSET_PER_CURSOR_WIDTH: f64 = 0.625;
    const TEXT_HEIGHT: f64 = 12.5;
    const WHITE_BORDER: f64 = 1.5;
    const SHADOW: f64 = 5.0;
    const SHADOW_STRENGTH: f64 = 0.3;
    const ORANGE: [f64; 3] = [242.0, 107.0, 33.0];
    const DARK_ORANGE: [f64; 3] = [150.0, 58.0, 10.0];
    const WHITE: f64 = 255.0;
    const INSIDE: f64 = -1.0;

    pub fn paint(
        cursor: Option<&'image CursorImage>,
        scale_percent: u32,
    ) -> Result<PointerPicture> {
        let painter = Self::new(cursor, f64::from(scale_percent) / 100.0);
        let area = painter.area_to_paint();
        let mut canvas = BitmapCanvas::new(area.width, area.height)?;
        let point_of = |index: usize| {
            let (row, column) = (index as i32 / area.width, index as i32 % area.width);
            Point::new(area.left + column, area.top + row)
        };
        canvas
            .pixels_mut()
            .chunks_exact_mut(Frame::BYTES_PER_PIXEL)
            .enumerate()
            .for_each(|(index, pixel)| pixel.copy_from_slice(&painter.color_at(point_of(index))));
        painter.write_label(&canvas, area);
        canvas
            .pixels_mut()
            .chunks_exact_mut(Frame::BYTES_PER_PIXEL)
            .enumerate()
            .filter(|(index, _)| painter.is_inside_label(point_of(*index)))
            .for_each(|(_, pixel)| pixel[3] = u8::MAX);
        Ok(PointerPicture {
            canvas,
            area_around_hot_spot: area,
        })
    }

    fn new(cursor: Option<&'image CursorImage>, scale: f64) -> Self {
        let offset_by_cursor = cursor.map_or(0.0, |cursor| {
            f64::from(cursor.area_around_hot_spot.width) * Self::LABEL_OFFSET_PER_CURSOR_WIDTH
        });
        let offset = (Self::LABEL_OFFSET * scale).max(offset_by_cursor);
        let [label_width, label_height] = Self::LABEL_SIZE.map(|length| length * scale);
        Self {
            cursor,
            outline: cursor.map(CursorImage::outline).unwrap_or_default(),
            has_bright_part: cursor
                .is_some_and(|cursor| cursor.pixels.iter().any(|pixel| pixel.is_bright())),
            label: [offset, offset, label_width, label_height],
            scale,
        }
    }

    fn margin(&self) -> i32 {
        ((Self::WHITE_BORDER + Self::SHADOW) * self.scale).ceil() as i32
    }

    fn area_to_paint(&self) -> Area {
        let label = rounded_outward(self.label);
        self.cursor
            .map_or(label, |cursor| cursor.area_around_hot_spot.enclosing(label))
            .grown_by(self.margin())
    }

    fn color_at(&self, point: Point) -> [u8; 4] {
        let coverage = |distance: f64| (0.5 - distance).clamp(0.0, 1.0);
        let to_label = distance_to_pill(center_of_pixel(point), self.label);
        let beyond_border =
            to_label.min(self.distance_to_cursor(point)) - Self::WHITE_BORDER * self.scale;
        let solid = coverage(beyond_border);
        let fade = (1.0 - beyond_border / (Self::SHADOW * self.scale)).clamp(0.0, 1.0);
        let shadow = (1.0 - solid) * Self::SHADOW_STRENGTH * fade * fade;
        let label_share = coverage(to_label);
        let cursor_pixel = self.cursor.and_then(|cursor| cursor.pixel_at(point));
        let cursor_share = cursor_pixel.map_or(0.0, |pixel| pixel.opacity);
        let cursor_color = cursor_pixel.map_or(Self::ORANGE, |pixel| self.orange_shade(pixel));
        let [red, green, blue]: [u8; 3] = array::from_fn(|channel| {
            let below_cursor = Self::WHITE + (Self::ORANGE[channel] - Self::WHITE) * label_share;
            let color = below_cursor + (cursor_color[channel] - below_cursor) * cursor_share;
            (color * solid).round() as u8
        });
        [blue, green, red, ((solid + shadow) * 255.0).round() as u8]
    }

    fn orange_shade(&self, pixel: CursorPixel) -> [f64; 3] {
        let share = if self.has_bright_part {
            pixel.brightness
        } else {
            1.0
        };
        array::from_fn(|channel| {
            let (dark, bright) = (Self::DARK_ORANGE[channel], Self::ORANGE[channel]);
            dark + (bright - dark) * share
        })
    }

    fn distance_to_cursor(&self, point: Point) -> f64 {
        let Some(cursor) = self.cursor else {
            return f64::INFINITY;
        };
        if cursor.is_solid_at(point) {
            return Self::INSIDE;
        }
        let reach = cursor.area_around_hot_spot.grown_by(self.margin());
        if !reach.contains(point) {
            return f64::INFINITY;
        }
        self.outline
            .iter()
            .map(|&edge| distance_between(point, edge) - 0.5)
            .fold(f64::INFINITY, f64::min)
    }

    fn is_inside_label(&self, point: Point) -> bool {
        distance_to_pill(center_of_pixel(point), self.label) <= -0.5
    }

    fn write_label(&self, canvas: &BitmapCanvas, area: Area) {
        let [left, top, width, height] = self.label;
        let (left, top) = (left - f64::from(area.left), top - f64::from(area.top));
        let mut text_area = RECT {
            left: left as i32,
            top: top as i32,
            right: (left + width) as i32,
            bottom: (top + height) as i32,
        };
        let mut text: Vec<u16> = Self::LABEL.encode_utf16().collect();
        unsafe {
            let font = CreateFontW(
                -(Self::TEXT_HEIGHT * self.scale).round() as i32,
                0,
                0,
                0,
                FW_SEMIBOLD.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                ANTIALIASED_QUALITY,
                0,
                w!("Segoe UI"),
            );
            let context = canvas.context();
            let previous_font = SelectObject(context, font.into());
            SetBkMode(context, TRANSPARENT);
            SetTextColor(context, COLORREF(0x00FF_FFFF));
            DrawTextW(
                context,
                &mut text,
                &mut text_area,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            SelectObject(context, previous_font);
            let _ = DeleteObject(font.into());
        }
    }
}

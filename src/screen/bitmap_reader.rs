use anyhow::{Context, Result, ensure};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Gdi::{
    BITMAP, BitBlt, CreateCompatibleDC, DeleteDC, GetObjectW, HGDIOBJ, SRCCOPY, SelectObject,
};

use super::bitmap_canvas::BitmapCanvas;
use super::models::Frame;
use crate::geometry::Area;

pub struct BitmapReader;

impl BitmapReader {
    pub fn read(bitmap: HANDLE) -> Result<Frame> {
        let source = HGDIOBJ(bitmap.0);
        let mut layout = BITMAP::default();
        let described = unsafe {
            GetObjectW(
                source,
                size_of::<BITMAP>() as i32,
                Some((&raw mut layout).cast()),
            )
        };
        ensure!(described > 0, "the picture could not be read");
        let area = Area::new(0, 0, layout.bmWidth, layout.bmHeight);
        let canvas = BitmapCanvas::new(area.width, area.height)?;
        unsafe {
            let context = CreateCompatibleDC(None);
            let original_object = SelectObject(context, source);
            let copied = BitBlt(
                canvas.context(),
                0,
                0,
                area.width,
                area.height,
                Some(context),
                0,
                0,
                SRCCOPY,
            );
            SelectObject(context, original_object);
            let _ = DeleteDC(context);
            copied.context("the picture could not be copied")?;
        }
        Ok(Frame {
            area,
            pixels: canvas.copy_pixels(),
        })
    }
}

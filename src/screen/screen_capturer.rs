use anyhow::{Context, Result};
use windows::Win32::Graphics::Gdi::{BitBlt, GetDC, ReleaseDC, SRCCOPY};

use super::bitmap_canvas::BitmapCanvas;
use super::models::Frame;
use super::monitors::Monitors;
use crate::geometry::Area;

pub struct ScreenCapturer;

impl ScreenCapturer {
    pub fn capture(wanted: Area) -> Result<Frame> {
        let area = wanted
            .intersection(Monitors::whole_desktop())
            .with_context(|| format!("area {wanted} is outside every monitor"))?;
        let canvas = BitmapCanvas::new(area.width, area.height)?;
        unsafe {
            let desktop = GetDC(None);
            let copied = BitBlt(
                canvas.context(),
                0,
                0,
                area.width,
                area.height,
                Some(desktop),
                area.left,
                area.top,
                SRCCOPY,
            );
            ReleaseDC(None, desktop);
            copied.context(
                "Windows refused the screen capture; the lock screen or a UAC prompt may be showing, which only the user can deal with. include=[\"elements\"] and [\"content\"] may still read a window",
            )?;
        }
        Ok(Frame {
            area,
            pixels: canvas.copy_pixels(),
        })
    }
}

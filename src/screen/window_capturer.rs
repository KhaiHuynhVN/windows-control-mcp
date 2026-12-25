use anyhow::{Context, Result, ensure};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, PW_RENDERFULLCONTENT};

use super::bitmap_canvas::BitmapCanvas;
use super::image_encoder::ImageEncoder;
use super::models::Frame;
use super::monitors::Monitors;
use crate::geometry::Area;

pub struct WindowCapturer;

impl WindowCapturer {
    pub fn capture_behind_others(window: HWND, visible_area: Area) -> Result<Frame> {
        let mut outer_rect = RECT::default();
        unsafe { GetWindowRect(window, &mut outer_rect) }.context("the window no longer exists")?;
        let outer_area = Area::from(outer_rect);
        let drawn_area = Self::area_drawn_by_app(window, outer_area);
        let canvas = BitmapCanvas::new(drawn_area.width, drawn_area.height)?;
        let printed = unsafe {
            PrintWindow(
                window,
                canvas.context(),
                PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT),
            )
        };
        ensure!(
            printed.as_bool(),
            "the window did not draw itself while covered; use act with do=activate first"
        );
        let drawing = Frame {
            area: drawn_area,
            pixels: canvas.copy_pixels(),
        };
        let shown = if drawn_area == outer_area {
            drawing
        } else {
            let (width, height) = (outer_area.width as u32, outer_area.height as u32);
            Frame {
                area: outer_area,
                pixels: ImageEncoder::resize(&drawing, width, height)?,
            }
        };
        shown
            .crop(visible_area)
            .context("the window has no visible area")
    }

    fn area_drawn_by_app(window: HWND, outer_area: Area) -> Area {
        let shown_percent = Monitors::scale_percent_of(window) as i32;
        let drawn_percent = Monitors::scale_percent_drawn_by(window) as i32;
        let as_drawn = |length: i32| (length * drawn_percent + shown_percent / 2) / shown_percent;
        Area::new(
            outer_area.left,
            outer_area.top,
            as_drawn(outer_area.width),
            as_drawn(outer_area.height),
        )
    }
}

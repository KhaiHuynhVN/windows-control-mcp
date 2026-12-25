use anyhow::{Context, Result, ensure};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Gdi::{BITMAP, DeleteObject, GetObjectW, HGDIOBJ};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::{
    CopyImage, DI_NORMAL, DestroyCursor, DrawIconEx, GetIconInfo, HCURSOR, HICON, ICONINFO,
    IMAGE_CURSOR, IMAGE_FLAGS, LR_COPYFROMRESOURCE, SM_CXCURSOR,
};
use windows::core::w;

use super::models::{CursorImage, CursorPixel};
use crate::geometry::Area;
use crate::screen::{BitmapCanvas, Frame, Monitors};

pub struct CursorImageReader;

impl CursorImageReader {
    const USUAL_BASE_SIZE: u32 = 32;
    const GREEN: usize = 1;

    pub fn read(cursor: HCURSOR, scale_percent: u32) -> Result<CursorImage> {
        let native_area = Self::area_around_hot_spot(cursor)?;
        let [width, height] = [native_area.width, native_area.height]
            .map(|length| Self::length_on_screen(length, scale_percent));
        let copy = [LR_COPYFROMRESOURCE, IMAGE_FLAGS::default()]
            .into_iter()
            .find_map(|way| unsafe {
                CopyImage(HANDLE(cursor.0), IMAGE_CURSOR, width, height, way).ok()
            })
            .map(|copy| HCURSOR(copy.0))
            .context("the cursor could not be copied")?;
        let image = Self::read_copy(copy);
        unsafe {
            let _ = DestroyCursor(copy);
        }
        image
    }

    fn length_on_screen(native_length: i32, scale_percent: u32) -> i32 {
        let usual_size_at = |dpi| unsafe { GetSystemMetricsForDpi(SM_CXCURSOR, dpi) }.max(1);
        let on_monitor = usual_size_at(Monitors::dpi_at_scale(scale_percent));
        let in_system = usual_size_at(unsafe { GetDpiForSystem() });
        let enlarged = i64::from(native_length)
            * i64::from(on_monitor)
            * i64::from(Self::base_size_chosen_by_user());
        (enlarged / i64::from(in_system) / i64::from(Self::USUAL_BASE_SIZE)).max(1) as i32
    }

    fn base_size_chosen_by_user() -> u32 {
        let mut base_size = 0u32;
        let mut byte_count = size_of::<u32>() as u32;
        let outcome = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Control Panel\\Cursors"),
                w!("CursorBaseSize"),
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut base_size).cast()),
                Some(&mut byte_count),
            )
        };
        if outcome.is_ok() && base_size > 0 {
            base_size
        } else {
            Self::USUAL_BASE_SIZE
        }
    }

    fn read_copy(copy: HCURSOR) -> Result<CursorImage> {
        let area = Self::area_around_hot_spot(copy)?;
        let on_white = Self::drawn_over(copy, area, u8::MAX)?;
        let on_black = Self::drawn_over(copy, area, u8::MIN)?;
        let pixels = on_white
            .chunks_exact(Frame::BYTES_PER_PIXEL)
            .zip(on_black.chunks_exact(Frame::BYTES_PER_PIXEL))
            .map(|(on_white, on_black)| Self::pixel(on_white[Self::GREEN], on_black[Self::GREEN]))
            .collect();
        Ok(CursorImage {
            area_around_hot_spot: area,
            pixels,
        })
    }

    fn pixel(on_white: u8, on_black: u8) -> CursorPixel {
        let [on_white, on_black] = [on_white, on_black].map(|channel| f64::from(channel) / 255.0);
        let inverts_what_is_below = on_white < on_black;
        let opacity = (1.0 - on_white + on_black).min(1.0);
        CursorPixel {
            opacity,
            brightness: if inverts_what_is_below || opacity == 0.0 {
                0.0
            } else {
                (on_black / opacity).min(1.0)
            },
        }
    }

    fn drawn_over(cursor: HCURSOR, area: Area, background: u8) -> Result<Vec<u8>> {
        let mut canvas = BitmapCanvas::new(area.width, area.height)?;
        canvas.pixels_mut().fill(background);
        unsafe {
            DrawIconEx(
                canvas.context(),
                0,
                0,
                HICON(cursor.0),
                area.width,
                area.height,
                0,
                None,
                DI_NORMAL,
            )
        }
        .context("the cursor could not be drawn")?;
        Ok(canvas.copy_pixels())
    }

    fn area_around_hot_spot(cursor: HCURSOR) -> Result<Area> {
        let mut info = ICONINFO::default();
        let mut layout = BITMAP::default();
        unsafe {
            GetIconInfo(HICON(cursor.0), &mut info).context("the cursor could not be read")?;
            let described = GetObjectW(
                HGDIOBJ(info.hbmMask.0),
                size_of::<BITMAP>() as i32,
                Some((&raw mut layout).cast()),
            );
            let has_colors = !info.hbmColor.is_invalid();
            let _ = DeleteObject(info.hbmMask.into());
            if has_colors {
                let _ = DeleteObject(info.hbmColor.into());
            }
            ensure!(described > 0, "the size of the cursor could not be read");
            let height = if has_colors {
                layout.bmHeight
            } else {
                layout.bmHeight / 2
            };
            Ok(Area::new(
                -(info.xHotspot as i32),
                -(info.yHotspot as i32),
                layout.bmWidth,
                height,
            ))
        }
    }
}

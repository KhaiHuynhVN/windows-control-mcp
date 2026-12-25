use anyhow::{Context, Result, ensure};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, GdiFlush, HBITMAP, HDC, HGDIOBJ, SelectObject,
};

use super::models::Frame;

pub struct BitmapCanvas {
    context: HDC,
    bitmap: HBITMAP,
    original_object: HGDIOBJ,
    bits: *mut u8,
    byte_count: usize,
}

impl BitmapCanvas {
    pub fn new(width: i32, height: i32) -> Result<Self> {
        ensure!(width > 0 && height > 0, "that area is empty");
        let layout = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: (Frame::BYTES_PER_PIXEL * 8) as u16,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        unsafe {
            let context = CreateCompatibleDC(None);
            let bitmap =
                CreateDIBSection(Some(context), &layout, DIB_RGB_COLORS, &mut bits, None, 0)
                    .inspect_err(|_| {
                        let _ = DeleteDC(context);
                    })
                    .context("Windows could not allocate a bitmap for the capture")?;
            Ok(Self {
                context,
                bitmap,
                original_object: SelectObject(context, bitmap.into()),
                bits: bits.cast(),
                byte_count: width as usize * height as usize * Frame::BYTES_PER_PIXEL,
            })
        }
    }

    pub const fn context(&self) -> HDC {
        self.context
    }

    pub fn pixels_mut(&mut self) -> &mut [u8] {
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, self.byte_count)
        }
    }

    pub fn copy_pixels(&self) -> Vec<u8> {
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts(self.bits, self.byte_count).to_vec()
        }
    }
}

impl Drop for BitmapCanvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.context, self.original_object);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.context);
        }
    }
}

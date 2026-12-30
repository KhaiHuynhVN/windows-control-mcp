use windows::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, DEFAULT_CHARSET, DeleteObject,
    FW_SEMIBOLD, HDC, HFONT, OUT_DEFAULT_PRECIS, SelectObject,
};
use windows::core::w;

pub struct Font {
    handle: HFONT,
}

impl Font {
    pub fn of_height(height: i32) -> Self {
        let handle = unsafe {
            CreateFontW(
                -height,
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
            )
        };
        Self { handle }
    }

    pub fn select_into(&self, context: HDC) {
        unsafe { SelectObject(context, self.handle.into()) };
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.handle.into());
        }
    }
}

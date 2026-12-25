use windows::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSORINFO, CURSORINFO_FLAGS, GetCursorInfo, HCURSOR, IDC_APPSTARTING,
    IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_HELP, IDC_IBEAM, IDC_NO, IDC_SIZEALL, IDC_SIZENESW,
    IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, IDC_WAIT, LoadCursorW,
};
use windows::core::PCWSTR;

use super::models::Cursor;

pub struct CursorReader;

impl CursorReader {
    const HIDDEN: CURSORINFO_FLAGS = CURSORINFO_FLAGS(0);
    const KNOWN_SHAPES: [(PCWSTR, &'static str); 13] = [
        (IDC_ARROW, "arrow"),
        (IDC_IBEAM, "text"),
        (IDC_HAND, "hand"),
        (IDC_WAIT, "busy"),
        (IDC_APPSTARTING, "busy in background"),
        (IDC_CROSS, "cross"),
        (IDC_NO, "not allowed"),
        (IDC_HELP, "help"),
        (IDC_SIZEALL, "move"),
        (IDC_SIZENS, "resize vertical"),
        (IDC_SIZEWE, "resize horizontal"),
        (IDC_SIZENWSE, "resize diagonal"),
        (IDC_SIZENESW, "resize diagonal"),
    ];

    pub fn read() -> Option<Cursor> {
        Self::info().map(|info| Cursor {
            position: info.ptScreenPos.into(),
            shape: if info.flags == Self::HIDDEN {
                "hidden"
            } else {
                Self::name(info.hCursor)
            },
        })
    }

    pub fn shown_image() -> Option<HCURSOR> {
        Self::info()
            .filter(|info| info.flags == CURSOR_SHOWING && !info.hCursor.is_invalid())
            .map(|info| info.hCursor)
    }

    fn info() -> Option<CURSORINFO> {
        let mut info = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        unsafe { GetCursorInfo(&mut info) }.ok()?;
        Some(info)
    }

    fn name(cursor: HCURSOR) -> &'static str {
        Self::KNOWN_SHAPES
            .iter()
            .find(|(resource, _)| {
                unsafe { LoadCursorW(None, *resource) }.is_ok_and(|known| known == cursor)
            })
            .map_or("custom", |(_, name)| name)
    }
}

use anyhow::{Context, Result, ensure};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_BITMAP, CF_HDROP, CF_UNICODETEXT, CLIPBOARD_FORMAT};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

use super::clipboard_session::ClipboardSession;
use super::models::ClipboardContent;
use crate::screen::BitmapReader;

pub struct Clipboard;

impl Clipboard {
    const FILE_COUNT_QUERY: u32 = u32::MAX;

    pub fn read() -> Result<ClipboardContent> {
        let _session = ClipboardSession::open()?;
        if Self::holds(CF_UNICODETEXT) {
            return Self::read_text().map(ClipboardContent::Text);
        }
        if Self::holds(CF_HDROP) {
            return Self::read_files().map(ClipboardContent::Files);
        }
        if Self::holds(CF_BITMAP) {
            let bitmap = Self::data(CF_BITMAP)?;
            return BitmapReader::read(bitmap).map(ClipboardContent::Image);
        }
        Ok(ClipboardContent::Empty)
    }

    pub fn write_text(text: &str) -> Result<()> {
        let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
        let _session = ClipboardSession::open()?;
        unsafe {
            EmptyClipboard().context("the clipboard could not be cleared")?;
            let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(units.as_slice()))
                .context("no memory for the clipboard text")?;
            let destination = GlobalLock(memory).cast::<u16>();
            ensure!(
                !destination.is_null(),
                "the clipboard memory could not be opened"
            );
            destination.copy_from_nonoverlapping(units.as_ptr(), units.len());
            let _ = GlobalUnlock(memory);
            SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(memory.0)))
                .inspect_err(|_| {
                    let _ = GlobalFree(Some(memory));
                })
                .context("the clipboard refused the text")?;
        }
        Ok(())
    }

    fn holds(format: CLIPBOARD_FORMAT) -> bool {
        unsafe { IsClipboardFormatAvailable(u32::from(format.0)) }.is_ok()
    }

    fn data(format: CLIPBOARD_FORMAT) -> Result<HANDLE> {
        unsafe { GetClipboardData(u32::from(format.0)) }.context("the clipboard could not be read")
    }

    fn read_text() -> Result<String> {
        let memory = HGLOBAL(Self::data(CF_UNICODETEXT)?.0);
        unsafe {
            let source = GlobalLock(memory).cast::<u16>();
            ensure!(!source.is_null(), "the clipboard text could not be opened");
            let units = std::slice::from_raw_parts(source, GlobalSize(memory) / size_of::<u16>());
            let length = units
                .iter()
                .position(|&unit| unit == 0)
                .unwrap_or(units.len());
            let text = String::from_utf16_lossy(&units[..length]);
            let _ = GlobalUnlock(memory);
            Ok(text)
        }
    }

    fn read_files() -> Result<Vec<String>> {
        let files = HDROP(Self::data(CF_HDROP)?.0);
        let count = unsafe { DragQueryFileW(files, Self::FILE_COUNT_QUERY, None) };
        Ok((0..count)
            .map(|index| unsafe {
                let length = DragQueryFileW(files, index, None) as usize;
                let mut buffer = vec![0u16; length + 1];
                let copied = DragQueryFileW(files, index, Some(&mut buffer)) as usize;
                String::from_utf16_lossy(&buffer[..copied])
            })
            .collect())
    }
}

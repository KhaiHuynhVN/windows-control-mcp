use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;

use anyhow::{Context, Result, ensure};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFOHEADER};
use windows::Win32::System::DataExchange::{
    CountClipboardFormats, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_BITMAP, CF_DIB, CF_HDROP, CF_UNICODETEXT, CLIPBOARD_FORMAT};
use windows::Win32::UI::Shell::{DROPFILES, DragQueryFileW, HDROP};
use windows::core::{PCWSTR, w};

use super::clipboard_session::ClipboardSession;
use super::models::{ClipboardContent, ClipboardPart};
use crate::screen::{BitmapReader, Frame, ImageEncoder};

pub struct Clipboard;

impl Clipboard {
    const FILE_COUNT_QUERY: u32 = u32::MAX;
    const PNG_FORMAT: PCWSTR = w!("PNG");
    const STAY_OUT_OF_HISTORY_FORMAT: PCWSTR = w!("ExcludeClipboardContentFromMonitorProcessing");
    const FORMATS_WITH_NUMBERS: [CLIPBOARD_FORMAT; 3] = [CF_UNICODETEXT, CF_HDROP, CF_DIB];
    const FORMATS_WITH_NAMES: [PCWSTR; 4] = [
        w!("HTML Format"),
        w!("Rich Text Format"),
        w!("PNG"),
        w!("Preferred DropEffect"),
    ];
    const LARGEST_PART_TO_KEEP: usize = 64 * 1024 * 1024;
    const BYTES_PER_PLAIN_PIXEL: usize = 3;
    const ROW_ALIGNMENT: usize = 4;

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
        Self::replace_content(&[(u32::from(CF_UNICODETEXT.0), Self::bytes_of_text(text))])
    }

    pub fn write_text_without_history(text: &str) -> Result<()> {
        let stay_out_of_history =
            unsafe { RegisterClipboardFormatW(Self::STAY_OUT_OF_HISTORY_FORMAT) };
        Self::replace_content(&[
            (stay_out_of_history, vec![1]),
            (u32::from(CF_UNICODETEXT.0), Self::bytes_of_text(text)),
        ])
    }

    pub fn set_aside() -> Result<Option<Vec<ClipboardPart>>> {
        let _session = ClipboardSession::open()?;
        let known_formats = Self::FORMATS_WITH_NUMBERS
            .iter()
            .map(|format| u32::from(format.0))
            .chain(
                Self::FORMATS_WITH_NAMES
                    .iter()
                    .map(|&name| unsafe { RegisterClipboardFormatW(name) }),
            );
        let parts: Vec<ClipboardPart> = known_formats
            .filter(|&format| unsafe { IsClipboardFormatAvailable(format) }.is_ok())
            .filter_map(|format| Some((format, Self::bytes_in(format)?)))
            .collect();
        let has_something_unknown = parts.is_empty() && unsafe { CountClipboardFormats() } > 0;
        Ok((!has_something_unknown).then_some(parts))
    }

    pub fn put_back(parts: &[ClipboardPart]) -> Result<()> {
        let stay_out_of_history =
            unsafe { RegisterClipboardFormatW(Self::STAY_OUT_OF_HISTORY_FORMAT) };
        let marked: Vec<ClipboardPart> = parts
            .iter()
            .cloned()
            .chain((!parts.is_empty()).then(|| (stay_out_of_history, vec![1])))
            .collect();
        Self::replace_content(&marked)
    }

    fn bytes_in(format: u32) -> Option<Vec<u8>> {
        unsafe {
            let memory = HGLOBAL(GetClipboardData(format).ok()?.0);
            let size = GlobalSize(memory);
            let source = GlobalLock(memory).cast::<u8>();
            if source.is_null() || size > Self::LARGEST_PART_TO_KEEP {
                return None;
            }
            let bytes = std::slice::from_raw_parts(source, size).to_vec();
            let _ = GlobalUnlock(memory);
            Some(bytes)
        }
    }

    pub fn write_files(files: &[PathBuf]) -> Result<()> {
        let header = DROPFILES {
            pFiles: size_of::<DROPFILES>() as u32,
            fWide: true.into(),
            ..Default::default()
        };
        let names = files
            .iter()
            .flat_map(|file| file.as_os_str().encode_wide().chain([0]))
            .chain([0])
            .flat_map(u16::to_le_bytes);
        let bytes = Self::bytes_of(&header)
            .iter()
            .copied()
            .chain(names)
            .collect();
        Self::replace_content(&[(u32::from(CF_HDROP.0), bytes)])
    }

    pub fn write_picture(picture: &Frame) -> Result<()> {
        let png_format = unsafe { RegisterClipboardFormatW(Self::PNG_FORMAT) };
        Self::replace_content(&[
            (png_format, ImageEncoder::png_of(picture)?),
            (u32::from(CF_DIB.0), Self::plain_bitmap(picture)),
        ])
    }

    fn bytes_of_text(text: &str) -> Vec<u8> {
        text.encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect()
    }

    fn plain_bitmap(picture: &Frame) -> Vec<u8> {
        let header = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: picture.area.width,
            biHeight: picture.area.height,
            biPlanes: 1,
            biBitCount: (Self::BYTES_PER_PLAIN_PIXEL * 8) as u16,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let has_transparency = picture.has_transparency();
        let on_white = |color: u8, alpha: u8| {
            let (color, alpha, white) = (u32::from(color), u32::from(alpha), u32::from(u8::MAX));
            ((color * alpha + white * (white - alpha)) / white) as u8
        };
        let bytes_per_row = (picture.area.width as usize * Self::BYTES_PER_PLAIN_PIXEL)
            .next_multiple_of(Self::ROW_ALIGNMENT);
        let rows = (0..picture.area.height as usize).rev().flat_map(|row| {
            let mut plain_row: Vec<u8> = picture
                .row(row)
                .chunks_exact(Frame::BYTES_PER_PIXEL)
                .flat_map(|pixel| {
                    let alpha = if has_transparency { pixel[3] } else { u8::MAX };
                    [pixel[0], pixel[1], pixel[2]].map(|color| on_white(color, alpha))
                })
                .collect();
            plain_row.resize(bytes_per_row, 0);
            plain_row
        });
        Self::bytes_of(&header)
            .iter()
            .copied()
            .chain(rows)
            .collect()
    }

    fn bytes_of<T>(value: &T) -> &[u8] {
        unsafe { std::slice::from_raw_parts((&raw const *value).cast(), size_of::<T>()) }
    }

    fn replace_content(content: &[ClipboardPart]) -> Result<()> {
        let _session = ClipboardSession::open()?;
        unsafe { EmptyClipboard() }.context("the clipboard could not be cleared")?;
        content
            .iter()
            .try_for_each(|(format, bytes)| Self::add(*format, bytes))
    }

    fn add(format: u32, bytes: &[u8]) -> Result<()> {
        unsafe {
            let memory =
                GlobalAlloc(GMEM_MOVEABLE, bytes.len()).context("no memory for the clipboard")?;
            let destination = GlobalLock(memory).cast::<u8>();
            ensure!(
                !destination.is_null(),
                "the clipboard memory could not be opened"
            );
            destination.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
            let _ = GlobalUnlock(memory);
            SetClipboardData(format, Some(HANDLE(memory.0)))
                .inspect_err(|_| {
                    let _ = GlobalFree(Some(memory));
                })
                .context("the clipboard refused that content")?;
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

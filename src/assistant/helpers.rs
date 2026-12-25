use windows::Win32::Foundation::WIN32_ERROR;
use windows::core::Error;

pub fn is_windows_error(error: &Error, expected: WIN32_ERROR) -> bool {
    let [low_byte, high_byte, ..] = error.code().0.to_le_bytes();
    error.code().is_err() && u32::from(u16::from_le_bytes([low_byte, high_byte])) == expected.0
}

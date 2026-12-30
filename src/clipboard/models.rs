use crate::screen::Frame;

pub type ClipboardPart = (u32, Vec<u8>);

#[derive(Clone, Debug)]
pub enum ClipboardContent {
    Empty,
    Text(String),
    Files(Vec<String>),
    Image(Frame),
}

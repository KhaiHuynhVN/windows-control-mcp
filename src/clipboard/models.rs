use crate::screen::Frame;

#[derive(Clone, Debug)]
pub enum ClipboardContent {
    Empty,
    Text(String),
    Files(Vec<String>),
    Image(Frame),
}

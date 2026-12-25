use serde::{Deserialize, Serialize};

use crate::screen::EncodedImage;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub enum ReportPart {
    Text(String),
    Image(EncodedImage),
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Report {
    pub parts: Vec<ReportPart>,
}

impl Report {
    pub fn add_text(&mut self, text: impl Into<String>) {
        self.parts.push(ReportPart::Text(text.into()));
    }

    pub fn add_image(&mut self, image: EncodedImage) {
        self.parts.push(ReportPart::Image(image));
    }

    pub fn append(&mut self, other: Self) {
        self.parts.extend(other.parts);
    }
}

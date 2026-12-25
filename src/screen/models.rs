use std::time::Duration;

use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};

use crate::geometry::{Area, Point};

#[derive(Clone, Debug)]
pub struct Monitor {
    pub index: usize,
    pub area: Area,
    pub scale_percent: u32,
    pub is_primary: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Cursor {
    pub position: Point,
    pub shape: &'static str,
}

#[derive(Clone, Debug)]
pub struct Frame {
    pub area: Area,
    pub pixels: Vec<u8>,
}

impl Frame {
    pub const BYTES_PER_PIXEL: usize = 4;

    pub const fn bytes_per_row(&self) -> usize {
        self.area.width as usize * Self::BYTES_PER_PIXEL
    }

    pub fn row(&self, index: usize) -> &[u8] {
        let bytes_per_row = self.bytes_per_row();
        &self.pixels[index * bytes_per_row..(index + 1) * bytes_per_row]
    }

    pub fn crop(&self, wanted: Area) -> Option<Self> {
        let kept = self.area.intersection(wanted)?;
        let first_row = (kept.top - self.area.top) as usize;
        let first_byte = (kept.left - self.area.left) as usize * Self::BYTES_PER_PIXEL;
        let last_byte = first_byte + kept.width as usize * Self::BYTES_PER_PIXEL;
        let pixels = (first_row..first_row + kept.height as usize)
            .map(|row| &self.row(row)[first_byte..last_byte])
            .collect::<Vec<_>>()
            .concat();
        Some(Self { area: kept, pixels })
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FrameChange {
    pub changed_pixels: u64,
    pub area: Option<Area>,
}

impl FrameChange {
    const BLINKING_CARET_PIXELS: u64 = 160;
    const NOTICEABLE_FRACTION_DIVISOR: u64 = 10_000;

    pub fn is_noticeable_in(&self, watched: Area) -> bool {
        let ignored_pixels = Self::BLINKING_CARET_PIXELS
            .max(watched.pixel_count() / Self::NOTICEABLE_FRACTION_DIVISOR);
        self.changed_pixels > ignored_pixels
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Patience {
    pub quiet: Duration,
    pub with_changes: Duration,
    pub with_work: Duration,
    pub in_total: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stability {
    Stable,
    StillWorking,
    StillChanging,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Detail {
    Low,
    #[default]
    Normal,
    High,
}

impl Detail {
    pub const fn longest_edge(self) -> f64 {
        match self {
            Self::Low => 1000.0,
            Self::Normal => 1568.0,
            Self::High => 2576.0,
        }
    }

    pub const fn pixel_budget(self) -> f64 {
        match self {
            Self::Low => 500_000.0,
            Self::Normal => 1_150_000.0,
            Self::High => 3_750_000.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub enum Zoom {
    ShrinkOnly,
    EnlargeSmallAreas,
}

impl Zoom {
    pub const fn largest_scale(self) -> f64 {
        match self {
            Self::ShrinkOnly => 1.0,
            Self::EnlargeSmallAreas => 3.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub enum ImageFormat {
    Jpeg,
    Png,
}

impl ImageFormat {
    pub const fn mime_type(self) -> &'static str {
        match self {
            Self::Jpeg => "image/jpeg",
            Self::Png => "image/png",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct EncodedImage {
    pub base64: String,
    pub format: ImageFormat,
    pub width: u32,
    pub height: u32,
}

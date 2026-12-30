use std::sync::mpsc;
use std::time::Duration;

use anyhow::Result;
use rmcp::schemars::{self, JsonSchema};
use serde::Deserialize;

use crate::geometry::Area;

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    TopLeft,
    #[default]
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Place {
    pub const fn share_of_room_on_the_left(self) -> f64 {
        match self {
            Self::TopLeft | Self::Left | Self::BottomLeft => 0.0,
            Self::Top | Self::Center | Self::Bottom => 0.5,
            Self::TopRight | Self::Right | Self::BottomRight => 1.0,
        }
    }

    pub const fn share_of_room_above(self) -> f64 {
        match self {
            Self::TopLeft | Self::Top | Self::TopRight => 0.0,
            Self::Left | Self::Center | Self::Right => 0.5,
            Self::BottomLeft | Self::Bottom | Self::BottomRight => 1.0,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShowTextRequest {
    #[schemars(
        description = "The text to show instead of the text that is there now. Line breaks are kept and long lines wrap. Leave it out to take the text away."
    )]
    pub text: Option<String>,

    #[schemars(description = "Where on the monitor, default top.")]
    pub place: Option<Place>,

    #[schemars(
        description = "Number of the monitor, as in \"monitor:2\". Default: the main monitor."
    )]
    pub monitor: Option<usize>,

    #[schemars(
        description = "Widest the text may get, in percent of the monitor, 10 to 100, default 50."
    )]
    pub width_percent: Option<f64>,

    #[schemars(
        description = "Tallest the text may get, in percent of the monitor, 5 to 100, default 35. A longer text scrolls by itself."
    )]
    pub height_percent: Option<f64>,

    #[schemars(description = "Size of the letters, 10 to 120, default 26.")]
    pub font_size: Option<f64>,

    #[schemars(description = "0.2 (faint) to 1 (solid), default 0.85.")]
    pub opacity: Option<f64>,

    #[schemars(
        description = "Reading speed that a scrolling text follows, 20 to 1000, default 180."
    )]
    pub words_per_minute: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct Sheet {
    pub lines: Vec<Vec<u16>>,
    pub line_height: i32,
    pub font_height: i32,
    pub padding: i32,
    pub area: Area,
    pub opacity: u8,
    pub pixels_per_second: f64,
}

impl Sheet {
    const PAUSE_BEFORE_SCROLLING: Duration = Duration::from_secs(2);

    pub fn farthest_offset(&self) -> i32 {
        let text_height = self.lines.len() as i32 * self.line_height;
        (text_height + 2 * self.padding - self.area.height).max(0)
    }

    pub fn offset_after(&self, shown_for: Duration) -> i32 {
        let scrolled_for = shown_for.saturating_sub(Self::PAUSE_BEFORE_SCROLLING);
        let offset = scrolled_for.as_secs_f64() * self.pixels_per_second;
        (offset as i32).min(self.farthest_offset())
    }

    pub fn seconds_until_end_is_visible(&self) -> f64 {
        Self::PAUSE_BEFORE_SCROLLING.as_secs_f64()
            + f64::from(self.farthest_offset()) / self.pixels_per_second
    }
}

pub struct Order {
    pub sheet: Option<Sheet>,
    pub report: mpsc::Sender<Result<()>>,
}

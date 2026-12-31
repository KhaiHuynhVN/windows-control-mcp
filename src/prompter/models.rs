use std::sync::mpsc;
use std::time::Duration;

use anyhow::Result;
use rmcp::schemars::{self, JsonSchema};
use serde::Deserialize;
use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_OEM_3, VK_OEM_4, VK_OEM_6};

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
        description = "Tallest the text may get, in percent of the monitor, 5 to 100, default 35. A longer text gets pages."
    )]
    pub height_percent: Option<f64>,

    #[schemars(
        description = "Size of the letters, 10 to 120, default 16. Leave it out unless the user wants another size."
    )]
    pub font_size: Option<f64>,

    #[schemars(
        description = "How solid the background is, 0 to 1, default 0: only a dark edge hugs the letters and the screen shows through everywhere else. The letters always stay solid. Leave it out unless the user finds the text hard to read."
    )]
    pub opacity: Option<f64>,

    #[schemars(
        description = "Only for a script that the user reads aloud: a long one then scrolls by itself at this speed, 20 to 1000, usually 180. Two Chinese or Japanese characters count as one word. Leave it out for anything else, so that the text waits until the user turns the page."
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
    pub background_opacity: u8,
    pub visible_lines: i32,
    pub footer_font_height: i32,
    pub footer_height: i32,
    pub pixels_per_second: Option<f64>,
    pub stays_for: Option<Duration>,
}

impl Sheet {
    const PAUSE_BEFORE_SCROLLING: Duration = Duration::from_secs(2);

    pub fn footer(page: u32, page_count: u32) -> String {
        format!(
            "{page}/{page_count}    {} lùi    {} tới",
            Command::PageBack.hotkey(),
            Command::PageForward.hotkey()
        )
    }

    pub fn has_pages(&self) -> bool {
        self.farthest_offset() > 0
    }

    pub fn page_count(&self) -> u32 {
        self.page_at(self.farthest_offset())
    }

    pub fn page_at(&self, offset: i32) -> u32 {
        1 + (offset as u32).div_ceil(self.height_of_page_turn() as u32)
    }

    pub fn farthest_offset(&self) -> i32 {
        (self.lines.len() as i32 - self.visible_lines).max(0) * self.line_height
    }

    pub fn offset_after_turning(&self, pages: i32, offset: i32) -> i32 {
        let top_of_line = offset / self.line_height * self.line_height;
        (top_of_line + pages * self.height_of_page_turn()).clamp(0, self.farthest_offset())
    }

    pub fn offset_after_scrolling_from(&self, start: i32, visible_for: Duration) -> i32 {
        let scrolled_for = visible_for.saturating_sub(Self::PAUSE_BEFORE_SCROLLING);
        let distance = scrolled_for.as_secs_f64() * self.pixels_per_second.unwrap_or_default();
        (start + distance as i32).min(self.farthest_offset())
    }

    pub fn seconds_of_scrolling(&self) -> Option<f64> {
        self.pixels_per_second.map(|speed| {
            Self::PAUSE_BEFORE_SCROLLING.as_secs_f64() + f64::from(self.farthest_offset()) / speed
        })
    }

    fn height_of_page_turn(&self) -> i32 {
        (self.visible_lines - 1).max(1) * self.line_height
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    HideOrShow,
    PageBack,
    PageForward,
}

impl Command {
    const ALL: [Self; 3] = [Self::HideOrShow, Self::PageBack, Self::PageForward];

    pub fn with_id(id: usize) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|command| command.id() as usize == id)
    }

    pub const fn id(self) -> i32 {
        self as i32 + 1
    }

    pub const fn key(self) -> VIRTUAL_KEY {
        match self {
            Self::HideOrShow => VK_OEM_3,
            Self::PageBack => VK_OEM_4,
            Self::PageForward => VK_OEM_6,
        }
    }

    pub const fn hotkey(self) -> &'static str {
        match self {
            Self::HideOrShow => "Ctrl+Alt+`",
            Self::PageBack => "Ctrl+Alt+[",
            Self::PageForward => "Ctrl+Alt+]",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    Shown,
    HiddenByUser,
    Absent,
}

pub struct Order {
    pub sheet: Option<Sheet>,
    pub report: mpsc::Sender<Result<Visibility>>,
}

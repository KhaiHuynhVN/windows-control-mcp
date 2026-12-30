use std::collections::HashMap;
use std::fmt;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::HWND;

use crate::geometry::Area;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Hash, Serialize)]
pub struct WindowId(isize);

impl WindowId {
    const PREFIX: char = 'w';

    pub const fn handle(self) -> HWND {
        HWND(self.0 as *mut _)
    }

    pub fn parse(text: &str) -> Option<Self> {
        text.strip_prefix(Self::PREFIX)
            .and_then(|digits| digits.parse().ok())
            .map(Self)
    }
}

impl From<HWND> for WindowId {
    fn from(handle: HWND) -> Self {
        Self(handle.0 as isize)
    }
}

impl fmt::Display for WindowId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}{}", Self::PREFIX, self.0)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub enum WindowState {
    Normal,
    Minimized,
    Maximized,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct ProcessInfo {
    pub name: String,
    pub runs_as_administrator: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct WindowPlace {
    pub id: WindowId,
    pub area: Area,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub struct OpenRequest {
    pub target: String,
    pub arguments: String,
    pub folder: String,
    pub as_administrator: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub struct StartedApp {
    pub program_name: Option<String>,
}

#[derive(Clone, Debug)]
pub struct RunningProcess {
    pub id: u32,
    pub parent_id: u32,
    pub program_name: String,
}

#[derive(Clone, Debug, Default)]
pub struct ConsoleFamily {
    pub shells: Vec<RunningProcess>,
    pub commands: Vec<RunningProcess>,
}

#[derive(Clone, Debug)]
pub struct WorkReading {
    pub taken_at: Instant,
    pub processor_clock: u64,
    pub cycles_by_process: HashMap<u32, u64>,
}

impl WorkReading {
    pub fn cycles_since(&self, earlier: &Self) -> u64 {
        self.cycles_by_process
            .iter()
            .filter_map(|(process_id, cycles)| {
                let earlier_cycles = earlier.cycles_by_process.get(process_id)?;
                Some(cycles.saturating_sub(*earlier_cycles))
            })
            .sum()
    }

    pub fn cores_used_since(&self, earlier: &Self) -> f64 {
        let elapsed_cycles = self.processor_clock.saturating_sub(earlier.processor_clock);
        self.cycles_since(earlier) as f64 / elapsed_cycles.max(1) as f64
    }
}

#[derive(Clone, Debug)]
pub struct RestlessApp {
    pub usual_cores: f64,
    pub last_reading: WorkReading,
}

#[derive(Clone, Debug)]
pub struct StartMenuApp {
    pub name: String,
    pub address: String,
    pub program_name: Option<String>,
}

#[derive(Clone, Debug)]
pub enum OpenedWindow {
    New(WindowInfo),
    OpenBefore(WindowInfo),
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct WindowInfo {
    pub id: WindowId,
    pub title: String,
    pub process_id: u32,
    pub process: ProcessInfo,
    pub area: Area,
    pub state: WindowState,
    pub is_active: bool,
    pub is_not_responding: bool,
    pub is_on_another_desktop: bool,
    pub keeps_out_of_pictures: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppWindow {
    pub id: WindowId,
    pub process_id: u32,
}

impl From<&WindowInfo> for AppWindow {
    fn from(window: &WindowInfo) -> Self {
        Self {
            id: window.id,
            process_id: window.process_id,
        }
    }
}

impl fmt::Display for WindowInfo {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} \"{}\" ({})",
            self.id, self.title, self.process.name
        )
    }
}

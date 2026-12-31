use std::time::Duration;

use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};

use crate::act::Condition;
use crate::screen::{Detail, EncodedImage};

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WatchMode {
    #[default]
    Now,
    Start,
    Read,
    Stop,
    Ring,
    RingOff,
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WatchRequest {
    #[schemars(
        description = "now (default): watch for some seconds, then return. start: keep recording in the background while you think or act. read: what changed since the last read, recording goes on. stop: end the recording. ring: wait until the user rings for you, then return what they point at. ring_off: end that, the user can no longer ring."
    )]
    pub mode: Option<WatchMode>,

    #[schemars(description = "What to watch, same forms as target of look.")]
    pub target: Option<String>,

    #[schemars(description = "Watch only [x, y, width, height], in pixels of view.")]
    pub region: Option<[f64; 4]>,

    #[schemars(description = "The view region was read from, default the latest.")]
    pub view: Option<String>,

    #[schemars(
        description = "now: how long to watch, 0.2 to 60, default 3. read: longest wait, 0 to 60, until something has changed since the last read and stands still again, default 0. ring: longest wait; leave it out to wait until the user rings."
    )]
    pub seconds: Option<f64>,

    #[schemars(description = "now: stop early once this holds.")]
    pub until: Option<Condition>,

    #[schemars(
        description = "Most images to return, 1 to 12, default 5. The last one shows the final state."
    )]
    pub frames: Option<usize>,

    #[schemars(
        description = "Image size: \"low\" (default), \"normal\" or \"high\" (default for ring)."
    )]
    pub detail: Option<Detail>,
}

#[derive(Clone, Debug)]
pub struct Moment {
    pub at: Duration,
    pub image: EncodedImage,
}

#[derive(Clone, Debug)]
pub struct WindowEvent {
    pub at: Duration,
    pub text: String,
}

#[derive(Clone, Debug, Default)]
pub struct Timeline {
    pub moments: Vec<Moment>,
    pub events: Vec<WindowEvent>,
    pub change_count: usize,
}

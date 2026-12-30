use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};

use crate::screen::{Detail, Frame};

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Include {
    Image,
    Elements,
    Ocr,
    Content,
    Windows,
    Clipboard,
}

#[derive(Clone, Debug)]
pub struct EarlierPicture {
    pub frame: Frame,
    pub step_number: usize,
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LookRequest {
    #[schemars(
        description = "What to look at: \"screen\" (default, the monitor with the active window), \"all\" (every monitor), \"monitor:2\", \"active\" (active window), \"taskbar\" (with the tray icons), a window id like \"w1234\", part of a window title or process name, or an element id like \"e12\"."
    )]
    pub target: Option<String>,

    #[schemars(
        description = "Zoom into [x, y, width, height], in pixels of the image named by view. Small areas are enlarged. Do not combine with target."
    )]
    pub region: Option<[f64; 4]>,

    #[schemars(
        description = "The view region was read from, like \"v3\". Default: the latest view. \"screen\" means raw desktop pixels."
    )]
    pub view: Option<String>,

    #[schemars(
        description = "What to return, default [\"image\"]. elements: buttons, fields and other controls, with ids that act accepts. ocr: text read from the pixels, with positions; use it where elements are missing (canvas, games, remote desktops). content: the full text of a document or field. windows: open windows and monitors. clipboard: its text, files or picture."
    )]
    pub include: Option<Vec<Include>>,

    #[schemars(
        description = "Keep only the elements, ocr lines or content lines that contain this text. For a whole window it also lists elements that are scrolled out of sight."
    )]
    pub find: Option<String>,

    #[schemars(
        description = "content: read on from this character, for a text too long to come back at once."
    )]
    pub start: Option<usize>,

    #[schemars(description = "Image size: \"low\", \"normal\" (default) or \"high\".")]
    pub detail: Option<Detail>,
}

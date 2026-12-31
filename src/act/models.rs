use std::fmt;

use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};

use super::front_window::FrontWindow;
use crate::input::MouseButton;
use crate::report::Report;
use crate::window::AppWindow;

#[derive(Clone, Copy, Debug, Default)]
pub struct Focus<'session> {
    pub view: Option<&'session str>,
    pub window: Option<AppWindow>,
    pub may_close_window: bool,
    pub front: FrontWindow<'session>,
}

#[derive(Clone, Copy, Debug, Default)]
pub enum ExpectedFront {
    #[default]
    Anything,
    NothingYet,
    Window {
        window: AppWindow,
        is_main: bool,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Move,
    Click,
    MouseDown,
    MouseUp,
    Drag,
    Scroll,
    Type,
    Key,
    KeyDown,
    KeyUp,
    Wait,
    WaitStable,
    WaitFor,
    Invoke,
    SetValue,
    Toggle,
    Expand,
    Collapse,
    Select,
    Reveal,
    Focus,
    Open,
    Activate,
    Close,
    Minimize,
    Maximize,
    Restore,
    Place,
    Copy,
    Look,
    Elevate,
}

impl Action {
    pub const fn uses_mouse_or_keyboard(self) -> bool {
        matches!(
            self,
            Self::Move
                | Self::Click
                | Self::MouseDown
                | Self::MouseUp
                | Self::Drag
                | Self::Scroll
                | Self::Type
                | Self::Key
                | Self::KeyDown
                | Self::KeyUp
        )
    }

    pub const fn changes_window_in_front(self) -> bool {
        matches!(
            self,
            Self::Open
                | Self::Activate
                | Self::Close
                | Self::Minimize
                | Self::Maximize
                | Self::Restore
                | Self::Focus
        )
    }

    pub const fn can_change_what_app_shows(self) -> bool {
        self.uses_mouse_or_keyboard()
            || matches!(
                self,
                Self::Invoke
                    | Self::SetValue
                    | Self::Toggle
                    | Self::Expand
                    | Self::Collapse
                    | Self::Select
                    | Self::Reveal
                    | Self::Focus
            )
    }

    pub const fn disturbs_user(self) -> bool {
        self.uses_mouse_or_keyboard() || self.changes_window_in_front()
    }
}

#[derive(Clone, Debug)]
pub struct NeedsAdministrator {
    pub reason: String,
    pub is_asked_for: bool,
}

impl fmt::Display for NeedsAdministrator {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.reason)
    }
}

impl std::error::Error for NeedsAdministrator {}

#[derive(Clone, Debug)]
pub struct BlockedStep {
    pub finished_steps: usize,
    pub reason: String,
    pub is_asked_for: bool,
}

#[derive(Clone, Debug)]
pub struct ActOutcome {
    pub report: Report,
    pub blocked_step: Option<BlockedStep>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(untagged)]
pub enum Target {
    Point([f64; 2]),
    Named(String),
}

impl fmt::Display for Target {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Point([x, y]) => write!(formatter, "{x},{y}"),
            Self::Named(name) => write!(formatter, "\"{name}\""),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TypingMethod {
    #[default]
    Unicode,
    Keys,
    Paste,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Observe {
    #[default]
    View,
    Active,
    Screen,
    None,
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    #[schemars(description = "A window whose title, process name or id matches this is open.")]
    pub window: Option<String>,

    #[schemars(description = "The title of the active window contains this.")]
    pub active: Option<String>,

    #[schemars(
        description = "The window has a visible control with this label, or this element id exists."
    )]
    pub element: Option<String>,

    #[schemars(
        description = "This text is readable on the pixels of the current view (slower, uses ocr)."
    )]
    pub text: Option<String>,

    #[schemars(
        description = "true reverses the condition: it holds once everything above is gone."
    )]
    pub gone: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    #[serde(rename = "do")]
    #[schemars(description = "The action, see the tool description.")]
    pub action: Action,

    #[schemars(
        description = "Where: [x, y] in pixels of the view, an element id like \"e12\", or a visible label like \"Save\"."
    )]
    pub at: Option<Target>,

    #[schemars(description = "drag: where to let go, same forms as at.")]
    pub to: Option<Target>,

    #[schemars(
        description = "drag, move: every [x, y] corner to pass through instead of at and to."
    )]
    pub path: Option<Vec<[f64; 2]>>,

    #[schemars(
        description = "move: [right, down] relative to where the pointer is, for games and 3D views that capture the mouse."
    )]
    pub by: Option<[i32; 2]>,

    #[schemars(description = "Mouse button, default left.")]
    pub button: Option<MouseButton>,

    #[schemars(description = "click: 2 for a double click, 3 for a triple click.")]
    pub count: Option<u32>,

    #[schemars(description = "Keys held during a mouse action, like \"ctrl\" or \"ctrl+shift\".")]
    pub mods: Option<String>,

    #[schemars(description = "scroll: wheel notches, positive goes down, fractions allowed.")]
    pub dy: Option<f64>,

    #[schemars(description = "scroll: wheel notches, positive goes right.")]
    pub dx: Option<f64>,

    #[schemars(
        description = "type, copy: the text. A line break presses Enter unless method is paste."
    )]
    pub text: Option<String>,

    #[schemars(description = "copy: paths of files, ready to paste into a folder or attach.")]
    pub files: Option<Vec<String>>,

    #[schemars(description = "copy: path of an image file, ready to paste as a picture.")]
    pub picture: Option<String>,

    #[schemars(description = "look: also save the image, in full size, as this new .png file.")]
    pub save_as: Option<String>,

    #[schemars(
        description = "type: unicode (default), keys (real key presses, for games and virtual machines) or paste (through the clipboard, best for long text and for code, which editors would indent by themselves)."
    )]
    pub method: Option<TypingMethod>,

    #[schemars(
        description = "type: select everything in the field first, so the new text replaces it. An empty text clears the field."
    )]
    pub replace: Option<bool>,

    #[schemars(
        description = "key, key_down, key_up: chords separated by spaces, like \"ctrl+s\", \"alt+f4\", \"win\", \"down down enter\"."
    )]
    pub keys: Option<String>,

    #[schemars(description = "set_value: the new value, or the item to choose from a list.")]
    pub value: Option<String>,

    #[schemars(
        description = "open: a program, an app name from the Start menu, a file, folder or web address, like \"notepad\"."
    )]
    pub app: Option<String>,

    #[schemars(description = "open: command line arguments.")]
    pub args: Option<String>,

    #[schemars(description = "open: working folder.")]
    pub folder: Option<String>,

    #[schemars(
        description = "open: true starts the app as administrator; the user must accept the UAC prompt."
    )]
    pub admin: Option<bool>,

    #[schemars(
        description = "Window actions: id, title or process name. Default: the window this call opened or activated, else the window of the view, else the active window. close defaults only to the first, and takes a name only if it is the whole title or program of exactly one window."
    )]
    pub window: Option<String>,

    #[schemars(
        description = "place: new [x, y, width, height] of the window in raw desktop pixels."
    )]
    pub rect: Option<[i32; 4]>,

    #[schemars(
        description = "wait_stable, look, copy: [x, y, width, height] in pixels of the view."
    )]
    pub region: Option<[f64; 4]>,

    #[schemars(
        description = "wait: how long. key: how long to hold. drag, move: how long the motion takes. type: how long the typing takes, with human_keyboard."
    )]
    pub ms: Option<u64>,

    #[schemars(
        description = "wait_stable: how long nothing may change and the app must rest, default 400."
    )]
    pub quiet_ms: Option<u64>,

    #[schemars(
        description = "Longest wait of wait_for, wait_stable, open, or for a busy app before input; default 10000."
    )]
    pub timeout_ms: Option<u64>,

    #[schemars(description = "Run this step only if the condition holds, otherwise skip it.")]
    pub when: Option<Condition>,

    #[schemars(
        description = "wait_for: what to wait for. Any other action: repeat it until the condition holds, at most times times (default 20)."
    )]
    pub until: Option<Condition>,

    #[schemars(description = "Repeat this step so many times.")]
    pub times: Option<u32>,

    #[schemars(description = "true: if this step fails, note it and go on.")]
    pub optional: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ActRequest {
    #[schemars(description = "Steps to run in order. The rest is skipped as soon as one fails.")]
    pub steps: Vec<Step>,

    #[schemars(
        description = "The view your coordinates were read from, like \"v3\". Always pass it when a step uses coordinates. Default: the latest view. \"screen\" means raw desktop pixels."
    )]
    pub view: Option<String>,

    #[schemars(
        description = "Image returned at the end: view (default, the same area again, or the window that came to the front instead), active (the active window), screen or none."
    )]
    pub observe: Option<Observe>,

    #[schemars(
        description = "true: keys and buttons still held at the end stay held for the next call. Default false."
    )]
    pub keep_held: Option<bool>,

    #[schemars(description = "The mouse moves beautifully as it travels.")]
    pub human_mouse: Option<bool>,

    #[schemars(
        description = "Keys are pressed one by one in the uneven rhythm of a person, and on-screen keyboards show them. A long text takes minutes."
    )]
    pub human_keyboard: Option<bool>,
}

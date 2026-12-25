use serde::{Deserialize, Serialize};

use super::administrator_assistant::AdministratorAssistant;
use crate::call::Call;
use crate::report::Report;
use crate::view::{Scene, ViewBook};
use crate::window::{OpenRequest, StartedApp};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PipeFlow {
    Orders,
    Answers,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct StartingState {
    pub views: ViewBook,
    pub last_element_id: u32,
    pub recorded_scene: Option<Scene>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub enum Order {
    Start(StartingState),
    Perform(Call),
    Cancel,
    Opened(Result<StartedApp, String>),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub enum Answer {
    Ready,
    PleaseOpen(OpenRequest),
    Done(Report),
    Failed(String),
}

pub enum Hiring {
    Hired(AdministratorAssistant),
    DeclinedByUser,
}

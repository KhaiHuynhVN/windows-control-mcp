use serde::{Deserialize, Serialize};

use crate::act::ActRequest;
use crate::look::LookRequest;
use crate::ring::RingToAnswer;
use crate::watch::WatchRequest;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub enum Call {
    Look(LookRequest),
    Act {
        request: ActRequest,
        steps_done_before: usize,
    },
    Watch(WatchRequest),
    AnswerRing(Box<RingToAnswer>),
}

impl Call {
    pub fn without_first_steps(&self, finished_steps: usize) -> Self {
        match self {
            Self::Act { request, .. } => Self::Act {
                request: request.clone(),
                steps_done_before: finished_steps,
            },
            other => other.clone(),
        }
    }
}

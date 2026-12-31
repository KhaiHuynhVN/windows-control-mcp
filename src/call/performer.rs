use anyhow::Result;

use super::models::Call;
use crate::act::{ActOutcome, ActSession};
use crate::desktop::Desktop;
use crate::look::Looker;
use crate::ring::RingTeller;
use crate::watch::Watcher;

pub struct Performer;

impl Performer {
    pub fn perform(
        desktop: &mut Desktop,
        call: &Call,
        is_cancelled: impl Fn() -> bool + Send + 'static,
    ) -> Result<ActOutcome> {
        let report = match call {
            Call::Act {
                request,
                steps_done_before,
            } => return ActSession::run(desktop, request, *steps_done_before, is_cancelled),
            Call::Look(request) => Looker::look(desktop, request)?,
            Call::Watch(request) => Watcher::watch(desktop, request, is_cancelled)?,
            Call::AnswerRing(ring) => RingTeller::tell(desktop, ring),
        };
        Ok(ActOutcome {
            report,
            blocked_step: None,
        })
    }
}

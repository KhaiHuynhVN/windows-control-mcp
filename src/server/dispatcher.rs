use anyhow::{Context, Result, anyhow};

use crate::act::{ActOutcome, BlockedStep};
use crate::assistant::{AdministratorAssistant, Hiring, StartingState};
use crate::call::{Call, Performer};
use crate::desktop::Desktop;
use crate::report::Report;
use crate::window::AppLauncher;

pub struct Dispatcher {
    desktop: Desktop,
    assistant: Option<AdministratorAssistant>,
    has_user_declined: bool,
}

impl Dispatcher {
    pub fn new() -> Result<Self> {
        Ok(Self {
            desktop: Desktop::new(Box::new(AppLauncher::open))?,
            assistant: None,
            has_user_declined: false,
        })
    }

    pub fn handle(
        &mut self,
        call: &Call,
        is_cancelled: impl Fn() -> bool + Clone + Send + 'static,
    ) -> Result<Report> {
        if self.assistant.is_some() {
            return self.delegate(call, is_cancelled);
        }
        let outcome = Performer::perform(&mut self.desktop, call, is_cancelled.clone())?;
        let ActOutcome {
            mut report,
            blocked_step: Some(blocked_step),
        } = outcome
        else {
            return Ok(outcome.report);
        };
        if let Err(error) = self.hire(&blocked_step) {
            report.add_text(format!(
                "STOPPED at step {}: {error:#}",
                blocked_step.finished_steps + 1
            ));
            return Ok(report);
        }
        report.add_text(
            "administrator rights are on from here until this server stops; tell the user if they did not expect it",
        );
        let rest = call.without_first_steps(blocked_step.finished_steps);
        report.append(self.delegate(&rest, is_cancelled)?);
        Ok(report)
    }

    pub fn release_held_input(&mut self) {
        self.desktop.input.release_everything();
    }

    fn hire(&mut self, blocked_step: &BlockedStep) -> Result<()> {
        if self.has_user_declined && !blocked_step.is_asked_for {
            return Err(anyhow!(
                "{}; the user declined administrator rights before, so ask them first, then use do=elevate to show the UAC prompt again",
                blocked_step.reason
            ));
        }
        let state = StartingState {
            views: self.desktop.views.clone(),
            last_element_id: self.desktop.elements.last_id(),
            recorded_scene: self
                .desktop
                .recording
                .as_ref()
                .map(|recording| recording.scene.clone()),
        };
        match AdministratorAssistant::hire(state).with_context(|| blocked_step.reason.clone())? {
            Hiring::Hired(assistant) => {
                self.assistant = Some(assistant);
                self.desktop.recording = None;
                self.has_user_declined = false;
                Ok(())
            }
            Hiring::DeclinedByUser => {
                self.has_user_declined = true;
                Err(anyhow!(
                    "{}; the user did not accept the UAC prompt",
                    blocked_step.reason
                ))
            }
        }
    }

    fn delegate(&mut self, call: &Call, is_cancelled: impl Fn() -> bool) -> Result<Report> {
        let assistant = self
            .assistant
            .as_mut()
            .context("the administrator helper is gone")?;
        match assistant.perform(call, is_cancelled) {
            Ok(answer) => answer.map_err(|reason| anyhow!(reason)),
            Err(error) => {
                self.assistant = None;
                Err(error.context(
                    "administrator rights are off again; take a new look and call act once more",
                ))
            }
        }
    }
}

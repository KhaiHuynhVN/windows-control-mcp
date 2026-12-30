use std::env;
use std::fs::File;
use std::process;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use windows::Win32::Foundation::ERROR_CANCELLED;
use windows::core::{Error, GUID};

use super::helpers::is_windows_error;
use super::models::{Answer, Hiring, Order, PipeFlow, StartingState};
use super::opening_helper::OpeningHelper;
use super::pipe::Pipe;
use crate::call::Call;
use crate::report::Report;
use crate::window::AppLauncher;

pub struct AdministratorAssistant {
    orders: File,
    answers: Receiver<Answer>,
}

impl AdministratorAssistant {
    pub const LAUNCH_FLAG: &'static str = "--administrator-assistant";
    const LONGEST_START: Duration = Duration::from_secs(20);
    const CANCEL_CHECK_INTERVAL: Duration = Duration::from_millis(30);

    pub fn hire(state: StartingState) -> Result<Hiring> {
        let secret = GUID::new().context("Windows could not make a random name")?;
        let name = format!("windows-control-mcp-{secret:?}");
        let orders = Pipe::create(&name, PipeFlow::Orders)?;
        let answers = Pipe::create(&name, PipeFlow::Answers)?;
        let program = env::current_exe().context("this program does not know its own file")?;
        let arguments = format!("{} {name} {}", Self::LAUNCH_FLAG, process::id());
        if let Err(error) = AppLauncher::start_hidden_as_administrator(&program, arguments) {
            return if Self::is_refusal(&error) {
                Ok(Hiring::DeclinedByUser)
            } else {
                Err(error.context("the administrator helper could not start"))
            };
        }
        let deadline = Instant::now() + Self::LONGEST_START;
        let orders = orders.wait_for_same_program(deadline)?;
        let answers = Self::listen(answers.wait_for_same_program(deadline)?);
        let mut assistant = Self { orders, answers };
        Pipe::send(&mut assistant.orders, &Order::Start(state))?;
        match assistant.answers.recv_timeout(Self::LONGEST_START) {
            Ok(Answer::Ready) => Ok(Hiring::Hired(assistant)),
            Ok(Answer::Failed(reason)) => bail!("the administrator helper failed: {reason}"),
            _ => bail!("the administrator helper did not get ready"),
        }
    }

    pub fn perform(
        &mut self,
        call: &Call,
        is_cancelled: impl Fn() -> bool,
    ) -> Result<Result<Report, String>> {
        Pipe::send(&mut self.orders, &Order::Perform(call.clone()))?;
        let mut has_passed_on_cancel = false;
        loop {
            match self.answers.recv_timeout(Self::CANCEL_CHECK_INTERVAL) {
                Ok(Answer::Done(report)) => return Ok(Ok(report)),
                Ok(Answer::Failed(reason)) => return Ok(Err(reason)),
                Ok(Answer::PleaseOpen(request)) => {
                    let outcome =
                        OpeningHelper::open(&request).map_err(|error| format!("{error:#}"));
                    Pipe::send(&mut self.orders, &Order::Opened(outcome))?;
                }
                Ok(Answer::Ready) => {}
                Err(RecvTimeoutError::Timeout) => {
                    if !has_passed_on_cancel && is_cancelled() {
                        Pipe::send(&mut self.orders, &Order::Cancel)?;
                        has_passed_on_cancel = true;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(anyhow!("the administrator helper stopped"));
                }
            }
        }
    }

    fn listen(answers: File) -> Receiver<Answer> {
        let (forward, received) = mpsc::channel();
        thread::spawn(move || {
            Pipe::messages::<Answer>(answers).try_for_each(|answer| forward.send(answer))
        });
        received
    }

    fn is_refusal(error: &anyhow::Error) -> bool {
        error
            .downcast_ref::<Error>()
            .is_some_and(|error| is_windows_error(error, ERROR_CANCELLED))
    }
}

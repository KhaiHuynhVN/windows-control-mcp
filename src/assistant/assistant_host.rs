use std::fs::File;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};

use super::models::{Answer, Order, PipeFlow, StartingState};
use super::pipe::Pipe;
use crate::call::{Call, Performer};
use crate::desktop::{Desktop, Opener};
use crate::watch::Recording;
use crate::window::{AppLauncher, StartedApp};

pub struct AssistantHost;

impl AssistantHost {
    const LONGEST_OPENING: Duration = Duration::from_secs(30);

    pub fn run(name: &str, employer: u32) -> Result<()> {
        let orders = Pipe::join(name, PipeFlow::Orders, employer)?;
        let answers = Arc::new(Mutex::new(Pipe::join(name, PipeFlow::Answers, employer)?));
        let is_call_cancelled = Arc::new(AtomicBool::new(false));
        let (forward_work, work) = mpsc::channel();
        let (forward_opened, opened) = mpsc::channel();
        let cancel_flag = Arc::clone(&is_call_cancelled);
        thread::spawn(move || {
            Self::sort_orders(orders, &forward_work, &forward_opened, &cancel_flag);
        });
        let outcome = Self::serve(&work, opened, &answers, &is_call_cancelled);
        if let Err(error) = &outcome {
            let _ = Self::answer(&answers, &Answer::Failed(format!("{error:#}")));
        }
        outcome
    }

    fn sort_orders(
        orders: File,
        work: &Sender<Order>,
        opened: &Sender<Result<StartedApp, String>>,
        is_call_cancelled: &AtomicBool,
    ) {
        for order in Pipe::messages::<Order>(orders) {
            let is_passed_on = match order {
                Order::Cancel => {
                    is_call_cancelled.store(true, Ordering::SeqCst);
                    true
                }
                Order::Opened(outcome) => opened.send(outcome).is_ok(),
                work_order => work.send(work_order).is_ok(),
            };
            if !is_passed_on {
                break;
            }
        }
        is_call_cancelled.store(true, Ordering::SeqCst);
    }

    fn serve(
        work: &Receiver<Order>,
        opened: Receiver<Result<StartedApp, String>>,
        answers: &Arc<Mutex<File>>,
        is_call_cancelled: &Arc<AtomicBool>,
    ) -> Result<()> {
        let mut desktop = Desktop::new(Self::opener(Arc::clone(answers), opened))?;
        let Ok(Order::Start(state)) = work.recv() else {
            bail!("the first order was not to start");
        };
        Self::take_over(&mut desktop, state);
        Self::answer(answers, &Answer::Ready)?;
        for order in work {
            let Order::Perform(call) = order else {
                continue;
            };
            is_call_cancelled.store(false, Ordering::SeqCst);
            let answer = Self::perform(&mut desktop, &call, Arc::clone(is_call_cancelled));
            Self::answer(answers, &answer)?;
        }
        desktop.input.release_everything();
        Ok(())
    }

    fn take_over(desktop: &mut Desktop, state: StartingState) {
        desktop.views = state.views;
        desktop.elements.continue_after(state.last_element_id);
        desktop.recording = state.recorded_scene.map(Recording::start);
    }

    fn perform(desktop: &mut Desktop, call: &Call, is_call_cancelled: Arc<AtomicBool>) -> Answer {
        let outcome = Performer::perform(desktop, call, move || {
            is_call_cancelled.load(Ordering::SeqCst)
        });
        match outcome {
            Ok(outcome) => Answer::Done(outcome.report),
            Err(error) => Answer::Failed(format!("{error:#}")),
        }
    }

    fn opener(answers: Arc<Mutex<File>>, opened: Receiver<Result<StartedApp, String>>) -> Opener {
        Box::new(move |request| {
            if request.as_administrator {
                return AppLauncher::open(request);
            }
            Self::answer(&answers, &Answer::PleaseOpen(request.clone()))?;
            opened
                .recv_timeout(Self::LONGEST_OPENING)
                .context("the app was not opened in time")?
                .map_err(|failure| anyhow!(failure))
        })
    }

    fn answer(answers: &Mutex<File>, answer: &Answer) -> Result<()> {
        let mut file = answers.lock().unwrap_or_else(PoisonError::into_inner);
        Pipe::send(&mut file, answer)
    }
}

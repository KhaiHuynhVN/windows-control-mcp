use std::env;
use std::fs::File;
use std::path::Path;
use std::process;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, ensure};
use windows::core::GUID;

use super::models::PipeFlow;
use super::pipe::Pipe;
use crate::window::{AppLauncher, Explorer, OpenRequest, StartedApp};

pub struct OpeningHelper;

impl OpeningHelper {
    pub const LAUNCH_FLAG: &'static str = "--open-for";
    const MARK_OF_DOWNLOAD: &'static str = ":Zone.Identifier";
    const LONGEST_START: Duration = Duration::from_secs(5);
    const LONGEST_OPENING: Duration = Duration::from_secs(30);

    pub fn open(request: &OpenRequest) -> Result<StartedApp> {
        Self::hire().map_or_else(
            |_| AppLauncher::open(request),
            |(orders, answers)| Self::ask(orders, answers, request),
        )
    }

    pub fn run(name: &str, employer: u32) -> Result<()> {
        let orders = Pipe::join(name, PipeFlow::Orders, employer)?;
        let mut answers = Pipe::join(name, PipeFlow::Answers, employer)?;
        let request: OpenRequest = Pipe::messages(orders)
            .next()
            .context("the server did not say what to open")?;
        let outcome = AppLauncher::open(&request).map_err(|error| format!("{error:#}"));
        Pipe::send(&mut answers, &outcome)
    }

    fn hire() -> Result<(File, File)> {
        let secret = GUID::new().context("Windows could not make a random name")?;
        let name = format!("windows-control-mcp-{secret:?}");
        let orders = Pipe::create(&name, PipeFlow::Orders)?;
        let answers = Pipe::create(&name, PipeFlow::Answers)?;
        let program = env::current_exe().context("this program does not know its own file")?;
        ensure!(
            !Self::would_windows_ask_before_starting(&program),
            "Windows asks the user before Explorer starts a downloaded program"
        );
        let folder = env::current_dir().context("this program has no working folder")?;
        let arguments = format!("{} {name} {}", Self::LAUNCH_FLAG, process::id());
        Explorer::start_hidden(&program, &arguments, &folder)
            .context("Explorer did not start the opening helper")?;
        let deadline = Instant::now() + Self::LONGEST_START;
        Ok((
            orders.wait_for_same_program(deadline)?,
            answers.wait_for_same_program(deadline)?,
        ))
    }

    fn would_windows_ask_before_starting(program: &Path) -> bool {
        let mut mark_of_download = program.as_os_str().to_owned();
        mark_of_download.push(Self::MARK_OF_DOWNLOAD);
        File::open(mark_of_download).is_ok()
    }

    fn ask(mut orders: File, answers: File, request: &OpenRequest) -> Result<StartedApp> {
        Pipe::send(&mut orders, request)?;
        let (forward, received) = mpsc::channel();
        thread::spawn(move || {
            Pipe::messages::<Result<StartedApp, String>>(answers)
                .next()
                .map(|outcome| forward.send(outcome))
        });
        received
            .recv_timeout(Self::LONGEST_OPENING)
            .context("the app was not opened in time")?
            .map_err(|failure| anyhow!(failure))
    }
}

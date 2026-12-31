mod act;
mod assistant;
mod call;
mod clipboard;
mod desktop;
mod element;
mod geometry;
mod input;
mod look;
mod ocr;
mod overlay;
mod pointer;
mod prompter;
mod report;
mod ring;
mod screen;
mod server;
mod text;
mod view;
mod watch;
mod window;

use std::env;

use anyhow::{Context, Result};
use rmcp::ServiceExt;
use rmcp::transport::stdio;
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

use crate::assistant::{AdministratorAssistant, AssistantHost, OpeningHelper};
use crate::input::UserGuard;
use crate::server::DesktopServer;

fn main() -> Result<()> {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
            .context("the process could not opt into real screen pixels")?;
        CoIncrementMTAUsage().context("COM is not available")?;
    }
    let arguments: Vec<String> = env::args().skip(1).collect();
    match arguments.as_slice() {
        [flag, name, employer] if flag == OpeningHelper::LAUNCH_FLAG => {
            OpeningHelper::run(name, process_id_in(employer)?)
        }
        [flag, name, employer] if flag == AdministratorAssistant::LAUNCH_FLAG => {
            let _hotkey = UserGuard::listen_for_hotkey()?;
            AssistantHost::run(name, process_id_in(employer)?)
        }
        _ => {
            let _hotkey = UserGuard::listen_for_hotkey()?;
            serve_over_stdio()
        }
    }
}

fn process_id_in(argument: &str) -> Result<u32> {
    argument
        .parse()
        .context("the process id of the server is not a number")
}

#[tokio::main]
async fn serve_over_stdio() -> Result<()> {
    let server = DesktopServer::new()?;
    let service = server.clone().serve(stdio()).await?;
    let outcome = service.waiting().await;
    server.release_held_input();
    outcome?;
    Ok(())
}

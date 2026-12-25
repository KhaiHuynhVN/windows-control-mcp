use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use serde::Serialize;
use serde::de::DeserializeOwned;
use windows::Win32::Foundation::{ERROR_PIPE_CONNECTED, HANDLE};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, PIPE_ACCESS_OUTBOUND,
    SECURITY_IDENTIFICATION,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, GetNamedPipeServerProcessId,
    PIPE_NOWAIT, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
    SetNamedPipeHandleState,
};
use windows::core::{Error, HSTRING};

use super::helpers::is_windows_error;
use super::models::PipeFlow;
use crate::window::ProcessInspector;

pub struct Pipe {
    handle: OwnedHandle,
}

impl Pipe {
    const BUFFER_SIZE: u32 = 65_536;
    const CONNECTION_CHECK_INTERVAL: Duration = Duration::from_millis(20);

    pub fn create(name: &str, flow: PipeFlow) -> Result<Self> {
        let direction = match flow {
            PipeFlow::Orders => PIPE_ACCESS_OUTBOUND,
            PipeFlow::Answers => PIPE_ACCESS_DUPLEX,
        };
        let handle = unsafe {
            CreateNamedPipeW(
                &HSTRING::from(Self::path(name, flow)),
                direction | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                Self::BUFFER_SIZE,
                Self::BUFFER_SIZE,
                0,
                None,
            )
        };
        if handle.is_invalid() {
            return Err(Error::from_thread())
                .context("Windows could not create the link to the administrator helper");
        }
        Ok(Self {
            handle: unsafe { OwnedHandle::from_raw_handle(handle.0) },
        })
    }

    pub fn wait_for_same_program(self, deadline: Instant) -> Result<File> {
        let handle = HANDLE(self.handle.as_raw_handle());
        loop {
            let Err(error) = (unsafe { ConnectNamedPipe(handle, None) }) else {
                continue;
            };
            if is_windows_error(&error, ERROR_PIPE_CONNECTED) {
                break;
            }
            ensure!(
                Instant::now() < deadline,
                "the administrator helper did not start in time"
            );
            thread::sleep(Self::CONNECTION_CHECK_INTERVAL);
        }
        let mut visitor = 0;
        unsafe { GetNamedPipeClientProcessId(handle, &mut visitor) }
            .context("the program at the other end is unknown")?;
        ensure!(
            ProcessInspector::runs_same_program_as_this(visitor),
            "another program answered instead of the administrator helper"
        );
        unsafe {
            SetNamedPipeHandleState(handle, Some(&(PIPE_READMODE_BYTE | PIPE_WAIT)), None, None)
        }
        .context("the link to the administrator helper failed")?;
        Ok(File::from(self.handle))
    }

    pub fn join(name: &str, flow: PipeFlow, expected_owner: u32) -> Result<File> {
        let file = OpenOptions::new()
            .read(flow == PipeFlow::Orders)
            .write(flow == PipeFlow::Answers)
            .security_qos_flags(SECURITY_IDENTIFICATION.0)
            .open(Self::path(name, flow))
            .context("the server that asked for help is gone")?;
        if flow == PipeFlow::Orders {
            let mut owner = 0;
            unsafe { GetNamedPipeServerProcessId(HANDLE(file.as_raw_handle()), &mut owner) }
                .context("the program that asked for help is unknown")?;
            ensure!(
                owner == expected_owner && ProcessInspector::runs_same_program_as_this(owner),
                "another program pretends to be the server"
            );
        }
        Ok(file)
    }

    pub fn send(file: &mut File, message: &impl Serialize) -> Result<()> {
        let mut line = serde_json::to_vec(message).context("a message could not be written")?;
        line.push(b'\n');
        file.write_all(&line)
            .context("the other end of the link is gone")
    }

    pub fn messages<T: DeserializeOwned>(file: File) -> impl Iterator<Item = T> {
        BufReader::with_capacity(Self::BUFFER_SIZE as usize, file)
            .lines()
            .map_while(|line| serde_json::from_str(&line.ok()?).ok())
    }

    fn path(name: &str, flow: PipeFlow) -> String {
        let end = match flow {
            PipeFlow::Orders => "orders",
            PipeFlow::Answers => "answers",
        };
        format!(r"\\.\pipe\{name}-{end}")
    }
}

use std::collections::HashMap;
use std::path::Path;

use windows::Wdk::System::Threading::{NtQueryInformationProcess, PROCESSINFOCLASS};
use windows::Win32::Foundation::{CloseHandle, E_ACCESSDENIED, FILETIME, HANDLE, WAIT_TIMEOUT};
use windows::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_MANDATORY_LABEL,
    TOKEN_QUERY, TokenIntegrityLevel,
};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessTimes, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW,
    WaitForSingleObject,
};
use windows::core::{PWSTR, Result};

use super::models::ProcessInfo;

#[derive(Default)]
pub struct ProcessInspector {
    known: HashMap<u32, ProcessInfo>,
}

impl ProcessInspector {
    const LONGEST_PATH: usize = 1024;
    const PROCESS_CONSOLE_HOST: PROCESSINFOCLASS = PROCESSINFOCLASS(49);
    const FLAGS_BESIDE_CONSOLE_HOST: usize = 3;
    const INTEGRITY_OF_ADMINISTRATORS: u32 = 0x3000;
    const ROOM_FOR_INTEGRITY_LABEL: usize = 8;

    pub fn describe(&mut self, process_id: u32) -> ProcessInfo {
        self.known
            .entry(process_id)
            .or_insert_with(|| Self::inspect(process_id))
            .clone()
    }

    pub fn this_process_runs_as_administrator() -> bool {
        Self::has_integrity_of_administrator(unsafe { GetCurrentProcess() }).unwrap_or(false)
    }

    pub fn take_program_name(process: HANDLE) -> Option<String> {
        if process.is_invalid() {
            return None;
        }
        let name = Self::file_name(process);
        unsafe {
            let _ = CloseHandle(process);
        }
        name
    }

    pub fn file_time_now() -> u64 {
        Self::as_number(unsafe { GetSystemTimeAsFileTime() })
    }

    pub fn start_time(process_id: u32) -> Option<u64> {
        let [mut started, mut ended, mut in_kernel, mut in_program] = [FILETIME::default(); 4];
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id).ok()?;
            let times = GetProcessTimes(
                process,
                &mut started,
                &mut ended,
                &mut in_kernel,
                &mut in_program,
            );
            let _ = CloseHandle(process);
            times.ok()?;
        }
        Some(Self::as_number(started))
    }

    pub fn is_running(process_id: u32) -> bool {
        unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, process_id) }.is_ok_and(|process| unsafe {
            let is_running = WaitForSingleObject(process, 0) == WAIT_TIMEOUT;
            let _ = CloseHandle(process);
            is_running
        })
    }

    pub fn program_path(process_id: u32) -> Option<String> {
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id).ok()?;
            let path = Self::path(process);
            let _ = CloseHandle(process);
            path
        }
    }

    pub fn console_host(process_id: u32) -> Option<u32> {
        let mut answer = 0usize;
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id).ok()?;
            let status = NtQueryInformationProcess(
                process,
                Self::PROCESS_CONSOLE_HOST,
                (&raw mut answer).cast(),
                size_of_val(&answer) as u32,
                std::ptr::null_mut(),
            );
            let _ = CloseHandle(process);
            status.ok().ok()?;
        }
        u32::try_from(answer & !Self::FLAGS_BESIDE_CONSOLE_HOST)
            .ok()
            .filter(|&host| host != 0)
    }

    pub fn runs_same_program_as_this(process_id: u32) -> bool {
        let program = Self::program_path(process_id);
        program.is_some() && program == Self::path(unsafe { GetCurrentProcess() })
    }

    fn as_number(time: FILETIME) -> u64 {
        u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime)
    }

    fn inspect(process_id: u32) -> ProcessInfo {
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id) }.map_or_else(
            |_| ProcessInfo {
                name: format!("process {process_id}"),
                runs_as_administrator: true,
            },
            |process| {
                let info = ProcessInfo {
                    name: Self::file_name(process)
                        .unwrap_or_else(|| format!("process {process_id}")),
                    runs_as_administrator: Self::has_integrity_of_administrator(process)
                        .unwrap_or_else(|error| error.code() == E_ACCESSDENIED),
                };
                unsafe {
                    let _ = CloseHandle(process);
                }
                info
            },
        )
    }

    fn file_name(process: HANDLE) -> Option<String> {
        Path::new(&Self::path(process)?)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
    }

    fn path(process: HANDLE) -> Option<String> {
        let mut buffer = [0u16; Self::LONGEST_PATH];
        let mut length = buffer.len() as u32;
        unsafe {
            QueryFullProcessImageNameW(
                process,
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &mut length,
            )
        }
        .ok()?;
        Some(String::from_utf16_lossy(&buffer[..length as usize]))
    }

    fn has_integrity_of_administrator(process: HANDLE) -> Result<bool> {
        let mut token = HANDLE::default();
        let mut label = [0u64; Self::ROOM_FOR_INTEGRITY_LABEL];
        let mut returned_length = 0;
        unsafe {
            OpenProcessToken(process, TOKEN_QUERY, &mut token)?;
            let queried = GetTokenInformation(
                token,
                TokenIntegrityLevel,
                Some(label.as_mut_ptr().cast()),
                size_of_val(&label) as u32,
                &mut returned_length,
            );
            let _ = CloseHandle(token);
            queried?;
            let sid = (*label.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
            let part_count = u32::from(*GetSidSubAuthorityCount(sid));
            Ok(*GetSidSubAuthority(sid, part_count - 1) >= Self::INTEGRITY_OF_ADMINISTRATORS)
        }
    }
}

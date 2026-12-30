use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};

use super::child_windows::ChildWindows;
use super::models::{RunningProcess, WindowId};
use super::process_inspector::ProcessInspector;

pub struct AppProcesses;

impl AppProcesses {
    pub fn of(window: WindowId) -> Vec<u32> {
        let running = Self::running();
        let mut found = ChildWindows::owner_processes(window.handle());
        let mut searched_count = 0;
        while let Some(&process_id) = found.get(searched_count) {
            let new_copies: Vec<u32> = Self::copies_started_by(process_id, &running)
                .into_iter()
                .filter(|copy| !found.contains(copy))
                .collect();
            found.extend(new_copies);
            searched_count += 1;
        }
        found
    }

    fn copies_started_by(process_id: u32, running: &[RunningProcess]) -> Vec<u32> {
        let Some(starter) = running.iter().find(|process| process.id == process_id) else {
            return Vec::new();
        };
        let namesakes: Vec<u32> = running
            .iter()
            .filter(|process| {
                process.parent_id == starter.id
                    && process.id != starter.id
                    && process.program_name == starter.program_name
            })
            .map(|process| process.id)
            .collect();
        if namesakes.is_empty() {
            return namesakes;
        }
        let program = ProcessInspector::program_path(starter.id);
        namesakes
            .into_iter()
            .filter(|&namesake| {
                program.is_some() && ProcessInspector::program_path(namesake) == program
            })
            .collect()
    }

    pub fn running() -> Vec<RunningProcess> {
        let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
            return Vec::new();
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let first = unsafe { Process32FirstW(snapshot, &mut entry) }
            .is_ok()
            .then(|| Self::describe(&entry));
        let processes = std::iter::successors(first, |_| {
            unsafe { Process32NextW(snapshot, &mut entry) }
                .is_ok()
                .then(|| Self::describe(&entry))
        })
        .collect();
        unsafe {
            let _ = CloseHandle(snapshot);
        }
        processes
    }

    fn describe(entry: &PROCESSENTRY32W) -> RunningProcess {
        let name_length = entry
            .szExeFile
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(entry.szExeFile.len());
        RunningProcess {
            id: entry.th32ProcessID,
            parent_id: entry.th32ParentProcessID,
            program_name: String::from_utf16_lossy(&entry.szExeFile[..name_length]),
        }
    }
}

use std::arch::x86_64::_rdtsc;
use std::time::Instant;

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::System::WindowsProgramming::QueryProcessCycleTime;

use super::app_processes::AppProcesses;
use super::models::{WindowId, WorkReading};

pub struct WorkReader;

impl WorkReader {
    pub fn read_app_of(window: WindowId) -> WorkReading {
        Self::read(AppProcesses::of(window))
    }

    pub fn read_again(earlier: &WorkReading) -> WorkReading {
        Self::read(earlier.cycles_by_process.keys().copied())
    }

    fn read(process_ids: impl IntoIterator<Item = u32>) -> WorkReading {
        WorkReading {
            cycles_by_process: process_ids
                .into_iter()
                .filter_map(|process_id| Some((process_id, Self::cycles_used_by(process_id)?)))
                .collect(),
            processor_clock: unsafe { _rdtsc() },
            taken_at: Instant::now(),
        }
    }

    fn cycles_used_by(process_id: u32) -> Option<u64> {
        let mut cycles = 0;
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id).ok()?;
            let is_read = QueryProcessCycleTime(process, &mut cycles).is_ok();
            let _ = CloseHandle(process);
            is_read.then_some(cycles)
        }
    }
}

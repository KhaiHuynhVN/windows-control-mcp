use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use windows::Win32::System::Diagnostics::Debug::IMAGE_SUBSYSTEM_WINDOWS_CUI;

use super::app_processes::AppProcesses;
use super::child_windows::ChildWindows;
use super::models::{ConsoleFamily, RunningProcess, WindowId};
use super::process_inspector::ProcessInspector;

#[derive(Default)]
pub struct ConsoleCommands {
    processes_before_act: HashSet<u32>,
    commands_that_outlasted_a_wait: HashSet<u32>,
    is_console_program: HashMap<String, bool>,
}

impl ConsoleCommands {
    const PLACE_OF_HEADER_ADDRESS: u64 = 0x3C;
    const SUBSYSTEM_WITHIN_HEADER: u64 = 0x5C;

    pub fn begin_act(&mut self) {
        self.processes_before_act = AppProcesses::running()
            .into_iter()
            .map(|process| process.id)
            .collect();
        self.commands_that_outlasted_a_wait
            .retain(|command| self.processes_before_act.contains(command));
    }

    pub fn has_new_one_running_in(&mut self, window: WindowId) -> bool {
        self.running_in(window).iter().any(|command| {
            !self.processes_before_act.contains(&command.id)
                && !self.commands_that_outlasted_a_wait.contains(&command.id)
        })
    }

    pub fn has_any_running_in(&mut self, window: WindowId) -> bool {
        !self.running_since_agent_came(window).is_empty()
    }

    pub fn stop_waiting_for_those_in(&mut self, window: WindowId) -> Option<String> {
        let commands = self.running_since_agent_came(window);
        self.commands_that_outlasted_a_wait
            .extend(commands.iter().map(|command| command.id));
        let mut names: Vec<String> = commands
            .into_iter()
            .map(|command| command.program_name)
            .collect();
        names.dedup();
        (!names.is_empty()).then(|| names.join(", "))
    }

    fn running_since_agent_came(&mut self, window: WindowId) -> Vec<RunningProcess> {
        let mut commands = self.running_in(window);
        commands.retain(|command| {
            !self.processes_before_act.contains(&command.id)
                || self.commands_that_outlasted_a_wait.contains(&command.id)
        });
        commands
    }

    fn running_in(&mut self, window: WindowId) -> Vec<RunningProcess> {
        let running = AppProcesses::running();
        let owners = ChildWindows::owner_processes(window.handle());
        let mut roots = owners.clone();
        roots.extend(ChildWindows::shells_in_terminal(window.handle()));
        let mut family = self.family_of(&roots, &running);
        if family.shells.is_empty() {
            let detached_shells = self.shells_detached_from(&owners, &running);
            family = self.family_of(&detached_shells, &running);
        }
        let mut commands = family.commands;
        commands.extend(Self::commands_detached_from(&family.shells, &running));
        commands
    }

    fn family_of(&mut self, roots: &[u32], running: &[RunningProcess]) -> ConsoleFamily {
        let mut unexplored: Vec<RunningProcess> = running
            .iter()
            .filter(|process| roots.contains(&process.id))
            .cloned()
            .collect();
        let mut explored = HashSet::new();
        let mut family = ConsoleFamily::default();
        while let Some(parent) = unexplored.pop() {
            if !explored.insert(parent.id) {
                continue;
            }
            let is_shell = self.is_console_program(parent.id);
            running
                .iter()
                .filter(|process| process.parent_id == parent.id)
                .for_each(|child| {
                    let is_shell_copy = child.program_name == parent.program_name
                        && running.iter().any(|process| process.parent_id == child.id);
                    if is_shell && !is_shell_copy && self.is_console_program(child.id) {
                        family.commands.push(child.clone());
                    } else {
                        unexplored.push(child.clone());
                    }
                });
            if is_shell {
                family.shells.push(parent);
            }
        }
        family
    }

    fn shells_detached_from(&mut self, owners: &[u32], running: &[RunningProcess]) -> Vec<u32> {
        owners
            .iter()
            .filter_map(|&owner| {
                let owner_started_at = ProcessInspector::start_time(owner)?;
                let folder = Self::folder_of(owner)?;
                Self::detached(running)
                    .filter(|process| Self::folder_of(process.id).as_ref() == Some(&folder))
                    .filter(|process| self.is_console_program(process.id))
                    .filter_map(|process| {
                        Some((ProcessInspector::start_time(process.id)?, process.id))
                    })
                    .filter(|&(started_at, _)| started_at >= owner_started_at)
                    .min()
                    .map(|(_, process_id)| process_id)
            })
            .collect()
    }

    fn commands_detached_from(
        shells: &[RunningProcess],
        running: &[RunningProcess],
    ) -> Vec<RunningProcess> {
        let consoles: HashSet<u32> = shells
            .iter()
            .filter_map(|shell| ProcessInspector::console_host(shell.id))
            .collect();
        Self::detached(running)
            .filter(|process| !shells.iter().any(|shell| shell.id == process.id))
            .filter(|process| {
                ProcessInspector::console_host(process.id)
                    .is_some_and(|console| consoles.contains(&console))
            })
            .cloned()
            .collect()
    }

    fn detached(running: &[RunningProcess]) -> impl Iterator<Item = &RunningProcess> {
        let ids: HashSet<u32> = running.iter().map(|process| process.id).collect();
        running
            .iter()
            .filter(move |process| !ids.contains(&process.parent_id))
    }

    fn folder_of(process_id: u32) -> Option<PathBuf> {
        let program = ProcessInspector::program_path(process_id)?;
        Some(Path::new(&program).parent()?.to_owned())
    }

    fn is_console_program(&mut self, process_id: u32) -> bool {
        ProcessInspector::program_path(process_id).is_some_and(|path| {
            *self
                .is_console_program
                .entry(path)
                .or_insert_with_key(|path| {
                    Self::subsystem_of(path)
                        .is_ok_and(|subsystem| subsystem == IMAGE_SUBSYSTEM_WINDOWS_CUI.0)
                })
        })
    }

    fn subsystem_of(program: &str) -> io::Result<u16> {
        let mut file = File::open(program)?;
        let mut header_address = [0; size_of::<u32>()];
        file.seek(SeekFrom::Start(Self::PLACE_OF_HEADER_ADDRESS))?;
        file.read_exact(&mut header_address)?;
        let header = u64::from(u32::from_le_bytes(header_address));
        let mut subsystem = [0; size_of::<u16>()];
        file.seek(SeekFrom::Start(header + Self::SUBSYSTEM_WITHIN_HEADER))?;
        file.read_exact(&mut subsystem)?;
        Ok(u16::from_le_bytes(subsystem))
    }
}

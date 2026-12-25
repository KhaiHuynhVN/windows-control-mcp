use std::path::Path;
use std::thread;

use anyhow::{Context, Result, anyhow, ensure};
use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    ASSOCF_NONE, ASSOCSTR_EXECUTABLE, AssocQueryStringW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC,
    SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, SHOW_WINDOW_CMD, SW_HIDE, SW_SHOWNORMAL,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

use super::models::{OpenRequest, StartMenuApp, StartedApp};
use super::process_inspector::ProcessInspector;
use super::start_menu::StartMenu;
use crate::input::InputDriver;

pub struct AppLauncher;

impl AppLauncher {
    const AS_ADMINISTRATOR: &'static str = "runas";
    const FOLDER_CLASS: &'static str = "Folder";
    const CHARACTERS_OF_AN_ADDRESS: [char; 3] = ['\\', '/', ':'];
    const MOST_NAMES_TO_TELL: usize = 10;
    const LONGEST_PATH: usize = 1024;

    pub fn open(request: &OpenRequest) -> Result<StartedApp> {
        Self::let_next_app_come_to_front();
        let wanted = request.clone();
        Self::in_own_apartment(move || Self::open_by_any_name(&wanted))
            .with_context(|| format!("Windows could not open \"{}\"", request.target))
    }

    pub fn start_hidden_as_administrator(program: &Path, arguments: String) -> Result<()> {
        let request = OpenRequest {
            target: program.to_string_lossy().into_owned(),
            arguments,
            ..OpenRequest::default()
        };
        Self::in_own_apartment(move || {
            Self::start(&request, Self::AS_ADMINISTRATOR, SW_HIDE)?;
            Ok(())
        })
    }

    fn open_by_any_name(request: &OpenRequest) -> Result<StartedApp> {
        let exact_request = OpenRequest {
            target: Self::never_mistaken_for_program(&request.target),
            ..request.clone()
        };
        let outcome = Self::start(&exact_request, "", SW_SHOWNORMAL);
        let is_unknown_name = !request.target.contains(Self::CHARACTERS_OF_AN_ADDRESS)
            && outcome
                .as_ref()
                .is_err_and(|error| error.code() == ERROR_FILE_NOT_FOUND.to_hresult());
        if is_unknown_name && let Some(app) = Self::find_in_start_menu(&request.target)? {
            let exact_request = OpenRequest {
                target: app.address,
                ..request.clone()
            };
            let started = Self::start(&exact_request, "", SW_SHOWNORMAL)?;
            return Ok(StartedApp {
                program_name: app.program_name.or(started.program_name),
            });
        }
        Ok(StartedApp {
            program_name: outcome?
                .program_name
                .or_else(|| Self::usual_program_for(&request.target)),
        })
    }

    fn find_in_start_menu(name: &str) -> Result<Option<StartMenuApp>> {
        let mut apps = StartMenu::apps_called(name).unwrap_or_default();
        ensure!(
            apps.len() < 2,
            "several apps in the Start menu fit that name, use one whole name: {}",
            apps.iter()
                .take(Self::MOST_NAMES_TO_TELL)
                .map(|app| format!("\"{}\"", app.name))
                .collect::<Vec<_>>()
                .join(", ")
        );
        Ok(apps.pop())
    }

    fn let_next_app_come_to_front() {
        InputDriver::send_motionless_input();
        unsafe {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
        }
    }

    fn never_mistaken_for_program(target: &str) -> String {
        let path = Path::new(target);
        if path.is_absolute() && path.is_dir() {
            format!("{}\\", target.trim_end_matches(['\\', '/']))
        } else {
            target.to_owned()
        }
    }

    fn usual_program_for(target: &str) -> Option<String> {
        let path = Path::new(target);
        let scheme = target
            .split_once(':')
            .map(|(scheme, _)| scheme)
            .filter(|scheme| scheme.len() > 1);
        let kind = if path.is_dir() {
            Self::FOLDER_CLASS.to_owned()
        } else if let Some(scheme) = scheme {
            scheme.to_owned()
        } else {
            format!(".{}", path.extension()?.to_string_lossy())
        };
        let mut buffer = [0u16; Self::LONGEST_PATH];
        let mut length = buffer.len() as u32;
        unsafe {
            AssocQueryStringW(
                ASSOCF_NONE,
                ASSOCSTR_EXECUTABLE,
                &HSTRING::from(kind),
                None,
                Some(PWSTR(buffer.as_mut_ptr())),
                &mut length,
            )
        }
        .ok()
        .ok()?;
        let program = String::from_utf16_lossy(&buffer[..length.saturating_sub(1) as usize]);
        Path::new(&program)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
    }

    fn in_own_apartment<T: Send + 'static>(
        work: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Result<T> {
        thread::spawn(move || {
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }
                .ok()?;
            let outcome = work();
            unsafe { CoUninitialize() };
            outcome
        })
        .join()
        .map_err(|_| anyhow!("the launcher stopped unexpectedly"))?
    }

    fn start(
        request: &OpenRequest,
        verb: &str,
        show: SHOW_WINDOW_CMD,
    ) -> windows::core::Result<StartedApp> {
        let [file, parameters, directory, verb] = [
            request.target.as_str(),
            request.arguments.as_str(),
            request.folder.as_str(),
            verb,
        ]
        .map(HSTRING::from);
        let or_nothing = |text: &HSTRING| {
            if text.is_empty() {
                PCWSTR::null()
            } else {
                PCWSTR(text.as_ptr())
            }
        };
        let mut execution = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS,
            lpVerb: or_nothing(&verb),
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: or_nothing(&parameters),
            lpDirectory: or_nothing(&directory),
            nShow: show.0,
            ..Default::default()
        };
        unsafe { ShellExecuteExW(&mut execution) }.map(|()| StartedApp {
            program_name: ProcessInspector::take_program_name(execution.hProcess),
        })
    }
}

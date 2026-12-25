use std::sync::mpsc;
use std::thread::{self, JoinHandle};

use anyhow::{Context, Result, anyhow};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, HHOOK, HOOKPROC, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
    SetWindowsHookExW, UnhookWindowsHookEx, WINDOWS_HOOK_ID, WM_QUIT,
};

pub struct HookThread {
    id: u32,
    thread: Option<JoinHandle<()>>,
}

impl HookThread {
    pub fn start(hooks: &'static [(WINDOWS_HOOK_ID, HOOKPROC)]) -> Result<Self> {
        let (report, outcome) = mpsc::channel();
        let thread = thread::spawn(move || Self::run(hooks, &report));
        let id = outcome
            .recv()
            .map_err(|_| anyhow!("the thread that watches for Esc stopped"))??;
        Ok(Self {
            id,
            thread: Some(thread),
        })
    }

    fn run(hooks: &[(WINDOWS_HOOK_ID, HOOKPROC)], report: &mpsc::Sender<Result<u32>>) {
        let mut message = MSG::default();
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
            let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        }
        let mut installed: Vec<HHOOK> = Vec::new();
        let outcome = hooks.iter().try_for_each(|&(kind, callback)| {
            Self::install(kind, callback).map(|hook| installed.push(hook))
        });
        let is_ready = outcome.is_ok();
        let _ = report.send(outcome.map(|()| unsafe { GetCurrentThreadId() }));
        while is_ready && unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {}
        installed.into_iter().for_each(|hook| unsafe {
            let _ = UnhookWindowsHookEx(hook);
        });
    }

    fn install(kind: WINDOWS_HOOK_ID, callback: HOOKPROC) -> Result<HHOOK> {
        unsafe {
            let module = GetModuleHandleW(None).context("the program has no module handle")?;
            SetWindowsHookExW(kind, callback, Some(module.into()), 0)
        }
        .context("Windows refused to watch for Esc, so the user could not cancel")
    }
}

impl Drop for HookThread {
    fn drop(&mut self) {
        unsafe {
            let _ = PostThreadMessageW(self.id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

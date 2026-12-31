use std::process;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering::SeqCst;

use anyhow::Result;
use windows::core::w;

use crate::input::SharedObjects;
use crate::window::ProcessInspector;

#[derive(Clone, Copy)]
pub struct NewestListener {
    process_id_shared_by_every_agent: &'static AtomicU32,
}

impl NewestListener {
    const NOBODY: u32 = 0;

    pub fn new() -> Result<Self> {
        Ok(Self {
            process_id_shared_by_every_agent: SharedObjects::number(w!(
                "Local\\windows-control-mcp-newest-listener"
            ))?,
        })
    }

    pub fn become_this_process(self) {
        self.process_id_shared_by_every_agent
            .store(process::id(), SeqCst);
    }

    pub fn resign(self) {
        let _ = self.process_id_shared_by_every_agent.compare_exchange(
            process::id(),
            Self::NOBODY,
            SeqCst,
            SeqCst,
        );
    }

    pub fn is_this_process(self) -> bool {
        let newest = self.process_id_shared_by_every_agent.load(SeqCst);
        newest == process::id() || !ProcessInspector::is_running(newest)
    }
}

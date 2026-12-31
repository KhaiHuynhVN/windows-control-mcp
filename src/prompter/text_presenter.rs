use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use anyhow::Result;

use super::hide_switch::HideSwitch;
use super::models::{Command, Sheet, ShowTextRequest, Visibility};
use super::prompter_window::PrompterWindow;
use super::sheet_maker::SheetMaker;
use crate::report::Report;

static LATEST_LOOK: Mutex<Option<ShowTextRequest>> = Mutex::new(None);

pub struct TextPresenter;

impl TextPresenter {
    pub fn present(request: &ShowTextRequest) -> Result<Report> {
        let mut report = Report::default();
        let Some(text) = request
            .text
            .as_deref()
            .filter(|text| !text.trim().is_empty())
        else {
            PrompterWindow::clear()?;
            report.add_text("no text is on the screen now");
            return Ok(report);
        };
        let sheet = SheetMaker::make(text, request)?;
        *LATEST_LOOK.lock().unwrap_or_else(PoisonError::into_inner) = Some(ShowTextRequest {
            text: None,
            words_per_minute: None,
            ..request.clone()
        });
        let place = format!("{}, in raw desktop pixels", sheet.area);
        let pages = sheet.has_pages().then(|| Self::describe_pages(&sheet));
        report.add_text(match PrompterWindow::show(sheet)? {
            Visibility::HiddenByUser => format!(
                "the user keeps texts hidden, so this one is not on the screen; it comes to {place}, once they press {}",
                Command::HideOrShow.hotkey()
            ),
            Visibility::Shown | Visibility::Absent => {
                format!("the text is on the screen at {place}")
            }
        });
        if let Some(pages) = pages {
            report.add_text(pages);
        }
        Ok(report)
    }

    pub fn show_note(text: &str, stays_for: Duration) -> Result<()> {
        let look = LATEST_LOOK
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .unwrap_or_default();
        let sheet = SheetMaker::make(text, &look)?;
        HideSwitch::new()?.turn_off();
        PrompterWindow::show(Sheet {
            stays_for: Some(stays_for),
            ..sheet
        })?;
        Ok(())
    }

    fn describe_pages(sheet: &Sheet) -> String {
        let pages = format!(
            "it has {} pages, which the user turns with {} and {}",
            sheet.page_count(),
            Command::PageBack.hotkey(),
            Command::PageForward.hotkey()
        );
        match sheet.seconds_of_scrolling() {
            Some(seconds) => {
                format!(
                    "{pages}; it also scrolls by itself and reaches its end after {seconds:.0}s"
                )
            }
            None => pages,
        }
    }
}

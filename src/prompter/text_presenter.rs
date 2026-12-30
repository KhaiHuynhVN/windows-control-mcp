use anyhow::Result;

use super::models::ShowTextRequest;
use super::prompter_window::PrompterWindow;
use super::sheet_maker::SheetMaker;
use crate::report::Report;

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
        report.add_text(format!(
            "the text is on the screen at {}, in raw desktop pixels",
            sheet.area
        ));
        if sheet.farthest_offset() > 0 {
            report.add_text(format!(
                "it is longer than its area, so it scrolls and reaches its end after {:.0}s",
                sheet.seconds_until_end_is_visible()
            ));
        }
        PrompterWindow::show(sheet)?;
        Ok(report)
    }
}

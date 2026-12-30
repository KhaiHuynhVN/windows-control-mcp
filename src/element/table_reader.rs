use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomation, IUIAutomationCacheRequest, IUIAutomationCondition, IUIAutomationElement,
    IUIAutomationGridPattern, IUIAutomationScrollPattern, IUIAutomationTablePattern,
    TreeScope_Descendants, TreeScope_Element, TreeScope_Subtree, UIA_GridItemColumnPropertyId,
    UIA_GridItemRowPropertyId, UIA_GridPatternId, UIA_IsGridItemPatternAvailablePropertyId,
    UIA_IsGridPatternAvailablePropertyId, UIA_IsOffscreenPropertyId, UIA_PROPERTY_ID,
    UIA_ScrollPatternId, UIA_TablePatternId,
};

use super::element_snapshot::ElementSnapshot;
use super::helpers::{all_of, snapshot_request};
use super::models::{FoundElement, UiElement};
use super::mta_shared::MtaShared;
use crate::text::{only_visible, with_joined_marks};

pub struct TableReader {
    automation: MtaShared<IUIAutomation>,
    element_request: MtaShared<IUIAutomationCacheRequest>,
    cell_request: MtaShared<IUIAutomationCacheRequest>,
    is_shown_table: MtaShared<IUIAutomationCondition>,
    is_cell: MtaShared<IUIAutomationCondition>,
}

impl TableReader {
    const BETWEEN_CELLS: &str = "\t";
    const ROWS_CUT_BY_EDGES: usize = 2;

    pub fn new(automation: MtaShared<IUIAutomation>) -> Result<Self> {
        let cell_request = snapshot_request(&automation, TreeScope_Element)?;
        unsafe {
            cell_request.AddProperty(UIA_GridItemRowPropertyId)?;
            cell_request.AddProperty(UIA_GridItemColumnPropertyId)?;
        }
        let is_shown_table = all_of(
            &automation,
            &[
                (UIA_IsGridPatternAvailablePropertyId, VARIANT::from(true)),
                (UIA_IsOffscreenPropertyId, VARIANT::from(false)),
            ],
        )?;
        let is_cell = all_of(
            &automation,
            &[(
                UIA_IsGridItemPatternAvailablePropertyId,
                VARIANT::from(true),
            )],
        )?;
        Ok(Self {
            element_request: MtaShared::new(snapshot_request(&automation, TreeScope_Element)?),
            cell_request: MtaShared::new(cell_request),
            is_shown_table: MtaShared::new(is_shown_table),
            is_cell: MtaShared::new(is_cell),
            automation,
        })
    }

    pub fn main_table_in(&self, window: HWND) -> Option<FoundElement> {
        let tables = unsafe {
            self.automation.ElementFromHandle(window).and_then(|root| {
                root.FindAllBuildCache(
                    TreeScope_Subtree,
                    &*self.is_shown_table,
                    &*self.element_request,
                )
            })
        }
        .ok()?;
        ElementSnapshot::items(&tables)
            .into_iter()
            .map(|table| FoundElement {
                info: ElementSnapshot::describe(&table),
                element: UiElement::new(table),
            })
            .max_by_key(|table| table.info.area.pixel_count())
    }

    pub fn is_table(table: &UiElement) -> bool {
        unsafe { table.GetCurrentPatternAs::<IUIAutomationGridPattern>(UIA_GridPatternId) }.is_ok()
    }

    pub fn read(&self, table: &UiElement) -> Result<String> {
        let cells = unsafe {
            table.FindAllBuildCache(TreeScope_Descendants, &*self.is_cell, &*self.cell_request)
        }
        .context("the table did not list its cells")?;
        let cells = ElementSnapshot::items(&cells);
        let text_of = if cells.iter().any(Self::has_value) {
            Self::value_of
        } else {
            Self::name_of
        };
        let rows = cells
            .iter()
            .filter_map(|cell| Self::placed(cell, text_of(cell)))
            .fold(
                BTreeMap::new(),
                |mut rows: BTreeMap<i32, BTreeMap<i32, String>>, (row, column, text)| {
                    rows.entry(row).or_default().entry(column).or_insert(text);
                    rows
                },
            );
        let mut lines: Vec<String> = Self::remark_about_missing_rows(table, &cells, &rows)
            .into_iter()
            .chain(Self::column_titles(table))
            .chain(rows.values().map(Self::line_of))
            .collect();
        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        Ok(lines.join("\n"))
    }

    fn remark_about_missing_rows(
        table: &UiElement,
        cells: &[IUIAutomationElement],
        rows: &BTreeMap<i32, BTreeMap<i32, String>>,
    ) -> Option<String> {
        let row_count = unsafe {
            table
                .GetCurrentPatternAs::<IUIAutomationGridPattern>(UIA_GridPatternId)
                .and_then(|grid| grid.CurrentRowCount())
        }
        .unwrap_or_default();
        let (first, last) = (rows.first_key_value()?.0 + 1, rows.last_key_value()?.0 + 1);
        if usize::try_from(row_count).is_ok_and(|count| count > rows.len()) {
            return Some(format!(
                "rows {first} to {last} of {row_count}; scroll the table to read others"
            ));
        }
        let share_in_sight = Self::share_in_sight(table)?;
        let rows_in_sight = cells
            .iter()
            .filter(|cell| !ElementSnapshot::is_offscreen(cell))
            .filter_map(|cell| Self::position(cell, UIA_GridItemRowPropertyId))
            .collect::<BTreeSet<_>>()
            .len();
        let lists_little_beyond_sight = rows.len() <= rows_in_sight + Self::ROWS_CUT_BY_EDGES;
        let lists_less_than_scroll_bar_tells = rows.len() as f64 * share_in_sight
            + (Self::ROWS_CUT_BY_EDGES as f64)
            < rows_in_sight as f64;
        (lists_little_beyond_sight || lists_less_than_scroll_bar_tells)
            .then(|| "there may be more rows; scroll the table to read them".to_owned())
    }

    fn share_in_sight(table: &UiElement) -> Option<f64> {
        unsafe {
            let scrolling = table
                .GetCurrentPatternAs::<IUIAutomationScrollPattern>(UIA_ScrollPatternId)
                .ok()?;
            let can_scroll = scrolling.CurrentVerticallyScrollable().ok()?.as_bool();
            let percent_in_sight = scrolling.CurrentVerticalViewSize().ok()?;
            can_scroll.then_some(percent_in_sight / 100.0)
        }
    }

    fn position(cell: &IUIAutomationElement, property: UIA_PROPERTY_ID) -> Option<i32> {
        unsafe { cell.GetCachedPropertyValue(property) }
            .ok()
            .and_then(|value| i32::try_from(&value).ok())
    }

    fn has_value(cell: &IUIAutomationElement) -> bool {
        ElementSnapshot::whole_value(cell).is_some_and(|value| !value.is_empty())
    }

    fn value_of(cell: &IUIAutomationElement) -> String {
        ElementSnapshot::whole_value(cell).unwrap_or_else(|| ElementSnapshot::describe(cell).name)
    }

    fn name_of(cell: &IUIAutomationElement) -> String {
        let info = ElementSnapshot::describe(cell);
        let letters_and_digits: String =
            info.name.chars().filter(|c| c.is_alphanumeric()).collect();
        let is_address = letters_and_digits == info.automation_id;
        if is_address { String::new() } else { info.name }
    }

    fn placed(cell: &IUIAutomationElement, text: String) -> Option<(i32, i32, String)> {
        Some((
            Self::position(cell, UIA_GridItemRowPropertyId)?,
            Self::position(cell, UIA_GridItemColumnPropertyId)?,
            only_visible(&text).replace(['\r', '\n', '\t'], " "),
        ))
    }

    fn line_of(cells: &BTreeMap<i32, String>) -> String {
        let last_column = cells.last_key_value().map_or(-1, |(&column, _)| column);
        (0..=last_column)
            .map(|column| cells.get(&column).map_or("", String::as_str))
            .collect::<Vec<_>>()
            .join(Self::BETWEEN_CELLS)
            .trim_end()
            .to_owned()
    }

    fn column_titles(table: &UiElement) -> Option<String> {
        let headers = unsafe {
            table
                .GetCurrentPatternAs::<IUIAutomationTablePattern>(UIA_TablePatternId)
                .and_then(|pattern| pattern.GetCurrentColumnHeaders())
        }
        .ok()?;
        let titles: Vec<String> = ElementSnapshot::items(&headers)
            .iter()
            .map(|header| {
                unsafe { header.CurrentName() }
                    .map(|name| with_joined_marks(name.display().to_string()))
                    .unwrap_or_default()
            })
            .collect();
        (!titles.is_empty()).then(|| titles.join(Self::BETWEEN_CELLS))
    }
}

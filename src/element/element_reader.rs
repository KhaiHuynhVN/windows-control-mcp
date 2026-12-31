use std::cmp::Reverse;
use std::collections::HashMap;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationCacheRequest,
    IUIAutomationCondition, IUIAutomationElement, PropertyConditionFlags,
    PropertyConditionFlags_IgnoreCase, PropertyConditionFlags_MatchSubstring, TreeScope_Element,
    TreeScope_Subtree, UIA_AutomationIdPropertyId, UIA_CONTROLTYPE_ID, UIA_ClassNamePropertyId,
    UIA_ControlTypePropertyId, UIA_DocumentControlTypeId, UIA_EditControlTypeId,
    UIA_IsOffscreenPropertyId, UIA_IsTextPatternAvailablePropertyId,
    UIA_IsValuePatternAvailablePropertyId, UIA_NamePropertyId, UIA_PROPERTY_ID,
    UIA_TitleBarControlTypeId, UIA_ToolTipControlTypeId, UIA_ValueIsReadOnlyPropertyId,
};
use windows::core::Interface;

use super::choice_finder::ChoiceFinder;
use super::classic_control::ClassicControl;
use super::constants::{
    ADDRESS_OF_PDF_VIEWER, BROWSER_ADDRESS_BAR_CLASS, BROWSER_DIALOG_BUTTON_CLASS, DOCUMENT_ROLE,
    FRAMEWORKS_THAT_SELECT_LATE, INTERACTIVE_ROLES, ROLES_THAT_TAKE_NO_TEXT, TEXT_ROLES,
};
use super::element_actor::ElementActor;
use super::element_registry::ElementRegistry;
use super::element_snapshot::ElementSnapshot;
use super::helpers::{all_of, answer_within, most_prominent, snapshot_request};
use super::long_list_searcher::LongListSearcher;
use super::models::{
    Closeness, Effort, ElementInfo, ElementListing, ElementQuery, FoundElement, LabelFit,
    LabelMatch, MainText, Passage, Sight, TextHolder, UiElement,
};
use super::mta_shared::MtaShared;
use super::passage_reader::PassageReader;
use super::spot_inspector::SpotInspector;
use super::table_reader::TableReader;
use super::tree_reader::TreeReader;
use crate::geometry::Point;
use crate::screen::Monitors;
use crate::text::{comparable, contains_words, spellings, with_joined_marks};
use crate::window::{ChildWindows, WindowClipper, WindowFinder, WindowId};

pub struct ElementReader {
    automation: MtaShared<IUIAutomation>,
    element_request: MtaShared<IUIAutomationCacheRequest>,
    trees: TreeReader,
    spots: SpotInspector,
    passages: PassageReader,
    long_lists: LongListSearcher,
    choices: ChoiceFinder,
    tables: TableReader,
    lengths_of_loaded_pdfs: HashMap<isize, usize>,
}

impl ElementReader {
    const LONGEST_WAIT_FOR_PAGE: Duration = Duration::from_secs(2);
    const PAGE_INTERVAL: Duration = Duration::from_millis(100);
    const TIME_TO_LOAD_MORE_PAGES: Duration = Duration::from_millis(400);
    const SHORTEST_WAIT_FOR_PDF: Duration = Duration::from_secs(1);
    const LONGEST_WAIT_FOR_PDF: Duration = Duration::from_secs(4);
    const LONGEST_WAIT_FOR_APP_MS: u32 = 4000;
    const LONGEST_WAIT_FOR_FOCUSED_CONTROL: Duration = Duration::from_millis(400);
    const LONGEST_SEARCH_FOR_CLASSIC_FIELD: Duration = Duration::from_millis(1500);
    const LARGEST_LISTING: usize = 200;
    const MOST_CANDIDATES_TO_COMPARE: usize = 30;
    const LAYERS_AROUND_A_TOOLTIP: usize = 4;
    const LAYERS_AROUND_A_CONTROL: usize = 6;
    const LAYERS_INSIDE_A_TITLE_BAR: usize = 2;
    const LONGEST_NAME_OF_SURROUNDINGS: usize = 50;
    const TOOLTIP_CLASS_PART: &str = "tooltip";
    const LENIENT_TEXT_MATCH: PropertyConditionFlags = PropertyConditionFlags(
        PropertyConditionFlags_IgnoreCase.0 | PropertyConditionFlags_MatchSubstring.0,
    );
    const TEXT_HOLDERS_BEST_FIRST: [(UIA_PROPERTY_ID, Option<UIA_CONTROLTYPE_ID>); 5] = [
        (
            UIA_IsTextPatternAvailablePropertyId,
            Some(UIA_DocumentControlTypeId),
        ),
        (
            UIA_IsTextPatternAvailablePropertyId,
            Some(UIA_EditControlTypeId),
        ),
        (
            UIA_IsValuePatternAvailablePropertyId,
            Some(UIA_DocumentControlTypeId),
        ),
        (
            UIA_IsValuePatternAvailablePropertyId,
            Some(UIA_EditControlTypeId),
        ),
        (UIA_IsTextPatternAvailablePropertyId, None),
    ];

    pub fn new() -> Result<Self> {
        let automation: IUIAutomation =
            unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }
                .context("Windows UI Automation is not available")?;
        if let Ok(tunable) = automation.cast::<IUIAutomation2>() {
            unsafe {
                let _ = tunable.SetConnectionTimeout(Self::LONGEST_WAIT_FOR_APP_MS);
                let _ = tunable.SetTransactionTimeout(Self::LONGEST_WAIT_FOR_APP_MS);
            }
        }
        let automation = MtaShared::new(automation);
        let spots = SpotInspector::new(automation.clone())?;
        Ok(Self {
            element_request: MtaShared::new(snapshot_request(&automation, TreeScope_Element)?),
            trees: TreeReader::new(automation.clone())?,
            passages: PassageReader::new(spots.clone()),
            spots,
            long_lists: LongListSearcher::new(automation.clone())?,
            choices: ChoiceFinder::new(automation.clone())?,
            tables: TableReader::new(automation.clone())?,
            automation,
            lengths_of_loaded_pdfs: HashMap::new(),
        })
    }

    pub fn list(
        &mut self,
        window: HWND,
        query: &ElementQuery,
        registry: &mut ElementRegistry,
    ) -> Result<ElementListing> {
        let tree = self.trees.read(window, Effort::Full)?;
        let mut found = tree.listing(query, Sight::InSight);
        let mut out_of_sight = query
            .find
            .as_ref()
            .filter(|_| query.reaches_out_of_sight)
            .map(|name| {
                let loaded = tree.listing(query, Sight::OutOfSight);
                let not_loaded_yet = self.long_lists.find(window, name);
                loaded.into_iter().chain(not_loaded_yet).collect()
            })
            .unwrap_or_default();
        let omitted_count = Self::shorten(&mut found) + Self::shorten(&mut out_of_sight);
        Ok(ElementListing {
            elements: registry.remember_listing(found),
            out_of_sight: registry.remember_listing(out_of_sight),
            omitted_count,
            is_incomplete: tree.is_incomplete,
        })
    }

    pub fn find_by_label(
        &mut self,
        window: HWND,
        label: &str,
        effort: Effort,
    ) -> Result<Option<LabelMatch>> {
        let label = label.trim();
        let wanted = comparable(label);
        if !self.trees.must_read_in_parts(window) {
            self.trees.awaken(window);
            match self.find_by_spellings(window, label, Sight::InSight) {
                Ok(matches) => {
                    let best = self.best_match(matches, &wanted, ElementInfo::is_in_sight);
                    if best.is_some() {
                        return Ok(best);
                    }
                }
                Err(_) => self.trees.read_in_parts_for_a_while(window),
            }
        }
        let every_element = self
            .trees
            .read(window, effort)?
            .listing(&ElementQuery::default(), Sight::InSight);
        Ok(self.best_match(every_element, &wanted, ElementInfo::is_in_sight))
    }

    pub fn find_out_of_sight(&mut self, window: HWND, label: &str) -> Option<LabelMatch> {
        let label = label.trim();
        let wanted = comparable(label);
        let loaded = self
            .loaded_out_of_sight(window, label)
            .and_then(|found| self.best_match(found, &wanted, |info| !info.is_in_sight()));
        if loaded
            .as_ref()
            .is_some_and(|loaded| loaded.fit == LabelFit::PERFECT)
        {
            return loaded;
        }
        let not_loaded_yet = self.long_lists.find(window, label);
        self.best_match(not_loaded_yet, &wanted, |_| true)
            .or(loaded)
    }

    pub fn has_controls(&self, window: HWND) -> bool {
        self.trees.has_controls(window)
    }

    pub fn is_tooltip(&self, window: WindowId) -> bool {
        let is_tooltip_by_class = WindowFinder::base_class_name(window.handle())
            .to_lowercase()
            .contains(Self::TOOLTIP_CLASS_PART);
        is_tooltip_by_class
            || unsafe { self.automation.ElementFromHandle(window.handle()) }.is_ok_and(|root| {
                self.with_first_descendants(&root)
                    .any(|layer| Self::has_tooltip_role(&layer))
            })
    }

    pub fn choices_of(&self, control: &UiElement) -> Vec<FoundElement> {
        self.choices.choices_of(control, self.window_of(control))
    }

    pub fn choice_named(
        &self,
        name: &str,
        choices: &[FoundElement],
        control: &UiElement,
    ) -> Option<UiElement> {
        let wanted = comparable(name.trim());
        choices
            .iter()
            .find(|choice| comparable(choice.info.name.trim()) == wanted)
            .map(|choice| choice.element.clone())
            .or_else(|| self.long_lists.find_in(control, name))
    }

    pub fn refresh(&self, element: &UiElement) -> Result<ElementInfo> {
        let updated = unsafe { element.BuildUpdatedCache(&*self.element_request) }
            .context("that element no longer exists; look again")?;
        Ok(self.showing_only_part_in_sight(&updated, ElementSnapshot::describe(&updated)))
    }

    pub fn lies_beyond_screen(&self, element: &UiElement) -> bool {
        let area = unsafe { element.BuildUpdatedCache(&*self.element_request) }
            .map(|updated| ElementSnapshot::area(&updated));
        area.is_ok_and(|area| {
            !area.is_empty() && area.intersection(Monitors::whole_desktop()).is_none()
        })
    }

    pub fn window_of(&self, element: &UiElement) -> Option<WindowId> {
        self.spots
            .innermost_window_of(element)
            .and_then(WindowFinder::root_of)
    }

    pub fn surroundings_of(&self, found: &FoundElement) -> Option<String> {
        self.spots
            .with_ancestors(&found.element)
            .skip(1)
            .take(Self::LAYERS_AROUND_A_CONTROL)
            .filter_map(|layer| unsafe { layer.CurrentName() }.ok())
            .map(|name| with_joined_marks(name.display().to_string()))
            .find(|name| !name.trim().is_empty() && *name != found.info.name)
            .map(|name| {
                name.replace(['\r', '\n'], " ")
                    .chars()
                    .take(Self::LONGEST_NAME_OF_SURROUNDINGS)
                    .collect()
            })
    }

    pub const fn spots(&self) -> &SpotInspector {
        &self.spots
    }

    pub fn ignores_early_presses(element: &UiElement) -> bool {
        unsafe { element.CurrentClassName() }
            .is_ok_and(|class| class.display().to_string() == BROWSER_DIALOG_BUTTON_CLASS)
    }

    pub fn has_focus_within(&self, element: &UiElement) -> bool {
        unsafe { self.automation.GetFocusedElement() }
            .is_ok_and(|focused| self.spots.is_within(&focused, element))
    }

    pub fn focused_control(&self) -> Option<ElementInfo> {
        unsafe {
            self.automation
                .GetFocusedElementBuildCache(&*self.element_request)
        }
        .ok()
        .map(|focused| ElementSnapshot::describe(&focused))
    }

    pub fn focused_field_that_selects_at_once(&self) -> Option<UiElement> {
        unsafe {
            let focused = self.automation.GetFocusedElement().ok()?;
            let role = focused.CurrentControlType().ok()?;
            let is_text_field = role == UIA_EditControlTypeId || role == UIA_DocumentControlTypeId;
            let framework = focused.CurrentFrameworkId().ok()?.display().to_string();
            (is_text_field && !FRAMEWORKS_THAT_SELECT_LATE.contains(&framework.as_str()))
                .then(|| UiElement::new(focused))
        }
    }

    pub fn focused_control_that_takes_no_text(&self) -> Option<ElementInfo> {
        let (automation, request) = (self.automation.clone(), self.element_request.clone());
        answer_within(Self::LONGEST_WAIT_FOR_FOCUSED_CONTROL, move || {
            let focused = unsafe { automation.GetFocusedElementBuildCache(&*request) }.ok()?;
            let control = ElementSnapshot::describe(&focused);
            let takes_no_text = if TEXT_ROLES.contains(&control.role) {
                ElementSnapshot::current_flag(&focused, UIA_ValueIsReadOnlyPropertyId) == Some(true)
            } else {
                ROLES_THAT_TAKE_NO_TEXT.contains(&control.role)
                    && ElementSnapshot::current_flag(&focused, UIA_IsTextPatternAvailablePropertyId)
                        != Some(true)
            };
            takes_no_text.then_some(control)
        })
        .flatten()
    }

    pub fn passage_around(&self, point: Point) -> Option<Passage> {
        self.passages.around(point)
    }

    pub fn text_of(&self, element: &UiElement) -> Result<String> {
        if TableReader::is_table(element) {
            self.tables.read(element)
        } else {
            ElementActor::read_text(element)
        }
    }

    pub fn main_content(&mut self, window: HWND) -> Result<MainText> {
        let text = self.main_text(window);
        let size_of_text = text
            .as_ref()
            .ok()
            .and_then(|text| self.refresh(&text.element).ok())
            .map_or(0, |holder| holder.area.pixel_count());
        let larger_holder = [
            self.tables.main_table_in(window),
            self.largest_classic_field_in(window),
        ]
        .into_iter()
        .flatten()
        .filter(|holder| holder.info.area.pixel_count() > size_of_text)
        .max_by_key(|holder| holder.info.area.pixel_count());
        let Some(holder) = larger_holder else {
            return text;
        };
        Ok(MainText {
            text: self.text_of(&holder.element)?,
            element: holder.element,
            is_still_loading: false,
        })
    }

    fn largest_classic_field_in(&self, window: HWND) -> Option<FoundElement> {
        let window = MtaShared::new(window);
        let field = answer_within(Self::LONGEST_SEARCH_FOR_CLASSIC_FIELD, move || {
            ClassicControl::largest_text_field_in(*window).map(MtaShared::new)
        })
        .flatten()?;
        let element = unsafe {
            self.automation
                .ElementFromHandleBuildCache(*field, &*self.element_request)
        }
        .ok()?;
        Some(FoundElement {
            info: ElementSnapshot::describe(&element),
            element: UiElement::new(element),
        })
    }

    fn main_text(&mut self, window: HWND) -> Result<MainText> {
        let started_at = Instant::now();
        let mut holder = self.main_text_holder_once_shown(window)?;
        let mut text = ElementActor::read_text(&holder.element)?;
        let is_known_as_loaded =
            self.lengths_of_loaded_pdfs.get(&(window.0 as isize)) == Some(&text.len());
        let mut is_still_loading = holder.shows_pdf && !is_known_as_loaded;
        while is_still_loading && started_at.elapsed() < Self::LONGEST_WAIT_FOR_PDF {
            thread::sleep(Self::TIME_TO_LOAD_MORE_PAGES);
            let length_before = text.len();
            holder = self.main_text_holder(window)?;
            text = ElementActor::read_text(&holder.element)?;
            is_still_loading =
                text.len() != length_before || started_at.elapsed() < Self::SHORTEST_WAIT_FOR_PDF;
        }
        if holder.shows_pdf && !is_still_loading {
            self.lengths_of_loaded_pdfs
                .insert(window.0 as isize, text.len());
        }
        Ok(MainText {
            element: holder.element,
            text,
            is_still_loading,
        })
    }

    fn main_text_holder_once_shown(&mut self, window: HWND) -> Result<TextHolder> {
        let started_at = Instant::now();
        loop {
            let holder = self.main_text_holder(window);
            let is_document = holder.as_ref().is_ok_and(|holder| holder.is_document);
            let may_page_still_come = !is_document
                && ChildWindows::shows_chromium_page(window)
                && started_at.elapsed() < Self::LONGEST_WAIT_FOR_PAGE;
            if !may_page_still_come {
                return holder;
            }
            thread::sleep(Self::PAGE_INTERVAL);
        }
    }

    fn main_text_holder(&mut self, window: HWND) -> Result<TextHolder> {
        let holders = if self.trees.must_read_in_parts(window) {
            self.trees
                .read(window, Effort::Full)?
                .shown_with_role(&TEXT_ROLES)
        } else {
            self.trees.awaken(window);
            let root = unsafe { self.automation.ElementFromHandle(window) }?;
            Self::TEXT_HOLDERS_BEST_FIRST
                .iter()
                .filter_map(|&(readable_through, role)| {
                    self.text_holders(&root, readable_through, role).ok()
                })
                .find(|holders| !holders.is_empty())
                .unwrap_or_default()
        };
        let shows_pdf = holders
            .iter()
            .filter_map(|holder| holder.info.value.as_ref())
            .any(|address| address.starts_with(ADDRESS_OF_PDF_VIEWER));
        let is_document = holders
            .iter()
            .any(|holder| holder.info.role == DOCUMENT_ROLE);
        most_prominent(holders)
            .map(|element| TextHolder {
                element,
                is_document,
                shows_pdf,
            })
            .context("no readable text was found there; try include=[\"ocr\"]")
    }

    fn loaded_out_of_sight(&mut self, window: HWND, label: &str) -> Option<Vec<FoundElement>> {
        if !self.trees.must_read_in_parts(window) {
            return self
                .find_by_spellings(window, label, Sight::OutOfSight)
                .ok();
        }
        self.trees
            .read(window, Effort::Full)
            .ok()
            .map(|tree| tree.listing(&ElementQuery::default(), Sight::OutOfSight))
    }

    fn find_by_spellings(
        &self,
        window: HWND,
        label: &str,
        sight: Sight,
    ) -> windows::core::Result<Vec<FoundElement>> {
        let automation = &self.automation;
        let has_label = spellings(label)
            .iter()
            .map(|spelling| self.is_labelled(spelling))
            .reduce(|first, second| unsafe { automation.CreateOrCondition(&first?, &second?) })
            .unwrap_or_else(|| unsafe { automation.CreateFalseCondition() })?;
        let condition = match sight {
            Sight::InSight => unsafe {
                let is_in_sight = all_of(
                    automation,
                    &[(UIA_IsOffscreenPropertyId, VARIANT::from(false))],
                )?;
                automation.CreateAndCondition(&has_label, &is_in_sight)?
            },
            Sight::OutOfSight => has_label,
        };
        let matches = unsafe {
            automation.ElementFromHandle(window)?.FindAllBuildCache(
                TreeScope_Subtree,
                &condition,
                &*self.element_request,
            )?
        };
        Ok(Self::describe_all(ElementSnapshot::items(&matches)))
    }

    fn is_labelled(&self, spelling: &str) -> windows::core::Result<IUIAutomationCondition> {
        unsafe {
            let is_named_so = self.automation.CreatePropertyConditionEx(
                UIA_NamePropertyId,
                &VARIANT::from(spelling),
                Self::LENIENT_TEXT_MATCH,
            )?;
            let is_identified_so = self.automation.CreatePropertyConditionEx(
                UIA_AutomationIdPropertyId,
                &VARIANT::from(spelling),
                PropertyConditionFlags_IgnoreCase,
            )?;
            self.automation
                .CreateOrCondition(&is_named_so, &is_identified_so)
        }
    }

    fn showing_only_part_in_sight(
        &self,
        element: &IUIAutomationElement,
        info: ElementInfo,
    ) -> ElementInfo {
        let own_window = ElementSnapshot::window_handle(element);
        let room = own_window
            .or_else(|| self.spots.innermost_window_of(element))
            .and_then(WindowClipper::room_around);
        let shown_part = WindowClipper::part_shown(info.area, own_window, room);
        info.showing_only(shown_part)
    }

    fn best_match(
        &self,
        found: Vec<FoundElement>,
        wanted: &str,
        is_where_wanted: impl Fn(&ElementInfo) -> bool,
    ) -> Option<LabelMatch> {
        let mut candidates: Vec<(LabelFit, FoundElement)> = found
            .into_iter()
            .filter_map(|control| Some((Self::label_fit(&control.info, wanted)?, control)))
            .collect();
        candidates.sort_by_key(|(fit, control)| (Reverse(*fit), control.info.name.len()));
        let mut wanted_ones = candidates
            .into_iter()
            .map(|(fit, FoundElement { element, info })| {
                let info = self.showing_only_part_in_sight(&element, info);
                (fit, FoundElement { element, info })
            })
            .filter(|(fit, control)| {
                is_where_wanted(&control.info)
                    && (fit.is_interactive || !self.is_part_of_tooltip(&control.element))
            });
        let (fit, control) = wanted_ones.next()?;
        let first = LabelMatch {
            fit,
            innermost: control.clone(),
            control,
            rivals: Vec::new(),
        };
        let best_with_rivals = wanted_ones
            .take_while(|(other_fit, _)| *other_fit == fit)
            .take(Self::MOST_CANDIDATES_TO_COMPARE)
            .map(|(_, other)| other)
            .fold(first, Self::with_other_candidate);
        Some(self.preferring_content_to_title_bar(best_with_rivals))
    }

    fn preferring_content_to_title_bar(&self, mut found: LabelMatch) -> LabelMatch {
        if found.rivals.is_empty() {
            return found;
        }
        let is_in_content = |control: &FoundElement| !self.is_in_title_bar(&control.element);
        if is_in_content(&found.innermost) {
            found.rivals.retain(is_in_content);
            return found;
        }
        let mut rivals_in_content = found.rivals.iter().filter(|rival| is_in_content(rival));
        let Some(control) = rivals_in_content.next().cloned() else {
            return found;
        };
        LabelMatch {
            fit: found.fit,
            rivals: rivals_in_content.cloned().collect(),
            innermost: control.clone(),
            control,
        }
    }

    fn label_fit(info: &ElementInfo, wanted: &str) -> Option<LabelFit> {
        let name = comparable(info.name.trim());
        let closeness = if name == wanted {
            Closeness::WholeName
        } else if Self::may_be_identifier(wanted) && comparable(&info.automation_id) == wanted {
            Closeness::Identifier
        } else if contains_words(&name, wanted) {
            Closeness::PartOfName
        } else {
            return None;
        };
        Some(LabelFit {
            closeness,
            is_interactive: INTERACTIVE_ROLES.contains(&info.role) && info.role != DOCUMENT_ROLE,
            is_enabled: info.is_enabled,
        })
    }

    fn may_be_identifier(label: &str) -> bool {
        label.chars().any(char::is_alphabetic)
    }

    fn with_other_candidate(mut best: LabelMatch, other: FoundElement) -> LabelMatch {
        let known_at_same_place = if other.leads_to_same_place_as(&best.control) {
            Some(&mut best.innermost)
        } else {
            best.rivals
                .iter_mut()
                .find(|rival| other.leads_to_same_place_as(rival))
        };
        match known_at_same_place {
            Some(known) if other.is_inside(known) => *known = other,
            Some(_) => {}
            None => best.rivals.push(other),
        }
        best
    }

    fn shorten(found: &mut Vec<FoundElement>) -> usize {
        let omitted_count = found.len().saturating_sub(Self::LARGEST_LISTING);
        found.truncate(Self::LARGEST_LISTING);
        omitted_count
    }

    fn text_holders(
        &self,
        root: &IUIAutomationElement,
        readable_through: UIA_PROPERTY_ID,
        role: Option<UIA_CONTROLTYPE_ID>,
    ) -> windows::core::Result<Vec<FoundElement>> {
        let wanted: Vec<(UIA_PROPERTY_ID, VARIANT)> = [
            (readable_through, VARIANT::from(true)),
            (UIA_IsOffscreenPropertyId, VARIANT::from(false)),
        ]
        .into_iter()
        .chain(role.map(|role| (UIA_ControlTypePropertyId, VARIANT::from(role.0))))
        .collect();
        let holders = unsafe {
            let is_address_bar = self.automation.CreatePropertyCondition(
                UIA_ClassNamePropertyId,
                &VARIANT::from(BROWSER_ADDRESS_BAR_CLASS),
            )?;
            let condition = self.automation.CreateAndCondition(
                &all_of(&self.automation, &wanted)?,
                &self.automation.CreateNotCondition(&is_address_bar)?,
            )?;
            root.FindAllBuildCache(TreeScope_Subtree, &condition, &*self.element_request)
        }?;
        Ok(Self::describe_all(ElementSnapshot::items(&holders)))
    }

    fn describe_all(elements: Vec<IUIAutomationElement>) -> Vec<FoundElement> {
        elements
            .into_iter()
            .map(|element| FoundElement {
                info: ElementSnapshot::describe(&element),
                element: UiElement::new(element),
            })
            .collect()
    }

    fn is_in_title_bar(&self, element: &IUIAutomationElement) -> bool {
        self.spots
            .with_ancestors(element)
            .skip(1)
            .take(Self::LAYERS_INSIDE_A_TITLE_BAR)
            .any(|layer| {
                unsafe { layer.CurrentControlType() }
                    .is_ok_and(|role| role == UIA_TitleBarControlTypeId)
            })
    }

    fn is_part_of_tooltip(&self, element: &IUIAutomationElement) -> bool {
        self.spots
            .layers_inside_a_control(element)
            .any(|layer| Self::has_tooltip_role(&layer))
    }

    fn has_tooltip_role(element: &IUIAutomationElement) -> bool {
        unsafe { element.CurrentControlType() }.is_ok_and(|role| role == UIA_ToolTipControlTypeId)
    }

    fn with_first_descendants(
        &self,
        element: &IUIAutomationElement,
    ) -> impl Iterator<Item = IUIAutomationElement> {
        let walker = unsafe { self.automation.RawViewWalker() }.ok();
        std::iter::successors(Some(element.clone()), move |current| {
            unsafe { walker.as_ref()?.GetFirstChildElement(current) }.ok()
        })
        .take(Self::LAYERS_AROUND_A_TOOLTIP)
    }
}

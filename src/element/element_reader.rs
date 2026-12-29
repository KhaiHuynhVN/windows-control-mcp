use std::cmp::Reverse;
use std::collections::HashMap;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationCacheRequest, IUIAutomationElement,
    PropertyConditionFlags, PropertyConditionFlags_IgnoreCase,
    PropertyConditionFlags_MatchSubstring, TreeScope_Element, TreeScope_Subtree,
    UIA_CONTROLTYPE_ID, UIA_ControlTypePropertyId, UIA_DocumentControlTypeId,
    UIA_EditControlTypeId, UIA_IsOffscreenPropertyId, UIA_IsTextPatternAvailablePropertyId,
    UIA_IsValuePatternAvailablePropertyId, UIA_NamePropertyId, UIA_PROPERTY_ID,
    UIA_ToolTipControlTypeId, UIA_ValueIsReadOnlyPropertyId,
};
use windows::core::Interface;

use super::constants::{
    ADDRESS_OF_PDF_VIEWER, BROWSER_DIALOG_BUTTON_CLASS, FRAMEWORKS_THAT_SELECT_LATE,
    INTERACTIVE_ROLES, ROLES_THAT_TAKE_NO_TEXT, TEXT_ROLES,
};
use super::element_actor::ElementActor;
use super::element_registry::ElementRegistry;
use super::element_snapshot::ElementSnapshot;
use super::helpers::{all_of, answer_within, most_prominent, snapshot_request};
use super::models::{
    Effort, ElementInfo, ElementListing, ElementQuery, FoundElement, LabelFit, LabelMatch,
    Landmark, MainText, TextHolder, UiElement,
};
use super::mta_shared::MtaShared;
use super::tree_reader::TreeReader;
use crate::geometry::Point;
use crate::text::{comparable, contains_words, spellings};
use crate::window::{WindowFinder, WindowId};

pub struct ElementReader {
    automation: MtaShared<IUIAutomation>,
    element_request: MtaShared<IUIAutomationCacheRequest>,
    trees: TreeReader,
    lengths_of_loaded_pdfs: HashMap<isize, usize>,
}

impl ElementReader {
    const TIME_TO_LOAD_MORE_PAGES: Duration = Duration::from_millis(400);
    const SHORTEST_WAIT_FOR_PDF: Duration = Duration::from_secs(1);
    const LONGEST_WAIT_FOR_PDF: Duration = Duration::from_secs(4);
    const LONGEST_WAIT_FOR_APP_MS: u32 = 4000;
    const LONGEST_WAIT_FOR_FOCUSED_CONTROL: Duration = Duration::from_millis(400);
    const LARGEST_LISTING: usize = 200;
    const DEEPEST_NESTING: usize = 100;
    const LAYERS_INSIDE_A_CONTROL: usize = 6;
    const LAYERS_AROUND_A_TOOLTIP: usize = 4;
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
        Ok(Self {
            element_request: MtaShared::new(snapshot_request(&automation, TreeScope_Element)?),
            trees: TreeReader::new(automation.clone())?,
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
        let mut found = tree.listing(query);
        let omitted_count = found.len().saturating_sub(Self::LARGEST_LISTING);
        found.truncate(Self::LARGEST_LISTING);
        Ok(ElementListing {
            elements: registry.remember_listing(found),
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
            match self.find_by_spellings(window, label) {
                Ok(matches) => {
                    if let Some(best) = self.best_match(matches, &wanted) {
                        return Ok(Some(best));
                    }
                }
                Err(_) => self.trees.read_in_parts_for_a_while(window),
            }
        }
        let every_element = self
            .trees
            .read(window, effort)?
            .listing(&ElementQuery::default());
        Ok(self.best_match(every_element, &wanted))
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

    pub fn refresh(&self, element: &UiElement) -> Result<ElementInfo> {
        let updated = unsafe { element.BuildUpdatedCache(&*self.element_request) }
            .context("that element no longer exists; look again")?;
        Ok(ElementSnapshot::describe(&updated))
    }

    pub fn window_of(&self, element: &UiElement) -> Option<WindowId> {
        self.with_ancestors(element)
            .find_map(|current| {
                unsafe { current.CurrentNativeWindowHandle() }
                    .ok()
                    .filter(|handle| !handle.is_invalid())
            })
            .and_then(WindowFinder::root_of)
    }

    pub fn is_shown_at(&self, element: &UiElement, point: Point) -> bool {
        self.element_at(point).is_some_and(|hit| {
            self.is_part_of(&hit, &Landmark::new(element.clone()))
                || self
                    .with_ancestors(element)
                    .any(|ancestor| self.are_same(&ancestor, &hit))
        })
    }

    pub fn landmark_at(&self, point: Point) -> Option<Landmark> {
        self.element_at(point)
            .map(Landmark::new)
            .filter(|landmark| self.is_still_at(landmark, point))
    }

    pub fn is_still_at(&self, landmark: &Landmark, point: Point) -> bool {
        self.element_at(point)
            .is_some_and(|hit| self.is_part_of(&hit, landmark))
    }

    pub fn ignores_early_presses(element: &UiElement) -> bool {
        unsafe { element.CurrentClassName() }
            .is_ok_and(|class| class.display().to_string() == BROWSER_DIALOG_BUTTON_CLASS)
    }

    pub fn has_focus_within(&self, element: &UiElement) -> bool {
        unsafe { self.automation.GetFocusedElement() }.is_ok_and(|focused| {
            self.with_ancestors(&focused)
                .any(|layer| self.are_same(&layer, element))
        })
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

    pub fn main_text(&mut self, window: HWND) -> Result<MainText> {
        let started_at = Instant::now();
        let mut holder = self.main_text_holder(window)?;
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
        most_prominent(holders)
            .map(|element| TextHolder { element, shows_pdf })
            .context("no readable text was found there; try include=[\"ocr\"]")
    }

    fn find_by_spellings(
        &self,
        window: HWND,
        label: &str,
    ) -> windows::core::Result<Vec<FoundElement>> {
        let is_on_screen = all_of(
            &self.automation,
            &[(UIA_IsOffscreenPropertyId, VARIANT::from(false))],
        )?;
        let matches = spellings(label)
            .iter()
            .map(|spelling| unsafe {
                let has_label = self.automation.CreatePropertyConditionEx(
                    UIA_NamePropertyId,
                    &VARIANT::from(spelling.as_str()),
                    Self::LENIENT_TEXT_MATCH,
                )?;
                let condition = self
                    .automation
                    .CreateAndCondition(&has_label, &is_on_screen)?;
                self.automation
                    .ElementFromHandle(window)?
                    .FindAllBuildCache(TreeScope_Subtree, &condition, &*self.element_request)
                    .map(|matches| ElementSnapshot::items(&matches))
            })
            .collect::<windows::core::Result<Vec<_>>>()?;
        let mut found = Self::describe_all(matches.concat());
        found.retain(|found| !found.info.area.is_empty());
        Ok(found)
    }

    fn best_match(&self, found: Vec<FoundElement>, wanted: &str) -> Option<LabelMatch> {
        let mut candidates: Vec<LabelMatch> = found
            .into_iter()
            .filter_map(|control| {
                let name = comparable(control.info.name.trim());
                contains_words(&name, wanted).then(|| LabelMatch {
                    fit: LabelFit {
                        is_exact: name == wanted,
                        is_interactive: INTERACTIVE_ROLES.contains(&control.info.role),
                        is_enabled: control.info.is_enabled,
                    },
                    control,
                })
            })
            .collect();
        candidates
            .sort_by_key(|candidate| (Reverse(candidate.fit), candidate.control.info.name.len()));
        candidates.into_iter().find(|candidate| {
            candidate.fit.is_interactive || !self.is_part_of_tooltip(&candidate.control.element)
        })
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
            root.FindAllBuildCache(
                TreeScope_Subtree,
                &all_of(&self.automation, &wanted)?,
                &*self.element_request,
            )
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

    fn is_part_of_tooltip(&self, element: &IUIAutomationElement) -> bool {
        self.with_ancestors(element)
            .take(Self::LAYERS_INSIDE_A_CONTROL)
            .any(|layer| Self::has_tooltip_role(&layer))
    }

    fn has_tooltip_role(element: &IUIAutomationElement) -> bool {
        unsafe { element.CurrentControlType() }.is_ok_and(|role| role == UIA_ToolTipControlTypeId)
    }

    fn with_ancestors(
        &self,
        element: &IUIAutomationElement,
    ) -> impl Iterator<Item = IUIAutomationElement> {
        let walker = unsafe { self.automation.RawViewWalker() }.ok();
        std::iter::successors(Some(element.clone()), move |current| {
            unsafe { walker.as_ref()?.GetParentElement(current) }.ok()
        })
        .take(Self::DEEPEST_NESTING)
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

    fn element_at(&self, point: Point) -> Option<UiElement> {
        unsafe { self.automation.ElementFromPoint(point.into()) }
            .ok()
            .map(UiElement::new)
    }

    fn is_part_of(&self, element: &IUIAutomationElement, landmark: &Landmark) -> bool {
        self.with_ancestors(element)
            .take(Self::LAYERS_INSIDE_A_CONTROL)
            .any(|layer| self.are_same(&layer, &landmark.element) || landmark.reads_like(&layer))
    }

    fn are_same(&self, first: &IUIAutomationElement, second: &IUIAutomationElement) -> bool {
        unsafe { self.automation.CompareElements(first, second) }
            .is_ok_and(|are_same| are_same.as_bool())
    }
}

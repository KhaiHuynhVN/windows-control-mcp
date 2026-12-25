use std::collections::{HashMap, HashSet, VecDeque};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomation, IUIAutomationCacheRequest, IUIAutomationElement, IUIAutomationElementArray,
    TreeScope, TreeScope_Children, TreeScope_Descendants, TreeScope_Element, TreeScope_Subtree,
    UIA_CONTROLTYPE_ID, UIA_ClassNamePropertyId, UIA_ControlTypePropertyId,
    UIA_DocumentControlTypeId, UIA_IsKeyboardFocusablePropertyId, UIA_IsOffscreenPropertyId,
    UIA_MenuBarControlTypeId, UIA_MenuItemControlTypeId, UIA_PROPERTY_ID, UIA_PaneControlTypeId,
    UIA_TitleBarControlTypeId, UIA_WindowControlTypeId,
};

use super::constants::{ITEM_ROLES, ROLES_WITHOUT_OWN_CONTENT};
use super::element_snapshot::ElementSnapshot;
use super::element_tree::ElementTree;
use super::helpers::{all_of, snapshot_request};
use super::models::{Effort, ElementInfo};
use super::mta_shared::MtaShared;
use crate::window::{ChildWindows, WindowFinder};

pub struct TreeReader {
    automation: MtaShared<IUIAutomation>,
    whole_request: MtaShared<IUIAutomationCacheRequest>,
    level_request: MtaShared<IUIAutomationCacheRequest>,
    single_request: MtaShared<IUIAutomationCacheRequest>,
    awakened_windows: HashSet<isize>,
    windows_with_partial_listing: HashSet<isize>,
    windows_read_in_parts: HashMap<isize, Instant>,
    slowly_drawn_windows: HashSet<isize>,
}

impl TreeReader {
    const CHROMIUM_CLASS_PREFIX: &str = "Chrome_WidgetWin";
    const CHROMIUM_CAPTION_BUTTON_CLASSES: [&str; 2] = ["WindowsCaptionButton", "WinCaptionButton"];
    const LONGEST_BUILD_OF_MAIN_PAGE: Duration = Duration::from_secs(2);
    const LONGEST_BUILD_OF_POPUP_PAGE: Duration = Duration::from_millis(300);
    const LONGEST_PARTIAL_LISTING: Duration = Duration::from_millis(1500);
    const RETRY_INTERVAL: Duration = Duration::from_millis(100);
    const LONGEST_READING_OF_PARTS: Duration = Duration::from_secs(5);
    const LONGEST_READING_BY_LEVEL: Duration = Duration::from_secs(3);
    const TIME_UNTIL_TRUSTED_AGAIN: Duration = Duration::from_secs(60);
    const STEPS_TO_JUDGE_SPEED: u32 = 5;
    const SLOW_STEP: Duration = Duration::from_millis(8);
    const ROLES_IN_AN_EMPTY_WINDOW: [UIA_CONTROLTYPE_ID; 5] = [
        UIA_WindowControlTypeId,
        UIA_PaneControlTypeId,
        UIA_TitleBarControlTypeId,
        UIA_MenuBarControlTypeId,
        UIA_MenuItemControlTypeId,
    ];

    pub fn new(automation: MtaShared<IUIAutomation>) -> Result<Self> {
        let one_level = TreeScope(TreeScope_Element.0 | TreeScope_Children.0);
        Ok(Self {
            whole_request: MtaShared::new(snapshot_request(&automation, TreeScope_Subtree)?),
            level_request: MtaShared::new(snapshot_request(&automation, one_level)?),
            single_request: MtaShared::new(snapshot_request(&automation, TreeScope_Element)?),
            automation,
            awakened_windows: HashSet::new(),
            windows_with_partial_listing: HashSet::new(),
            windows_read_in_parts: HashMap::new(),
            slowly_drawn_windows: HashSet::new(),
        })
    }

    pub fn read(&mut self, window: HWND, effort: Effort) -> Result<ElementTree> {
        if !self.must_read_in_parts(window) {
            self.awaken(window);
            if let Ok(tree) = self.read_at_once(window) {
                return Ok(tree);
            }
            self.read_in_parts_for_a_while(window);
        }
        self.read_in_parts(window, effort)
    }

    pub fn must_read_in_parts(&self, window: HWND) -> bool {
        let has_failed_lately = self
            .windows_read_in_parts
            .get(&(window.0 as isize))
            .is_some_and(|failed_at| failed_at.elapsed() < Self::TIME_UNTIL_TRUSTED_AGAIN);
        has_failed_lately || ChildWindows::has_wpf_content(window)
    }

    pub fn read_in_parts_for_a_while(&mut self, window: HWND) {
        self.windows_read_in_parts
            .insert(window.0 as isize, Instant::now());
    }

    pub fn awaken(&mut self, window: HWND) {
        let is_awake = self.awakened_windows.contains(&(window.0 as isize));
        if is_awake || !Self::holds_chromium_page(window) {
            return;
        }
        self.awakened_windows.insert(window.0 as isize);
        let longest_wait = if WindowFinder::is_popup(window.into()) {
            Self::LONGEST_BUILD_OF_POPUP_PAGE
        } else {
            Self::LONGEST_BUILD_OF_MAIN_PAGE
        };
        let started_at = Instant::now();
        while !self.has_page_with_content(window) && started_at.elapsed() < longest_wait {
            thread::sleep(Self::RETRY_INTERVAL);
        }
    }

    pub fn has_controls(&self, window: HWND) -> bool {
        if ChildWindows::has_wpf_content(window) {
            return self.has_controls_at_first_level(window);
        }
        let find_control = || unsafe {
            let is_usable = all_of(
                &self.automation,
                &[
                    (UIA_IsKeyboardFocusablePropertyId, VARIANT::from(true)),
                    (UIA_IsOffscreenPropertyId, VARIANT::from(false)),
                ],
            )?;
            let is_control = Self::parts_of_an_empty_window(window)
                .into_iter()
                .try_fold(is_usable, |condition, part| {
                    self.automation.CreateAndCondition(
                        &condition,
                        &self
                            .automation
                            .CreateNotCondition(&all_of(&self.automation, &[part])?)?,
                    )
                })?;
            self.automation
                .ElementFromHandle(window)?
                .FindFirst(TreeScope_Descendants, &is_control)
        };
        find_control().is_ok_and(|_: IUIAutomationElement| true)
    }

    fn parts_of_an_empty_window(window: HWND) -> Vec<(UIA_PROPERTY_ID, VARIANT)> {
        let with_role =
            |role: UIA_CONTROLTYPE_ID| (UIA_ControlTypePropertyId, VARIANT::from(role.0));
        let with_class = |class: &str| (UIA_ClassNamePropertyId, VARIANT::from(class));
        let mut parts = Self::ROLES_IN_AN_EMPTY_WINDOW.map(with_role).to_vec();
        if Self::is_drawn_by_chromium(window) {
            parts.push(with_role(UIA_DocumentControlTypeId));
            parts.extend(Self::CHROMIUM_CAPTION_BUTTON_CLASSES.map(with_class));
        }
        parts
    }

    fn is_drawn_by_chromium(window: HWND) -> bool {
        WindowFinder::class_name(window).starts_with(Self::CHROMIUM_CLASS_PREFIX)
    }

    fn holds_chromium_page(window: HWND) -> bool {
        if Self::is_drawn_by_chromium(window) {
            ChildWindows::has_chromium_page(window)
        } else {
            ChildWindows::shows_chromium_page(window)
        }
    }

    fn has_controls_at_first_level(&self, window: HWND) -> bool {
        unsafe { self.automation.ElementFromHandle(window) }
            .and_then(|element| self.read_level(&element))
            .is_ok_and(|level| {
                ElementSnapshot::children(&level).iter().any(|child| {
                    !ElementSnapshot::area(child).is_empty()
                        && !Self::belongs_to_empty_window(child)
                })
            })
    }

    fn belongs_to_empty_window(element: &IUIAutomationElement) -> bool {
        unsafe { element.CachedControlType() }
            .is_ok_and(|role| Self::ROLES_IN_AN_EMPTY_WINDOW.contains(&role))
    }

    fn read_at_once(&mut self, window: HWND) -> windows::core::Result<ElementTree> {
        let started_at = Instant::now();
        loop {
            let root = self.read_whole(window)?;
            let is_known_as_partial = self
                .windows_with_partial_listing
                .contains(&(window.0 as isize));
            let is_complete = Self::lists_usable_control(&root)
                || is_known_as_partial
                || !self.has_controls(window);
            let is_out_of_time = started_at.elapsed() >= Self::LONGEST_PARTIAL_LISTING;
            if is_complete || is_out_of_time {
                if !is_complete {
                    self.windows_with_partial_listing.insert(window.0 as isize);
                }
                let mut tree = ElementTree::default();
                tree.add_with_descendants(None, root);
                return Ok(tree);
            }
            thread::sleep(Self::RETRY_INTERVAL);
        }
    }

    fn read_in_parts(&mut self, window: HWND, effort: Effort) -> Result<ElementTree> {
        let mut tree = ElementTree::default();
        let element = unsafe { self.automation.ElementFromHandle(window) }.context(
            "the app did not list its elements in time; use include=[\"image\",\"ocr\"] instead",
        )?;
        let root = tree.add(None, self.read_alone(&element)?);
        let native_parts = ChildWindows::largest_without_wpf(window);
        let started_at = Instant::now();
        for &part in &native_parts {
            if started_at.elapsed() >= Self::LONGEST_READING_OF_PARTS {
                tree.is_incomplete = true;
                break;
            }
            if let Ok(part) = self.read_whole(part) {
                tree.add_with_descendants(Some(root), part);
            }
        }
        let is_worth_judging =
            effort == Effort::Quick || self.slowly_drawn_windows.contains(&(window.0 as isize));
        if is_worth_judging && self.answers_slowly(&element) {
            tree.is_incomplete = true;
            return Ok(tree);
        }
        if self.read_by_level(&mut tree, root, &native_parts) {
            self.slowly_drawn_windows.remove(&(window.0 as isize));
        } else {
            self.slowly_drawn_windows.insert(window.0 as isize);
            tree.is_incomplete = true;
        }
        Ok(tree)
    }

    fn read_by_level(&self, tree: &mut ElementTree, root: usize, read_already: &[HWND]) -> bool {
        let started_at = Instant::now();
        let mut is_finished = true;
        let mut unread = VecDeque::from([root]);
        while let Some(parent) = unread.pop_front() {
            if started_at.elapsed() >= Self::LONGEST_READING_BY_LEVEL {
                is_finished = false;
                break;
            }
            let Ok(level) = self.read_level(&tree.branch(parent).element) else {
                continue;
            };
            ElementSnapshot::children(&level)
                .into_iter()
                .filter(|child| {
                    ElementSnapshot::window_handle(child)
                        .is_none_or(|handle| !read_already.contains(&handle))
                })
                .for_each(|child| {
                    let index = tree.add(Some(parent), child);
                    if Self::may_hold_more(&tree.branch(index).info) {
                        unread.push_back(index);
                    }
                });
        }
        is_finished
    }

    fn read_alone(
        &self,
        element: &IUIAutomationElement,
    ) -> windows::core::Result<IUIAutomationElement> {
        unsafe { element.BuildUpdatedCache(&*self.single_request) }
    }

    fn read_whole(&self, window: HWND) -> windows::core::Result<IUIAutomationElement> {
        unsafe {
            self.automation
                .ElementFromHandleBuildCache(window, &*self.whole_request)
        }
    }

    fn read_level(
        &self,
        element: &IUIAutomationElement,
    ) -> windows::core::Result<IUIAutomationElement> {
        unsafe { element.BuildUpdatedCache(&*self.level_request) }
    }

    fn may_hold_more(info: &ElementInfo) -> bool {
        let speaks_for_its_content =
            ROLES_WITHOUT_OWN_CONTENT.contains(&info.role) && !info.name.is_empty();
        let is_closed_page = info.area.is_empty() && ITEM_ROLES.contains(&info.role);
        let is_open_page = info.is_selected == Some(true);
        let is_shown = !info.is_offscreen && !is_closed_page;
        (is_shown || is_open_page) && !speaks_for_its_content
    }

    fn answers_slowly(&self, element: &IUIAutomationElement) -> bool {
        let Ok(walker) = (unsafe { self.automation.ControlViewWalker() }) else {
            return false;
        };
        let started_at = Instant::now();
        let mut sibling = unsafe { walker.GetFirstChildElement(element) }.ok();
        for _ in 1..Self::STEPS_TO_JUDGE_SPEED {
            sibling =
                sibling.and_then(|current| unsafe { walker.GetNextSiblingElement(&current) }.ok());
        }
        started_at.elapsed() >= Self::SLOW_STEP * Self::STEPS_TO_JUDGE_SPEED
    }

    fn lists_usable_control(element: &IUIAutomationElement) -> bool {
        ElementSnapshot::children(element).iter().any(|child| {
            let is_usable =
                ElementSnapshot::accepts_keyboard(child) && !Self::belongs_to_empty_window(child);
            is_usable || Self::lists_usable_control(child)
        })
    }

    fn has_page_with_content(&self, window: HWND) -> bool {
        let find_pages = || unsafe {
            let is_page = all_of(
                &self.automation,
                &[(
                    UIA_ControlTypePropertyId,
                    VARIANT::from(UIA_DocumentControlTypeId.0),
                )],
            )?;
            self.automation
                .ElementFromHandle(window)?
                .FindAll(TreeScope_Subtree, &is_page)
        };
        let Ok(walker) = (unsafe { self.automation.RawViewWalker() }) else {
            return true;
        };
        find_pages().is_ok_and(|pages: IUIAutomationElementArray| {
            ElementSnapshot::items(&pages)
                .iter()
                .any(|page| unsafe { walker.GetFirstChildElement(page) }.is_ok())
        })
    }
}

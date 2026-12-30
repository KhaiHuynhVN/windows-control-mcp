use windows::Win32::UI::Accessibility::IUIAutomationElement;

use super::constants::{DECORATIVE_ROLES, INTERACTIVE_ROLES};
use super::element_snapshot::ElementSnapshot;
use super::models::{ElementInfo, ElementQuery, FoundElement, Sight, UiElement};
use crate::geometry::Area;
use crate::text::comparable;
use crate::window::WindowClipper;

#[derive(Default)]
pub struct ElementTree {
    branches: Vec<ElementBranch>,
    pub is_incomplete: bool,
}

pub struct ElementBranch {
    pub element: UiElement,
    pub info: ElementInfo,
    room: Option<Area>,
    children: Vec<usize>,
}

impl ElementTree {
    pub fn add(&mut self, parent: Option<usize>, element: IUIAutomationElement) -> usize {
        let index = self.branches.len();
        let info = ElementSnapshot::describe(&element);
        let own_window = ElementSnapshot::window_handle(&element);
        let room = own_window.map_or_else(
            || parent.and_then(|parent| self.branches[parent].room),
            WindowClipper::room_around,
        );
        let shown_part = WindowClipper::part_shown(info.area, own_window, room);
        self.branches.push(ElementBranch {
            info: info.showing_only(shown_part),
            element: UiElement::new(element),
            room,
            children: Vec::new(),
        });
        if let Some(parent) = parent {
            self.branches[parent].children.push(index);
        }
        index
    }

    pub fn add_with_descendants(&mut self, parent: Option<usize>, element: IUIAutomationElement) {
        let children = ElementSnapshot::children(&element);
        let index = self.add(parent, element);
        children
            .into_iter()
            .for_each(|child| self.add_with_descendants(Some(index), child));
    }

    pub fn branch(&self, index: usize) -> &ElementBranch {
        &self.branches[index]
    }

    pub fn listing(&self, query: &ElementQuery, sight: Sight) -> Vec<FoundElement> {
        let mut found = Vec::new();
        if !self.branches.is_empty() {
            self.collect(0, 0, None, query, sight, &mut found);
        }
        found
    }

    pub fn shown_with_role(&self, roles: &[&str]) -> Vec<FoundElement> {
        self.branches
            .iter()
            .filter(|branch| roles.contains(&branch.info.role) && !branch.info.is_offscreen)
            .map(|branch| FoundElement {
                element: branch.element.clone(),
                info: branch.info.clone(),
            })
            .collect()
    }

    fn collect(
        &self,
        index: usize,
        depth: usize,
        parent: Option<&ElementInfo>,
        query: &ElementQuery,
        sight: Sight,
        found: &mut Vec<FoundElement>,
    ) {
        let ElementBranch {
            element,
            info,
            children,
            ..
        } = &self.branches[index];
        let is_where_wanted = match sight {
            Sight::InSight => info.is_in_sight() && Self::is_inside(info, query),
            Sight::OutOfSight => !info.is_in_sight(),
        };
        let is_listed =
            is_where_wanted && Self::is_worth_listing(info, parent) && Self::matches(info, query);
        if is_listed {
            found.push(FoundElement {
                element: element.clone(),
                info: ElementInfo {
                    depth,
                    ..info.clone()
                },
            });
        }
        let child_depth = depth + usize::from(is_listed);
        children
            .iter()
            .for_each(|&child| self.collect(child, child_depth, Some(info), query, sight, found));
    }

    fn is_worth_listing(info: &ElementInfo, parent: Option<&ElementInfo>) -> bool {
        let is_interactive = INTERACTIVE_ROLES.contains(&info.role);
        let repeats_parent = parent.is_some_and(|parent| {
            parent.name == info.name && (parent.role == info.role || !is_interactive)
        });
        !DECORATIVE_ROLES.contains(&info.role)
            && !repeats_parent
            && (is_interactive || !info.name.is_empty())
    }

    fn is_inside(info: &ElementInfo, query: &ElementQuery) -> bool {
        query
            .inside
            .is_none_or(|inside| info.area.intersection(inside).is_some())
    }

    fn matches(info: &ElementInfo, query: &ElementQuery) -> bool {
        query.find.as_ref().is_none_or(|wanted| {
            let wanted = comparable(wanted);
            [
                info.name.as_str(),
                info.role,
                info.automation_id.as_str(),
                info.value.as_deref().unwrap_or_default(),
            ]
            .iter()
            .any(|text| comparable(text).contains(&wanted))
        })
    }
}

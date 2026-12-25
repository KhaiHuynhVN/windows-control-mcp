use windows::Win32::UI::Accessibility::IUIAutomationElement;

use super::constants::{DECORATIVE_ROLES, INTERACTIVE_ROLES};
use super::element_snapshot::ElementSnapshot;
use super::models::{ElementInfo, ElementQuery, FoundElement, UiElement};
use crate::text::comparable;

#[derive(Default)]
pub struct ElementTree {
    branches: Vec<ElementBranch>,
    pub is_incomplete: bool,
}

pub struct ElementBranch {
    pub element: UiElement,
    pub info: ElementInfo,
    children: Vec<usize>,
}

impl ElementTree {
    pub fn add(&mut self, parent: Option<usize>, element: IUIAutomationElement) -> usize {
        let index = self.branches.len();
        self.branches.push(ElementBranch {
            info: ElementSnapshot::describe(&element),
            element: UiElement::new(element),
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

    pub fn listing(&self, query: &ElementQuery) -> Vec<FoundElement> {
        let mut found = Vec::new();
        if !self.branches.is_empty() {
            self.collect(0, 0, None, query, &mut found);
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
        found: &mut Vec<FoundElement>,
    ) {
        let ElementBranch {
            element,
            info,
            children,
        } = &self.branches[index];
        let is_listed = Self::is_worth_listing(info, parent) && Self::matches(info, query);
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
            .for_each(|&child| self.collect(child, child_depth, Some(info), query, found));
    }

    fn is_worth_listing(info: &ElementInfo, parent: Option<&ElementInfo>) -> bool {
        let is_interactive = INTERACTIVE_ROLES.contains(&info.role);
        let repeats_parent = parent.is_some_and(|parent| {
            parent.name == info.name && (parent.role == info.role || !is_interactive)
        });
        !info.is_offscreen
            && !info.area.is_empty()
            && !DECORATIVE_ROLES.contains(&info.role)
            && !repeats_parent
            && (is_interactive || !info.name.is_empty())
    }

    fn matches(info: &ElementInfo, query: &ElementQuery) -> bool {
        let is_inside = query
            .inside
            .is_none_or(|inside| info.area.intersection(inside).is_some());
        let has_text = query.find.as_ref().is_none_or(|wanted| {
            let wanted = comparable(wanted);
            [
                info.name.as_str(),
                info.role,
                info.automation_id.as_str(),
                info.value.as_deref().unwrap_or_default(),
            ]
            .iter()
            .any(|text| comparable(text).contains(&wanted))
        });
        is_inside && has_text
    }
}

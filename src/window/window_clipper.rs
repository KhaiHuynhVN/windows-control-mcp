use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::MapWindowPoints;
use windows::Win32::UI::WindowsAndMessaging::{
    GA_PARENT, GetAncestor, GetClientRect, GetDesktopWindow,
};

use super::window_finder::WindowFinder;
use crate::geometry::{Area, Point};
use crate::screen::Monitors;

pub struct WindowClipper;

impl WindowClipper {
    pub fn room_around(window: HWND) -> Option<Area> {
        WindowFinder::root_of(window)
            .filter(|&root| WindowFinder::is_on_screen(root))
            .and_then(|root| {
                WindowFinder::visible_area(root.handle()).intersection(Monitors::whole_desktop())
            })
    }

    pub fn part_shown(area: Area, own_window: Option<HWND>, room: Option<Area>) -> Option<Area> {
        let in_room = room.map_or(Some(area), |room| area.intersection(room))?;
        own_window.map_or(Some(in_room), |window| {
            Self::part_shown_by_parents(window, in_room)
        })
    }

    fn part_shown_by_parents(child: HWND, area: Area) -> Option<Area> {
        let desktop = unsafe { GetDesktopWindow() };
        let parent_of = |window: HWND| {
            let parent = unsafe { GetAncestor(window, GA_PARENT) };
            (!parent.is_invalid() && parent != desktop).then_some(parent)
        };
        std::iter::successors(parent_of(child), |&window| parent_of(window))
            .try_fold(area, |shown, parent| {
                shown.intersection(Self::client_area(parent))
            })
    }

    fn client_area(window: HWND) -> Area {
        let mut client = RECT::default();
        unsafe {
            let _ = GetClientRect(window, &mut client);
        }
        let mut corners = [
            POINT {
                x: client.left,
                y: client.top,
            },
            POINT {
                x: client.right,
                y: client.bottom,
            },
        ];
        unsafe { MapWindowPoints(Some(window), None, &mut corners) };
        let [first, last] = corners.map(Point::from);
        Area::new(first.x, first.y, last.x - first.x, last.y - first.y)
    }
}

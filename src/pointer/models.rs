use windows::Win32::UI::WindowsAndMessaging::HCURSOR;

use crate::geometry::{Area, Point};
use crate::screen::BitmapCanvas;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointerLook {
    pub cursor: Option<HCURSOR>,
    pub scale_percent: u32,
}

#[derive(Clone, Debug)]
pub struct CursorImage {
    pub area_around_hot_spot: Area,
    pub solid_pixels: Vec<bool>,
}

pub struct PointerPicture {
    pub canvas: BitmapCanvas,
    pub area_around_hot_spot: Area,
}

impl CursorImage {
    pub fn is_solid_at(&self, point: Point) -> bool {
        let area = self.area_around_hot_spot;
        area.contains(point) && {
            let (column, row) = (point.x - area.left, point.y - area.top);
            self.solid_pixels[(row * area.width + column) as usize]
        }
    }

    pub fn outline(&self) -> Vec<Point> {
        let area = self.area_around_hot_spot;
        (area.top..area.bottom())
            .flat_map(|y| (area.left..area.right()).map(move |x| Point::new(x, y)))
            .filter(|&point| self.is_solid_at(point) && self.touches_outside(point))
            .collect()
    }

    fn touches_outside(&self, Point { x, y }: Point) -> bool {
        [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]
            .iter()
            .any(|&(x, y)| !self.is_solid_at(Point::new(x, y)))
    }
}

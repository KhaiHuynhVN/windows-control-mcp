use windows::Win32::UI::WindowsAndMessaging::HCURSOR;

use crate::geometry::{Area, Point};
use crate::screen::BitmapCanvas;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointerLook {
    pub cursor: Option<HCURSOR>,
    pub scale_percent: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct CursorPixel {
    pub opacity: f64,
    pub brightness: f64,
}

#[derive(Clone, Debug)]
pub struct CursorImage {
    pub area_around_hot_spot: Area,
    pub pixels: Vec<CursorPixel>,
}

pub struct PointerPicture {
    pub canvas: BitmapCanvas,
    pub area_around_hot_spot: Area,
}

impl CursorPixel {
    const HALF: f64 = 0.5;

    pub const fn is_solid(self) -> bool {
        self.opacity >= Self::HALF
    }

    pub const fn is_bright(self) -> bool {
        self.is_solid() && self.brightness >= Self::HALF
    }
}

impl CursorImage {
    pub fn pixel_at(&self, point: Point) -> Option<CursorPixel> {
        let area = self.area_around_hot_spot;
        area.contains(point).then(|| {
            let (column, row) = (point.x - area.left, point.y - area.top);
            self.pixels[(row * area.width + column) as usize]
        })
    }

    pub fn is_solid_at(&self, point: Point) -> bool {
        self.pixel_at(point).is_some_and(CursorPixel::is_solid)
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

use crate::geometry::{Area, Point};

pub fn distance_to_pill((x, y): (f64, f64), [left, top, width, height]: [f64; 4]) -> f64 {
    let radius = height / 2.0;
    let nearest_x = x.clamp(left + radius, left + width - radius);
    (x - nearest_x).hypot(y - top - radius) - radius
}

pub fn distance_between(first: Point, second: Point) -> f64 {
    f64::from(first.x - second.x).hypot(f64::from(first.y - second.y))
}

pub fn center_of_pixel(pixel: Point) -> (f64, f64) {
    (f64::from(pixel.x) + 0.5, f64::from(pixel.y) + 0.5)
}

pub fn rounded_outward([left, top, width, height]: [f64; 4]) -> Area {
    let (first_column, first_row) = (left.floor() as i32, top.floor() as i32);
    Area::new(
        first_column,
        first_row,
        (left + width).ceil() as i32 - first_column,
        (top + height).ceil() as i32 - first_row,
    )
}

use std::fmt;

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{POINT, RECT};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    pub fn nearest_to([x, y]: [f64; 2]) -> Self {
        Self::new(x.round() as i32, y.round() as i32)
    }

    pub fn distance_to(self, other: Self) -> f64 {
        f64::from(other.x - self.x).hypot(f64::from(other.y - self.y))
    }
}

impl From<Point> for [f64; 2] {
    fn from(point: Point) -> Self {
        [f64::from(point.x), f64::from(point.y)]
    }
}

impl From<Point> for POINT {
    fn from(point: Point) -> Self {
        Self {
            x: point.x,
            y: point.y,
        }
    }
}

impl From<POINT> for Point {
    fn from(point: POINT) -> Self {
        Self::new(point.x, point.y)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

impl Area {
    pub const fn new(left: i32, top: i32, width: i32, height: i32) -> Self {
        Self {
            left,
            top,
            width,
            height,
        }
    }

    pub const fn right(self) -> i32 {
        self.left + self.width
    }

    pub const fn bottom(self) -> i32 {
        self.top + self.height
    }

    pub const fn center(self) -> Point {
        Point::new(self.left + self.width / 2, self.top + self.height / 2)
    }

    pub const fn is_empty(self) -> bool {
        self.width <= 0 || self.height <= 0
    }

    pub const fn pixel_count(self) -> u64 {
        if self.is_empty() {
            0
        } else {
            self.width as u64 * self.height as u64
        }
    }

    pub const fn contains(self, point: Point) -> bool {
        point.x >= self.left
            && point.x < self.right()
            && point.y >= self.top
            && point.y < self.bottom()
    }

    pub fn evenly_spread_points(self, per_side: i32) -> impl Iterator<Item = Point> {
        let part_of = move |length: i32, index: i32| length * (2 * index + 1) / (2 * per_side);
        (0..per_side * per_side).map(move |index| {
            Point::new(
                self.left + part_of(self.width, index % per_side),
                self.top + part_of(self.height, index / per_side),
            )
        })
    }

    pub fn nearest_point_to(self, point: Point) -> Point {
        Point::new(
            point.x.min(self.right() - 1).max(self.left),
            point.y.min(self.bottom() - 1).max(self.top),
        )
    }

    pub fn intersection(self, other: Self) -> Option<Self> {
        let left = self.left.max(other.left);
        let top = self.top.max(other.top);
        let shared = Self::new(
            left,
            top,
            self.right().min(other.right()) - left,
            self.bottom().min(other.bottom()) - top,
        );
        (!shared.is_empty()).then_some(shared)
    }

    pub fn enclosing(self, other: Self) -> Self {
        let left = self.left.min(other.left);
        let top = self.top.min(other.top);
        Self::new(
            left,
            top,
            self.right().max(other.right()) - left,
            self.bottom().max(other.bottom()) - top,
        )
    }

    pub const fn moved_by(self, dx: i32, dy: i32) -> Self {
        Self::new(self.left + dx, self.top + dy, self.width, self.height)
    }

    pub const fn grown_by(self, margin: i32) -> Self {
        Self::new(
            self.left - margin,
            self.top - margin,
            self.width + 2 * margin,
            self.height + 2 * margin,
        )
    }
}

impl From<RECT> for Area {
    fn from(rect: RECT) -> Self {
        Self::new(
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
        )
    }
}

impl fmt::Display for Area {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{},{} {}x{}",
            self.left, self.top, self.width, self.height
        )
    }
}

#[derive(Clone, Debug)]
pub struct Route {
    corners: Vec<Point>,
    leg_lengths: Vec<f64>,
}

impl Route {
    const FARTHEST_CUT_AT_CORNERS: f64 = 2.0;

    pub fn through(corners: &[Point]) -> Option<Self> {
        (!corners.is_empty()).then(|| Self {
            corners: corners.to_vec(),
            leg_lengths: corners
                .windows(2)
                .map(|leg| leg[0].distance_to(leg[1]))
                .collect(),
        })
    }

    pub fn between(start: Point, end: Point) -> Self {
        Self {
            corners: vec![start, end],
            leg_lengths: vec![start.distance_to(end)],
        }
    }

    pub fn length(&self) -> f64 {
        self.leg_lengths.iter().sum()
    }

    pub const fn leg_count(&self) -> usize {
        self.leg_lengths.len()
    }

    pub fn start(&self) -> Point {
        self.corners[0]
    }

    pub fn end(&self) -> Point {
        self.corners[self.corners.len() - 1]
    }

    pub fn sideways(&self) -> [f64; 2] {
        let (start, end) = (self.start(), self.end());
        let distance = start.distance_to(end);
        if distance == 0.0 {
            return [0.0; 2];
        }
        [
            f64::from(start.y - end.y) / distance,
            f64::from(end.x - start.x) / distance,
        ]
    }

    pub fn corners_cut_between(&self, nearest: f64, farthest: f64) -> Vec<Point> {
        let [start, end] = [nearest, farthest].map(|distance| self.place_after(distance));
        self.leg_lengths
            .iter()
            .scan(0.0, |distance, length| {
                *distance += length;
                Some(*distance)
            })
            .zip(&self.corners[1..])
            .filter(|&(distance, _)| nearest < distance && distance < farthest)
            .fold(Vec::new(), |mut cut_corners, (_, &corner)| {
                let last_place = cut_corners.last().copied().map_or(start, Into::into);
                let cut = Self::distance_to_leg(corner.into(), last_place, end);
                if cut > Self::FARTHEST_CUT_AT_CORNERS {
                    cut_corners.push(corner);
                }
                cut_corners
            })
    }

    pub fn place_after(&self, distance: f64) -> [f64; 2] {
        let mut remaining = distance;
        for (leg, &length) in self.corners.windows(2).zip(&self.leg_lengths) {
            if remaining <= length && length > 0.0 {
                return Self::part_way(leg[0], leg[1], remaining / length);
            }
            remaining -= length;
        }
        self.beyond_end(remaining)
    }

    fn beyond_end(&self, distance: f64) -> [f64; 2] {
        let end = self.end();
        self.corners
            .windows(2)
            .zip(&self.leg_lengths)
            .rfind(|&(_, &length)| length > 0.0)
            .map_or_else(
                || Self::part_way(end, end, 0.0),
                |(leg, &length)| Self::part_way(leg[0], leg[1], 1.0 + distance / length),
            )
    }

    fn distance_to_leg(place: [f64; 2], start: [f64; 2], end: [f64; 2]) -> f64 {
        let leg = [end[0] - start[0], end[1] - start[1]];
        let offset = [place[0] - start[0], place[1] - start[1]];
        let squared_length = leg[0] * leg[0] + leg[1] * leg[1];
        let share = if squared_length == 0.0 {
            0.0
        } else {
            ((offset[0] * leg[0] + offset[1] * leg[1]) / squared_length).clamp(0.0, 1.0)
        };
        (offset[0] - leg[0] * share).hypot(offset[1] - leg[1] * share)
    }

    fn part_way(from: Point, to: Point, share: f64) -> [f64; 2] {
        [
            f64::from(from.x) + f64::from(to.x - from.x) * share,
            f64::from(from.y) + f64::from(to.y - from.y) * share,
        ]
    }
}

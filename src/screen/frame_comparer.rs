use super::models::{Frame, FrameChange};
use crate::geometry::Area;

pub struct FrameComparer;

impl FrameComparer {
    pub fn compare(before: &Frame, after: &Frame) -> FrameChange {
        if before.area != after.area {
            return FrameChange {
                changed_pixels: after.area.pixel_count(),
                area: Some(after.area),
            };
        }
        (0..after.area.height as usize)
            .filter(|&row| before.row(row) != after.row(row))
            .map(|row| Self::compare_row(before, after, row))
            .fold(FrameChange::default(), Self::merge)
    }

    fn compare_row(before: &Frame, after: &Frame, row: usize) -> FrameChange {
        let changed_columns = before
            .row(row)
            .chunks_exact(Frame::BYTES_PER_PIXEL)
            .zip(after.row(row).chunks_exact(Frame::BYTES_PER_PIXEL))
            .enumerate()
            .filter(|(_, (old_pixel, new_pixel))| old_pixel != new_pixel)
            .map(|(column, _)| column as i32);
        let (count, first, last) = changed_columns
            .fold((0, i32::MAX, i32::MIN), |(count, first, last), column| {
                (count + 1, first.min(column), last.max(column))
            });
        FrameChange {
            changed_pixels: count,
            area: (count > 0).then(|| {
                Area::new(
                    after.area.left + first,
                    after.area.top + row as i32,
                    last - first + 1,
                    1,
                )
            }),
        }
    }

    fn merge(total: FrameChange, row: FrameChange) -> FrameChange {
        FrameChange {
            changed_pixels: total.changed_pixels + row.changed_pixels,
            area: match (total.area, row.area) {
                (Some(first), Some(second)) => Some(first.enclosing(second)),
                (first, second) => first.or(second),
            },
        }
    }
}

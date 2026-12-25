use std::cmp::Reverse;
use std::thread::{self, ScopedJoinHandle};

use anyhow::{Context, Result, anyhow};
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::{OcrEngine, OcrLine};
use windows::Storage::Streams::DataWriter;

use super::models::{RecognizedLine, RecognizedWord, WrittenText};
use crate::geometry::Area;
use crate::screen::{Frame, ImageEncoder, Monitors};

pub struct TextRecognizer;

impl TextRecognizer {
    const USUAL_ENLARGEMENT: u32 = 2;
    const CLOSEST_ENLARGEMENT: u32 = 3;
    const HEIGHT_READ_BEST_AS_IS: i32 = 14;
    const SCALE_PERCENT_OF_LARGE_TEXT: u32 = 175;
    const BAND_HEIGHT: i32 = 260;
    const MOST_BANDS: i32 = 6;
    const BAND_OVERLAP: i32 = 48;
    const BORDER_TOLERANCE: i32 = 3;

    pub fn read(frame: &Frame) -> Result<Vec<RecognizedLine>> {
        let is_large = |line: &RecognizedLine| {
            line.area()
                .is_some_and(|area| area.height >= Self::HEIGHT_READ_BEST_AS_IS)
        };
        let [as_is, enlarged] = Self::read_at_two_sizes(frame)?;
        let (large_as_is, small_as_is): (Vec<_>, Vec<_>) = as_is.into_iter().partition(is_large);
        let (large_enlarged, small_enlarged): (Vec<_>, Vec<_>) =
            enlarged.into_iter().partition(is_large);
        let mut lines = [small_enlarged, large_as_is, large_enlarged, small_as_is]
            .into_iter()
            .fold(Vec::new(), Self::with_unread_lines);
        lines.sort_by_key(|line| line.area().map(|area| (area.top, area.left)));
        Ok(lines)
    }

    pub fn find(frame: &Frame, wanted: &str) -> Result<Vec<WrittenText>> {
        let [as_is, enlarged] = Self::read_at_two_sizes(frame)?;
        let found = Self::places_of(wanted, &[enlarged, as_is].concat());
        if !found.is_empty() {
            return Ok(found);
        }
        let closest = Self::allowed_enlargement(frame, Self::CLOSEST_ENLARGEMENT)?;
        Ok(Self::places_of(
            wanted,
            &Self::read_enlarged(frame, closest)?,
        ))
    }

    fn places_of(wanted: &str, lines: &[RecognizedLine]) -> Vec<WrittenText> {
        let mut places: Vec<WrittenText> = lines
            .iter()
            .filter_map(|line| line.locate(wanted))
            .collect();
        places.sort_by_key(|place| Reverse(place.fit));
        let mut distinct: Vec<WrittenText> =
            places.into_iter().fold(Vec::new(), |mut distinct, place| {
                if !distinct
                    .iter()
                    .any(|known: &WrittenText| Self::are_same_place(known.area, place.area))
                {
                    distinct.push(place);
                }
                distinct
            });
        distinct.sort_by_key(|place| (Reverse(place.fit), place.area.top, place.area.left));
        distinct
    }

    fn read_at_two_sizes(frame: &Frame) -> Result<[Vec<RecognizedLine>; 2]> {
        let has_large_text =
            Monitors::scale_percent_at(frame.area.center()) >= Self::SCALE_PERCENT_OF_LARGE_TEXT;
        let enlargement = Self::allowed_enlargement(frame, Self::USUAL_ENLARGEMENT)?;
        if has_large_text || enlargement == 1 {
            return Ok([Self::read_enlarged(frame, 1)?, Vec::new()]);
        }
        thread::scope(|scope| {
            let enlarged = scope.spawn(|| Self::read_enlarged(frame, enlargement));
            Ok([Self::read_enlarged(frame, 1)?, Self::outcome_of(enlarged)?])
        })
    }

    fn read_enlarged(frame: &Frame, enlargement: u32) -> Result<Vec<RecognizedLine>> {
        let bands = Self::bands(frame.area);
        let lines_of_bands = thread::scope(|scope| {
            bands
                .iter()
                .map(|&band| scope.spawn(move || Self::read_band(frame, band, enlargement)))
                .collect::<Vec<_>>()
                .into_iter()
                .map(Self::outcome_of)
                .collect::<Result<Vec<_>>>()
        })?;
        Ok(lines_of_bands
            .into_iter()
            .fold(Vec::new(), Self::with_unread_lines))
    }

    fn outcome_of(
        reading: ScopedJoinHandle<'_, Result<Vec<RecognizedLine>>>,
    ) -> Result<Vec<RecognizedLine>> {
        reading
            .join()
            .unwrap_or_else(|_| Err(anyhow!("Windows text recognition crashed")))
    }

    fn with_unread_lines(
        mut lines: Vec<RecognizedLine>,
        next_lines: Vec<RecognizedLine>,
    ) -> Vec<RecognizedLine> {
        let unread_lines: Vec<RecognizedLine> = next_lines
            .into_iter()
            .filter(|line| !Self::is_read_already(line, &lines))
            .collect();
        lines.extend(unread_lines);
        lines
    }

    fn allowed_enlargement(frame: &Frame, wanted: u32) -> Result<u32> {
        let largest_edge = OcrEngine::MaxImageDimension()
            .context("Windows has no text recognition language installed")?;
        let longest_edge = frame.area.width.max(frame.area.height).max(1) as u32;
        Ok(wanted.min(largest_edge / longest_edge).max(1))
    }

    fn bands(area: Area) -> Vec<Area> {
        let count = (area.height / Self::BAND_HEIGHT).clamp(1, Self::MOST_BANDS);
        (0..count)
            .map(|index| {
                let top = area.top + area.height * index / count;
                let bottom = area.top + area.height * (index + 1) / count;
                Area::new(area.left, top, area.width, bottom - top)
            })
            .collect()
    }

    fn read_band(frame: &Frame, band: Area, enlargement: u32) -> Result<Vec<RecognizedLine>> {
        let with_overlap = Area::new(
            band.left,
            band.top - Self::BAND_OVERLAP,
            band.width,
            band.height + 2 * Self::BAND_OVERLAP,
        );
        let part = frame
            .crop(with_overlap)
            .context("the capture could not be cut for text recognition")?;
        let lines = Self::recognize(&part, enlargement)?;
        Ok(lines
            .into_iter()
            .filter(|line| {
                line.area().is_some_and(|area| {
                    let middle = area.center().y;
                    middle >= band.top - Self::BORDER_TOLERANCE
                        && middle < band.bottom() + Self::BORDER_TOLERANCE
                })
            })
            .collect())
    }

    fn is_read_already(line: &RecognizedLine, known_lines: &[RecognizedLine]) -> bool {
        let Some(area) = line.area() else {
            return true;
        };
        known_lines
            .iter()
            .filter_map(RecognizedLine::area)
            .any(|known| Self::are_same_place(known, area))
    }

    fn are_same_place(first: Area, second: Area) -> bool {
        first.intersection(second).is_some_and(|shared| {
            shared.pixel_count() * 2 >= first.pixel_count().min(second.pixel_count())
        })
    }

    fn recognize(frame: &Frame, enlargement: u32) -> Result<Vec<RecognizedLine>> {
        let width = frame.area.width as u32 * enlargement;
        let height = frame.area.height as u32 * enlargement;
        let pixels = ImageEncoder::resize(frame, width, height)?;
        let engine = OcrEngine::TryCreateFromUserProfileLanguages()
            .context("Windows has no text recognition language installed")?;
        let bitmap = Self::bitmap(&pixels, width, height)
            .context("the capture could not be prepared for text recognition")?;
        let result = engine
            .RecognizeAsync(&bitmap)
            .and_then(|recognition| recognition.join())
            .context("Windows text recognition failed")?;
        let lines = result.Lines().context("Windows text recognition failed")?;
        Ok(lines
            .into_iter()
            .flat_map(|line| {
                RecognizedLine::split_at_wide_gaps(Self::words(&line, frame.area, enlargement))
            })
            .collect())
    }

    fn bitmap(pixels: &[u8], width: u32, height: u32) -> windows::core::Result<SoftwareBitmap> {
        let writer = DataWriter::new()?;
        writer.WriteBytes(pixels)?;
        SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
            &writer.DetachBuffer()?,
            BitmapPixelFormat::Bgra8,
            width as i32,
            height as i32,
            BitmapAlphaMode::Ignore,
        )
    }

    fn words(line: &OcrLine, frame_area: Area, enlargement: u32) -> Vec<RecognizedWord> {
        let shrink = |length: f32| (length / enlargement as f32).round() as i32;
        line.Words()
            .map(|words| {
                words
                    .into_iter()
                    .filter_map(|word| {
                        let bounds = word.BoundingRect().ok()?;
                        Some(RecognizedWord {
                            text: word.Text().ok()?.to_string_lossy(),
                            area: Area::new(
                                frame_area.left + shrink(bounds.X),
                                frame_area.top + shrink(bounds.Y),
                                shrink(bounds.Width),
                                shrink(bounds.Height),
                            ),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}

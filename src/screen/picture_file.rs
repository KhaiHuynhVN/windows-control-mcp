use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode,
    ExifOrientationMode,
};
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};

use super::image_encoder::ImageEncoder;
use super::models::Frame;
use crate::geometry::Area;

pub struct PictureFile;

impl PictureFile {
    const EXTENSION: &'static str = "png";

    pub fn read(path: &Path) -> Result<Frame> {
        let bytes =
            fs::read(path).with_context(|| format!("{} could not be read", path.display()))?;
        Self::decode(&bytes)
            .with_context(|| format!("{} is not a picture Windows can read", path.display()))
    }

    pub fn save(path: &Path, picture: &Frame) -> Result<()> {
        let is_png = path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case(Self::EXTENSION));
        ensure!(
            is_png,
            "a picture is saved as .png, so end the name with it"
        );
        let bytes = ImageEncoder::png_of(picture)?;
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .and_then(|mut file| file.write_all(&bytes))
            .with_context(|| {
                format!(
                    "{} could not be created; a file that exists is never replaced",
                    path.display()
                )
            })
    }

    fn decode(bytes: &[u8]) -> windows::core::Result<Frame> {
        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream)?;
        writer.WriteBytes(bytes)?;
        writer.StoreAsync()?.join()?;
        writer.DetachStream()?;
        stream.Seek(0)?;
        let decoder = BitmapDecoder::CreateAsync(&stream)?.join()?;
        let pixels = decoder
            .GetPixelDataTransformedAsync(
                BitmapPixelFormat::Bgra8,
                BitmapAlphaMode::Straight,
                &BitmapTransform::new()?,
                ExifOrientationMode::RespectExifOrientation,
                ColorManagementMode::ColorManageToSRgb,
            )?
            .join()?
            .DetachPixelData()?;
        Ok(Frame {
            area: Area::new(
                0,
                0,
                decoder.OrientedPixelWidth()? as i32,
                decoder.OrientedPixelHeight()? as i32,
            ),
            pixels: pixels.to_vec(),
        })
    }
}

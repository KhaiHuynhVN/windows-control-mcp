use anyhow::{Context, Result};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use jpeg_encoder::{ColorType as JpegColorType, Encoder as JpegEncoder, SamplingFactor};

use super::models::{Detail, EncodedImage, Frame, ImageFormat, Zoom};
use crate::geometry::Area;

pub struct ImageEncoder;

impl ImageEncoder {
    const JPEG_QUALITY: u8 = 82;
    const LARGEST_PNG_PIXELS: u32 = 400_000;
    const OPAQUE_BYTES_PER_PIXEL: usize = 3;

    pub fn encode(frame: &Frame, detail: Detail, zoom: Zoom) -> Result<EncodedImage> {
        let (width, height) = Self::fitted_size(frame.area, detail, zoom);
        let pixels = Self::resize(frame, width, height)?;
        if width * height <= Self::LARGEST_PNG_PIXELS {
            Self::encode_png(&pixels, width, height)
        } else {
            Self::encode_jpeg(&pixels, width, height)
        }
    }

    pub fn resize(frame: &Frame, width: u32, height: u32) -> Result<Vec<u8>> {
        let (source_width, source_height) = (frame.area.width as u32, frame.area.height as u32);
        if (source_width, source_height) == (width, height) {
            return Ok(frame.pixels.clone());
        }
        let source = ImageRef::new(source_width, source_height, &frame.pixels, PixelType::U8x4)
            .context("the captured pixels do not match their size")?;
        let mut target = Image::new(width, height, PixelType::U8x4);
        let options = ResizeOptions::new()
            .resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3))
            .use_alpha(false);
        Resizer::new()
            .resize(&source, &mut target, &options)
            .context("the capture could not be resized")?;
        Ok(target.into_vec())
    }

    pub fn png_of(picture: &Frame) -> Result<Vec<u8>> {
        let (width, height) = (picture.area.width as u32, picture.area.height as u32);
        if !picture.has_transparency() {
            let pixels = Self::without_transparency(&picture.pixels);
            return Self::png(&pixels, png::ColorType::Rgb, width, height);
        }
        let pixels: Vec<u8> = picture
            .pixels
            .chunks_exact(Frame::BYTES_PER_PIXEL)
            .flat_map(|pixel| [pixel[2], pixel[1], pixel[0], pixel[3]])
            .collect();
        Self::png(&pixels, png::ColorType::Rgba, width, height)
    }

    fn fitted_size(area: Area, detail: Detail, zoom: Zoom) -> (u32, u32) {
        let (width, height) = (f64::from(area.width), f64::from(area.height));
        let scale = (detail.longest_edge() / width.max(height))
            .min((detail.pixel_budget() / (width * height)).sqrt())
            .min(zoom.largest_scale());
        (
            (width * scale).round().max(1.0) as u32,
            (height * scale).round().max(1.0) as u32,
        )
    }

    fn encode_jpeg(pixels: &[u8], width: u32, height: u32) -> Result<EncodedImage> {
        let mut bytes = Vec::new();
        let mut encoder = JpegEncoder::new(&mut bytes, Self::JPEG_QUALITY);
        encoder.set_sampling_factor(SamplingFactor::R_4_4_4);
        encoder
            .encode(pixels, width as u16, height as u16, JpegColorType::Bgra)
            .context("the capture could not be encoded as JPEG")?;
        Ok(EncodedImage {
            base64: BASE64_STANDARD.encode(bytes),
            format: ImageFormat::Jpeg,
            width,
            height,
        })
    }

    fn encode_png(pixels: &[u8], width: u32, height: u32) -> Result<EncodedImage> {
        let bytes = Self::png(
            &Self::without_transparency(pixels),
            png::ColorType::Rgb,
            width,
            height,
        )?;
        Ok(EncodedImage {
            base64: BASE64_STANDARD.encode(bytes),
            format: ImageFormat::Png,
            width,
            height,
        })
    }

    fn without_transparency(pixels: &[u8]) -> Vec<u8> {
        pixels
            .chunks_exact(Frame::BYTES_PER_PIXEL)
            .flat_map(|pixel| -> [u8; Self::OPAQUE_BYTES_PER_PIXEL] {
                [pixel[2], pixel[1], pixel[0]]
            })
            .collect()
    }

    fn png(pixels: &[u8], color: png::ColorType, width: u32, height: u32) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(color);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .and_then(|mut writer| writer.write_image_data(pixels))
            .context("the picture could not be encoded as PNG")?;
        Ok(bytes)
    }
}

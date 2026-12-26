//! Upload-time image preprocessing: decode, fix EXIF orientation, downscale,
//! re-encode as JPEG. Adapted from voorra's receipt pipeline minus the
//! grayscale contrast stretch — chat images keep their color.
//!
//! Only files whose bytes sniff to a [`MediaType`] are processed; anything
//! else is rejected by the upload flow, so a stored attachment always has a
//! known media type.

use crate::core::models::chat::conversations::MediaType;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use std::io::Cursor;

/// Matches the vision input limit of Claude/GPT-family models; larger inputs
/// are downscaled by the provider anyway, so the extra pixels only cost
/// tokens.
const MAX_DIMENSION: u32 = 1568;
const JPEG_QUALITY: u8 = 80;

/// Most pixels and decoded buffer bytes one upload may expand to. Decoding
/// allocates the full pixel buffer before any downscale, so a tiny file
/// declaring huge dimensions would otherwise be a decompression bomb.
const MAX_DECODE_PIXELS: u64 = 64 * 1024 * 1024;
const MAX_DECODE_BYTES: u64 = 256 * 1024 * 1024;

/// Sniffs the media type of stored image bytes; `None` for corrupt or
/// unsupported data. Used at upload and when recording the attachment row.
///
/// HEIC (iPhone photos) deliberately has no [`MediaType`] variant: the
/// `image` crate cannot decode it, so uploads are rejected — by name, via
/// [`is_heic`], rather than as a generic unsupported format.
pub fn sniff(bytes: &[u8]) -> Option<MediaType> {
	from_format(image::guess_format(bytes).ok()?)
}

/// True for HEIC/HEIF bytes: an ISO BMFF container (4-byte size, `ftyp` at
/// offset 4) whose brand at offset 8 is the iPhone photo family. Deliberately
/// raw byte matching — the format is not part of the [`MediaType`] taxonomy.
pub fn is_heic(bytes: &[u8]) -> bool {
	bytes.len() >= 12
		&& &bytes[4..8] == b"ftyp"
		&& matches!(&bytes[8..12], b"heic" | b"heix" | b"heif" | b"hevc" | b"mif1" | b"msf1")
}

fn from_format(format: ImageFormat) -> Option<MediaType> {
	match format {
		ImageFormat::Jpeg => Some(MediaType::Jpeg),
		ImageFormat::Png => Some(MediaType::Png),
		ImageFormat::Gif => Some(MediaType::Gif),
		ImageFormat::WebP => Some(MediaType::Webp),
		ImageFormat::Bmp => Some(MediaType::Bmp),
		ImageFormat::Tiff => Some(MediaType::Tiff),
		_ => None,
	}
}

/// The bytes to store for one uploaded image, with the media type to serve
/// them under.
pub struct ProcessedImage {
	pub bytes: Vec<u8>,
	pub media_type: MediaType,
}

/// Decodes `raw_bytes`, applies EXIF orientation, downscales to
/// [`MAX_DIMENSION`] and re-encodes as JPEG. Animated GIFs pass through with
/// their original bytes.
///
/// `None` = the file is not an allowed image type (corrupt bytes or a format
/// outside [`MediaType`]); callers reject the upload.
pub fn process_image(raw_bytes: &[u8]) -> Option<ProcessedImage> {
	let original_size = raw_bytes.len();

	// GIF passes through unchanged: JPEG re-encoding would destroy animation.
	let media_type = if sniff(raw_bytes) == Some(MediaType::Gif) {
		MediaType::Gif
	} else {
		let mut decoder = ImageReader::new(Cursor::new(raw_bytes))
			.with_guessed_format()
			.map_err(|e| format!("image format detection: {e}"))
			.ok()?
			.into_decoder()
			.map_err(|e| format!("image decoder init: {e}"))
			.ok()?;

		let (width, height) = decoder.dimensions();
		let pixels = u64::from(width) * u64::from(height);
		if pixels > MAX_DECODE_PIXELS || decoder.total_bytes() > MAX_DECODE_BYTES {
			tracing::debug!(width, height, "rejected oversized image");
			return None;
		}

		let orientation =
			decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);

		let mut img =
			DynamicImage::from_decoder(decoder).map_err(|e| format!("image decode: {e}")).ok()?;

		if orientation != image::metadata::Orientation::NoTransforms {
			img.apply_orientation(orientation);
			tracing::debug!(?orientation, "applied EXIF rotation");
		}

		let img = resize_to_max(img);
		let bytes = encode_jpeg(&img).ok()?;

		tracing::info!(
			original_kb = original_size / 1024,
			output_kb = bytes.len() / 1024,
			dimensions = %format!("{}x{}", img.width(), img.height()),
			"image preprocessed"
		);
		return Some(ProcessedImage {
			bytes,
			media_type: MediaType::Jpeg,
		});
	};

	Some(ProcessedImage {
		bytes: raw_bytes.to_vec(),
		media_type,
	})
}

fn resize_to_max(img: DynamicImage) -> DynamicImage {
	let (w, h) = (img.width(), img.height());
	let longest = w.max(h);

	if longest <= MAX_DIMENSION {
		return img;
	}

	let scale = MAX_DIMENSION as f64 / longest as f64;
	let new_w = (w as f64 * scale) as u32;
	let new_h = (h as f64 * scale) as u32;

	img.resize_exact(new_w, new_h, image::imageops::FilterType::Lanczos3)
}

fn encode_jpeg(img: &DynamicImage) -> Result<Vec<u8>, String> {
	let mut buffer = Cursor::new(Vec::new());
	let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buffer, JPEG_QUALITY);

	img.write_with_encoder(encoder).map_err(|e| format!("jpeg encode: {e}"))?;

	Ok(buffer.into_inner())
}

#[cfg(test)]
#[path = "image_processing.test.rs"]
mod tests;

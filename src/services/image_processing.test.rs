use super::*;
use image::{ImageBuffer, Rgba};

/// A 3200x2000 gradient PNG; gradients encode large, so a downscale+re-encode
/// is guaranteed to shrink it.
fn big_png() -> Vec<u8> {
	let mut img = ImageBuffer::new(3200, 2000);
	for (x, _y, p) in img.enumerate_pixels_mut() {
		*p = Rgba([x as u8, (x / 3) as u8, (x / 7) as u8, 255]);
	}
	let mut bytes = Cursor::new(Vec::new());
	image::DynamicImage::ImageRgba8(img)
		.write_to(&mut bytes, ImageFormat::Png)
		.expect("png encode");
	bytes.into_inner()
}

fn small_png() -> Vec<u8> {
	let mut img = ImageBuffer::new(640, 480);
	img.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
	let mut bytes = Cursor::new(Vec::new());
	image::DynamicImage::ImageRgba8(img)
		.write_to(&mut bytes, ImageFormat::Png)
		.expect("png encode");
	bytes.into_inner()
}

fn small_gif() -> Vec<u8> {
	let mut img = ImageBuffer::new(64, 64);
	img.put_pixel(0, 0, Rgba([0, 255, 0, 255]));
	let mut bytes = Cursor::new(Vec::new());
	image::DynamicImage::ImageRgba8(img)
		.write_to(&mut bytes, ImageFormat::Gif)
		.expect("gif encode");
	bytes.into_inner()
}

fn dimensions(bytes: &[u8]) -> (u32, u32) {
	let img = ImageReader::new(Cursor::new(bytes))
		.with_guessed_format()
		.expect("format")
		.decode()
		.expect("decode");
	(img.width(), img.height())
}

#[test]
fn big_image_is_downscaled_and_reencoded_as_jpeg() {
	let result = process_image(&big_png()).expect("processed");

	assert_eq!(result.media_type, MediaType::Jpeg);
	assert_eq!(dimensions(&result.bytes), (1568, 980));
	assert!(result.bytes.len() < 400_000, "output should be far smaller");
}

#[test]
fn small_image_keeps_dimensions() {
	let result = process_image(&small_png()).expect("processed");

	assert_eq!(result.media_type, MediaType::Jpeg);
	assert_eq!(dimensions(&result.bytes), (640, 480));
}

#[test]
fn gif_passes_through_unchanged() {
	let original = small_gif();
	let result = process_image(&original).expect("processed");

	assert_eq!(result.media_type, MediaType::Gif);
	assert_eq!(result.bytes, original);
}

#[test]
fn corrupt_bytes_are_rejected() {
	assert!(process_image(&vec![7u8; 512]).is_none());
}

#[test]
fn sniff_reads_back_the_stored_media_type() {
	assert_eq!(sniff(&big_png()), Some(MediaType::Png));
	assert_eq!(sniff(&small_gif()), Some(MediaType::Gif));
	assert_eq!(sniff(&vec![7u8; 512]), None);
}

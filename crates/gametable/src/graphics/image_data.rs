//! Decoded images as plain RGBA8 pixels: decoding (SDL3_image, or libwebp for WebP), saving as
//! PNG, and the pixel operations of `image_utils.lua` (area-average downscale, rotation).

use std::path::Path;

use sdl3::image::{ImageIOStream, SaveSurface};
use sdl3::iostream::IOStream;
use sdl3::pixels::PixelFormat;
use sdl3::surface::Surface;

use super::webp;

/// Straight (not premultiplied) RGBA8 pixels, rows top to bottom with no padding.
#[derive(Debug, Clone, PartialEq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl RgbaImage {
    /// Copies a surface's pixels after converting it to RGBA byte order.
    pub fn from_surface(surface: &Surface) -> Result<RgbaImage, String> {
        let converted = surface.convert_format(PixelFormat::RGBA32).map_err(|error| error.to_string())?;
        let (width, height, pitch) = (converted.width(), converted.height(), converted.pitch() as usize);
        let row_bytes = width as usize * 4;
        let mut pixels = Vec::with_capacity(row_bytes * height as usize);
        converted.with_lock(|data| {
            for row in 0..height as usize {
                pixels.extend_from_slice(&data[row * pitch..row * pitch + row_bytes]);
            }
        });
        Ok(RgbaImage { width, height, pixels })
    }

    /// Decodes image file bytes: WebP through libwebp, anything else SDL3_image supports (PNG,
    /// JPEG, BMP, TGA, GIF, ...). Port of `imageUtils.decodeBytes`.
    pub fn decode(bytes: &[u8]) -> Result<RgbaImage, String> {
        if webp::is_webp(bytes) {
            return webp::decode(bytes);
        }
        let stream = IOStream::from_bytes(bytes).map_err(|error| error.to_string())?;
        let surface = stream.load().map_err(|error| error.to_string())?;
        RgbaImage::from_surface(&surface)
    }

    /// Reads and decodes a file (`imageUtils.decodeFile`).
    pub fn load(path: &Path) -> Result<RgbaImage, String> {
        let bytes = std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
        RgbaImage::decode(&bytes)
    }

    fn to_surface(&self) -> Result<Surface<'static>, String> {
        let mut surface =
            Surface::new(self.width, self.height, PixelFormat::RGBA32).map_err(|error| error.to_string())?;
        let pitch = surface.pitch() as usize;
        let row_bytes = self.width as usize * 4;
        surface.with_lock_mut(|data| {
            for row in 0..self.height as usize {
                data[row * pitch..row * pitch + row_bytes]
                    .copy_from_slice(&self.pixels[row * row_bytes..(row + 1) * row_bytes]);
            }
        });
        Ok(surface)
    }

    /// Writes the image as a PNG file.
    pub fn save_png(&self, path: &Path) -> Result<(), String> {
        self.to_surface()?.save(path).map_err(|error| error.to_string())
    }

    /// The image as PNG file bytes (`imageUtils.encodePng`).
    pub fn encode_png(&self) -> Result<Vec<u8>, String> {
        use sdl3::sys::iostream::{SDL_GetIOSize, SDL_IO_SEEK_SET, SDL_IOFromDynamicMem, SDL_ReadIO, SDL_SeekIO};
        let surface = self.to_surface()?;
        let raw = unsafe { SDL_IOFromDynamicMem() };
        if raw.is_null() {
            return Err(sdl3::get_error().to_string());
        }
        // Closed (and its memory freed) when `stream` drops.
        let mut stream = unsafe { IOStream::from_ll(raw) };
        surface.save_io(&mut stream).map_err(|error| error.to_string())?;
        let size = unsafe { SDL_GetIOSize(stream.raw()) }.max(0) as usize;
        let mut bytes = vec![0u8; size];
        unsafe {
            SDL_SeekIO(stream.raw(), 0, SDL_IO_SEEK_SET);
            SDL_ReadIO(stream.raw(), bytes.as_mut_ptr().cast(), size);
        }
        Ok(bytes)
    }

    /// Writes the image as a JPEG file (SDL3_image's `IMG_SaveJPG`, which the `sdl3` crate
    /// doesn't wrap). `quality` is 0-100.
    pub fn save_jpeg(&self, path: &Path, quality: i32) -> Result<(), String> {
        unsafe extern "C" {
            fn IMG_SaveJPG(
                surface: *mut sdl3::sys::surface::SDL_Surface,
                file: *const std::ffi::c_char,
                quality: i32,
            ) -> bool;
        }
        let surface = self.to_surface()?;
        let file = std::ffi::CString::new(path.to_string_lossy().as_bytes()).map_err(|error| error.to_string())?;
        if unsafe { IMG_SaveJPG(surface.raw(), file.as_ptr(), quality) } {
            Ok(())
        } else {
            Err(sdl3::get_error().to_string())
        }
    }

    /// Rotates 90° clockwise.
    pub fn rotated_clockwise(&self) -> RgbaImage {
        let (width, height) = (self.width as usize, self.height as usize);
        let mut pixels = vec![0u8; self.pixels.len()];
        // (x, y) in the source -> (height - 1 - y, x) in the result, whose width is `height`.
        for y in 0..height {
            for x in 0..width {
                let source = (y * width + x) * 4;
                let target = (x * height + (height - 1 - y)) * 4;
                pixels[target..target + 4].copy_from_slice(&self.pixels[source..source + 4]);
            }
        }
        RgbaImage { width: self.height, height: self.width, pixels }
    }

    /// Rotates 90° counter-clockwise.
    pub fn rotated_counter_clockwise(&self) -> RgbaImage {
        let (width, height) = (self.width as usize, self.height as usize);
        let mut pixels = vec![0u8; self.pixels.len()];
        // (x, y) in the source -> (y, width - 1 - x) in the result, whose width is `height`.
        for y in 0..height {
            for x in 0..width {
                let source = (y * width + x) * 4;
                let target = ((width - 1 - x) * height + y) * 4;
                pixels[target..target + 4].copy_from_slice(&self.pixels[source..source + 4]);
            }
        }
        RgbaImage { width: self.height, height: self.width, pixels }
    }

    /// The pixels inside a rectangle (clamped to the image; at least 1×1).
    pub fn cropped(&self, x: u32, y: u32, width: u32, height: u32) -> RgbaImage {
        let x = x.min(self.width.saturating_sub(1));
        let y = y.min(self.height.saturating_sub(1));
        let width = width.clamp(1, self.width - x);
        let height = height.clamp(1, self.height - y);
        let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
        for row in y..y + height {
            let start = (row as usize * self.width as usize + x as usize) * 4;
            pixels.extend_from_slice(&self.pixels[start..start + width as usize * 4]);
        }
        RgbaImage { width, height, pixels }
    }

    /// A bilinear enlargement by a whole-number factor (small crops read better when bigger).
    pub fn upscaled(&self, factor: u32) -> RgbaImage {
        if factor <= 1 {
            return self.clone();
        }
        let (source_width, source_height) = (self.width as usize, self.height as usize);
        let (width, height) = (source_width * factor as usize, source_height * factor as usize);
        let mut pixels = vec![0u8; width * height * 4];
        let sample = |x: usize, y: usize, channel: usize| f32::from(self.pixels[(y * source_width + x) * 4 + channel]);
        for target_y in 0..height {
            let source_y = ((target_y as f32 + 0.5) / factor as f32 - 0.5).clamp(0.0, (source_height - 1) as f32);
            let (y0, blend_y) = (source_y.floor() as usize, source_y.fract());
            let y1 = (y0 + 1).min(source_height - 1);
            for target_x in 0..width {
                let source_x = ((target_x as f32 + 0.5) / factor as f32 - 0.5).clamp(0.0, (source_width - 1) as f32);
                let (x0, blend_x) = (source_x.floor() as usize, source_x.fract());
                let x1 = (x0 + 1).min(source_width - 1);
                for channel in 0..4 {
                    let top = sample(x0, y0, channel) * (1.0 - blend_x) + sample(x1, y0, channel) * blend_x;
                    let bottom = sample(x0, y1, channel) * (1.0 - blend_x) + sample(x1, y1, channel) * blend_x;
                    pixels[(target_y * width + target_x) * 4 + channel] =
                        (top * (1.0 - blend_y) + bottom * blend_y).round() as u8;
                }
            }
        }
        RgbaImage { width: width as u32, height: height as u32, pixels }
    }

    /// Area-average downscale so the longer side is at most `max_dimension`; unchanged when it
    /// already fits. Port of `imageUtils.downscaleToFit` (same box boundaries and rounding).
    pub fn downscaled_to_fit(self, max_dimension: u32) -> RgbaImage {
        let (source_width, source_height) = (self.width as usize, self.height as usize);
        let larger = source_width.max(source_height);
        if larger <= max_dimension as usize {
            return self;
        }
        let scale = max_dimension as f64 / larger as f64;
        let target_width = ((source_width as f64 * scale + 0.5).floor() as u32).max(1);
        let target_height = ((source_height as f64 * scale + 0.5).floor() as u32).max(1);
        self.area_averaged_to_size(target_width, target_height)
    }

    /// Area-average downscale so the height is at most `max_height`, keeping the aspect ratio;
    /// unchanged when it is already short enough.
    pub fn downscaled_to_max_height(self, max_height: u32) -> RgbaImage {
        if self.height <= max_height {
            return self;
        }
        let scale = max_height as f64 / self.height as f64;
        let target_width = ((self.width as f64 * scale + 0.5).floor() as u32).max(1);
        self.area_averaged_to_size(target_width, max_height.max(1))
    }

    /// Each target pixel is the average of the source pixels in its box. Only for shrinking:
    /// the target must be no larger than the source on either side.
    fn area_averaged_to_size(&self, target_width: u32, target_height: u32) -> RgbaImage {
        let (source_width, source_height) = (self.width as usize, self.height as usize);
        let (target_width, target_height) = (target_width as usize, target_height as usize);
        let step_x = source_width as f64 / target_width as f64;
        let step_y = source_height as f64 / target_height as f64;
        let mut pixels = vec![0u8; target_width * target_height * 4];
        for target_y in 0..target_height {
            let y0 = (target_y as f64 * step_y).floor() as usize;
            let y1 = (y0 + 1).max(source_height.min(((target_y + 1) as f64 * step_y).floor() as usize));
            for target_x in 0..target_width {
                let x0 = (target_x as f64 * step_x).floor() as usize;
                let x1 = (x0 + 1).max(source_width.min(((target_x + 1) as f64 * step_x).floor() as usize));
                let mut sums = [0u64; 4];
                let mut count = 0u64;
                for y in y0..y1 {
                    for x in x0..x1 {
                        let index = (y * source_width + x) * 4;
                        for (sum, value) in sums.iter_mut().zip(&self.pixels[index..index + 4]) {
                            *sum += u64::from(*value);
                        }
                        count += 1;
                    }
                }
                let output = (target_y * target_width + target_x) * 4;
                for channel in 0..4 {
                    pixels[output + channel] = (sums[channel] as f64 / count as f64 + 0.5).floor() as u8;
                }
            }
        }
        RgbaImage { width: target_width as u32, height: target_height as u32, pixels }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: u32, height: u32, value: impl Fn(u32, u32) -> [u8; 4]) -> RgbaImage {
        let mut pixels = Vec::new();
        for y in 0..height {
            for x in 0..width {
                pixels.extend_from_slice(&value(x, y));
            }
        }
        RgbaImage { width, height, pixels }
    }

    #[test]
    fn rotation_moves_the_top_left_to_the_top_right() {
        let source = image(3, 2, |x, y| [x as u8, y as u8, 0, 255]);
        let rotated = source.rotated_clockwise();
        assert_eq!((rotated.width, rotated.height), (2, 3));
        // Source (0, 0) -> result (1, 0); source (2, 1) -> result (0, 2).
        assert_eq!(&rotated.pixels[4..8], &[0, 0, 0, 255]);
        assert_eq!(&rotated.pixels[(2 * 2) * 4..(2 * 2) * 4 + 4], &[2, 1, 0, 255]);
    }

    #[test]
    fn downscale_averages_boxes() {
        let source = image(4, 2, |x, _| [if x < 2 { 0 } else { 200 }, 10, 20, 255]);
        let small = source.clone().downscaled_to_fit(2);
        assert_eq!((small.width, small.height), (2, 1));
        assert_eq!(small.pixels, vec![0, 10, 20, 255, 200, 10, 20, 255]);
        let odd = image(3, 3, |x, y| [(x + 3 * y) as u8 * 10, 0, 0, 255]).downscaled_to_fit(2);
        // 3 -> 2: boxes [0, 1) and [1, 3).
        assert_eq!((odd.width, odd.height), (2, 2));
        assert_eq!(odd.pixels[0], 0);
        assert_eq!(odd.pixels[4], 15); // (10 + 20) / 2
        assert!(source.clone().downscaled_to_fit(1024) == source);
    }

    #[test]
    fn downscale_to_max_height_keeps_the_aspect_ratio() {
        let tall = image(750, 1050, |_, _| [9, 9, 9, 255]).downscaled_to_max_height(1024);
        // 750 × 1024 / 1050 = 731.4 -> 731.
        assert_eq!((tall.width, tall.height), (731, 1024));
        let wide = image(3000, 2000, |_, _| [9, 9, 9, 255]).downscaled_to_max_height(1024);
        assert_eq!((wide.width, wide.height), (1536, 1024));
        let short = image(800, 600, |_, _| [9, 9, 9, 255]);
        assert!(short.clone().downscaled_to_max_height(1024) == short);
    }

    #[test]
    fn png_round_trip_through_memory() {
        let source = image(5, 3, |x, y| [x as u8 * 40, y as u8 * 60, 7, 128 + x as u8]);
        let decoded = RgbaImage::decode(&source.encode_png().unwrap()).unwrap();
        assert_eq!(decoded, source);
        assert!(RgbaImage::decode(b"not an image").is_err());
    }
}

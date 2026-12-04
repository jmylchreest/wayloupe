use anyhow::{Context, Result, ensure};
use std::{fs::File, io::BufWriter, path::Path};
use wayland_client::protocol::wl_output::Transform;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

impl Size {
    pub fn transformed(self, transform: Transform) -> Self {
        match transform {
            Transform::_90 | Transform::_270 | Transform::Flipped90 | Transform::Flipped270 => {
                Self {
                    width: self.height,
                    height: self.width,
                }
            }
            _ => self,
        }
    }

    pub fn byte_len(self) -> Result<usize> {
        ensure!(self.width > 0 && self.height > 0, "empty image");
        usize::try_from(u64::from(self.width) * u64::from(self.height))
            .ok()
            .and_then(|area| area.checked_mul(4))
            .filter(|&bytes| bytes <= 256 * 1024 * 1024)
            .context("image exceeds buffer limit")
    }
}

pub struct Frame {
    pub size: Size,
    pub stride: usize,
    pub transform: Transform,
    pub flipped_y: bool,
    pub pixels: Vec<u8>,
}

impl Frame {
    pub fn oriented_size(&self) -> Size {
        self.size.transformed(self.transform)
    }

    fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let w = self.size.width - 1;
        let h = self.size.height - 1;
        let (x, mut y) = match self.transform {
            Transform::_90 => (w - y, x),
            Transform::_180 => (w - x, h - y),
            Transform::_270 => (y, h - x),
            Transform::Flipped => (w - x, y),
            Transform::Flipped90 => (y, x),
            Transform::Flipped180 => (x, h - y),
            Transform::Flipped270 => (w - y, h - x),
            _ => (x, y),
        };
        if self.flipped_y {
            y = h - y;
        }
        let i = y as usize * self.stride + x as usize * 4;
        let value = u32::from_ne_bytes(self.pixels[i..i + 4].try_into().expect("four bytes"));
        [
            ((value >> 16) & 255) as u8,
            ((value >> 8) & 255) as u8,
            (value & 255) as u8,
            255,
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Mode {
    Lens,
    Fullscreen,
}

pub struct Image {
    pub size: Size,
    pub rgba: Vec<u8>,
}

impl Image {
    pub fn save(&self, path: &Path, destination: Size) -> Result<()> {
        let scaled;
        let image = if destination == self.size {
            self
        } else {
            scaled = self.scaled(destination)?;
            &scaled
        };
        let parent = path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        {
            let mut encoder = png::Encoder::new(
                BufWriter::new(temp.as_file_mut()),
                image.size.width,
                image.size.height,
            );
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header()?;
            writer.write_image_data(&image.rgba)?;
            writer.finish()?;
        }
        temp.persist_noclobber(path)
            .with_context(|| format!("saving {}", path.display()))?;
        Ok(())
    }

    pub fn scaled(&self, size: Size) -> Result<Self> {
        let mut rgba = vec![0; size.byte_len()?];
        let scale_x = f64::from(self.size.width) / f64::from(size.width);
        let scale_y = f64::from(self.size.height) / f64::from(size.height);
        let axis = |i: usize, scale: f64, span: u32| {
            let position = ((i as f64 + 0.5) * scale - 0.5).clamp(0.0, f64::from(span - 1));
            let a = position as usize;
            (a, (a + 1).min(span as usize - 1), position.fract())
        };
        let stride = self.size.width as usize * 4;
        for (y, row) in rgba.chunks_exact_mut(size.width as usize * 4).enumerate() {
            let (top, bottom, fy) = axis(y, scale_y, self.size.height);
            for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let (left, right, fx) = axis(x, scale_x, self.size.width);
                for (channel, value) in pixel.iter_mut().enumerate() {
                    let get = |x, y| f64::from(self.rgba[y * stride + x * 4 + channel]);
                    let upper = get(left, top) * (1.0 - fx) + get(right, top) * fx;
                    let lower = get(left, bottom) * (1.0 - fx) + get(right, bottom) * fx;
                    *value = (upper * (1.0 - fy) + lower * fy).round() as u8;
                }
            }
        }
        Ok(Self { size, rgba })
    }
}

pub fn lens_margin(pointer: f64, logical_output: u32, logical_lens: u32) -> i32 {
    (pointer * f64::from(logical_output) - f64::from(logical_lens) / 2.0).round() as i32
}

#[derive(Clone, Copy)]
pub enum Crop {
    Fit,
    Lens { round: bool },
}

pub fn render(frame: &Frame, size: Size, center: [f64; 2], zoom: f64, crop: Crop) -> Result<Image> {
    let mut rgba = vec![0; size.byte_len()?];
    let source = frame.oriented_size();
    let step = 1.0 / zoom;
    let axis = |fraction: f64, destination: u32, source: u32| {
        let span = f64::from(destination) * step;
        let offset = fraction * f64::from(source) - span / 2.0;
        match crop {
            Crop::Fit => offset.clamp(0.0, (f64::from(source) - span).max(0.0)),
            Crop::Lens { .. } => offset,
        }
    };
    let left = axis(center[0], size.width, source.width);
    let top = axis(center[1], size.height, source.height);
    let round = matches!(crop, Crop::Lens { round: true });
    let fitting = matches!(crop, Crop::Fit);
    let half_width = f64::from(size.width) / 2.0;
    let half_height = f64::from(size.height) / 2.0;
    for (y, row) in rgba.chunks_exact_mut(size.width as usize * 4).enumerate() {
        let sy = top + (y as f64 + 0.5) * step;
        if !fitting && !(0.0..f64::from(source.height)).contains(&sy) {
            continue;
        }
        let (start, end) = if round {
            let dy = (y as f64 + 0.5 - half_height) / half_height;
            let extent = half_width * (1.0 - dy * dy).sqrt();
            (
                (half_width - extent - 0.5).ceil().max(0.0) as usize,
                ((half_width + extent - 0.5).floor() as usize + 1).min(size.width as usize),
            )
        } else {
            (0, size.width as usize)
        };
        for (offset, pixel) in row.as_chunks_mut::<4>().0[start..end]
            .iter_mut()
            .enumerate()
        {
            let sx = left + ((start + offset) as f64 + 0.5) * step;
            if fitting || (0.0..f64::from(source.width)).contains(&sx) {
                *pixel = frame.pixel(
                    (sx as u32).min(source.width - 1),
                    (sy as u32).min(source.height - 1),
                );
            }
        }
    }
    Ok(Image { size, rgba })
}

pub fn write_surface(image: &Image, file: &File) -> Result<()> {
    use std::os::unix::fs::FileExt;
    let mut native = Vec::with_capacity(image.rgba.len());
    for &[r, g, b, a] in image.rgba.as_chunks::<4>().0 {
        native.extend_from_slice(&u32::from_be_bytes([a, r, g, b]).to_ne_bytes());
    }
    file.write_all_at(&native, 0)?;
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
pub enum SpotlightEdge {
    Circle(f64),
    Rectangle(Size),
}

pub fn spotlight_mask(logical: Size, center: [f64; 2], edge: SpotlightEdge) -> Result<Image> {
    // The compositor smooths the soft edge when upscaling the mask.
    let size = Size {
        width: logical.width.div_ceil(4),
        height: logical.height.div_ceil(4),
    };
    let mut rgba = vec![0; size.byte_len()?];
    let width = f64::from(logical.width);
    let height = f64::from(logical.height);
    let (radius, half_width, half_height) = match edge {
        SpotlightEdge::Circle(radius) => (radius, 0.0, 0.0),
        SpotlightEdge::Rectangle(size) => (
            0.0,
            f64::from(size.width) / 2.0,
            f64::from(size.height) / 2.0,
        ),
    };
    const FEATHER: f64 = 10.0;
    let inside = radius * radius;
    let outside = (radius + FEATHER) * (radius + FEATHER);
    for (y, row) in rgba.chunks_exact_mut(size.width as usize * 4).enumerate() {
        let dy = (((y as f64 + 0.5) / f64::from(size.height) - center[1]) * height).abs();
        let dy = (dy - half_height).max(0.0);
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let dx = (((x as f64 + 0.5) / f64::from(size.width) - center[0]) * width).abs();
            let dx = (dx - half_width).max(0.0);
            let distance_squared = dx * dx + dy * dy;
            if distance_squared <= inside {
                continue;
            }
            if distance_squared >= outside {
                pixel[3] = 160;
                continue;
            }
            // Only the soft transition needs an actual distance.
            let progress = (distance_squared.sqrt() - radius) / FEATHER;
            pixel[3] = (progress * progress * (3.0 - 2.0 * progress) * 160.0) as u8;
        }
    }
    Ok(Image { size, rgba })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(transform: Transform) -> Frame {
        let size = Size {
            width: 3,
            height: 2,
        };
        // Padding at the end of each row must never appear in the rendered image.
        let pixels = [1u8, 2, 3, 99, 4, 5, 6, 99]
            .into_iter()
            .flat_map(|red| u32::from_be_bytes([255, red, 0, 0]).to_ne_bytes())
            .collect();
        Frame {
            size,
            stride: 16,
            transform,
            flipped_y: false,
            pixels,
        }
    }

    #[test]
    fn transform_handles_rotated_and_reflected_padded_frames() {
        for (transform, expected) in [
            (Transform::Normal, [1, 2, 3, 4, 5, 6]),
            (Transform::_90, [3, 6, 2, 5, 1, 4]),
            (Transform::_180, [6, 5, 4, 3, 2, 1]),
            (Transform::_270, [4, 1, 5, 2, 6, 3]),
            (Transform::Flipped, [3, 2, 1, 6, 5, 4]),
            (Transform::Flipped90, [1, 4, 2, 5, 3, 6]),
            (Transform::Flipped180, [4, 5, 6, 1, 2, 3]),
            (Transform::Flipped270, [6, 3, 5, 2, 4, 1]),
        ] {
            let frame = fixture(transform);
            let image = render(&frame, frame.oriented_size(), [0.5; 2], 1.0, Crop::Fit).unwrap();
            assert_eq!(
                image.rgba.iter().step_by(4).copied().collect::<Vec<_>>(),
                expected,
                "{transform:?}"
            );
        }
    }

    #[test]
    fn zoom_clamps_to_the_output_edges() {
        let frame = fixture(Transform::Normal);
        let size = Size {
            width: 2,
            height: 2,
        };
        let top_left = render(&frame, size, [0.0; 2], 2.0, Crop::Fit).unwrap();
        let bottom_right = render(&frame, size, [1.0; 2], 2.0, Crop::Fit).unwrap();
        assert!(top_left.rgba.iter().step_by(4).all(|&red| red == 1));
        assert!(bottom_right.rgba.iter().step_by(4).all(|&red| red == 6));
    }

    #[test]
    fn lens_stays_centered_and_clips_the_part_outside_the_output() {
        assert_eq!(lens_margin(0.05, 1000, 200), -50);
        assert_eq!(lens_margin(0.95, 1000, 200), 850);

        let frame = fixture(Transform::Normal);
        let image = render(
            &frame,
            Size {
                width: 4,
                height: 2,
            },
            [0.0, 0.5],
            2.0,
            Crop::Lens { round: false },
        )
        .unwrap();
        assert_eq!(
            &image.rgba[..16],
            &[0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 255, 1, 0, 0, 255]
        );
    }

    #[test]
    fn spotlight_fades_at_the_round_or_rectangular_outline() {
        let output = Size {
            width: 400,
            height: 400,
        };
        for edge in [
            SpotlightEdge::Circle(60.0),
            SpotlightEdge::Rectangle(Size {
                width: 120,
                height: 80,
            }),
        ] {
            let mask = spotlight_mask(output, [0.5; 2], edge).unwrap();
            let alpha = |x, y| mask.rgba[(y * 100 + x) * 4 + 3];
            assert_eq!(alpha(64_usize, 49_usize), 0);
            assert!((1..160).contains(&alpha(65, 49)));
            assert_eq!(alpha(69, 49), 160);
        }
    }

    #[test]
    fn exported_scaling_preserves_end_pixels_and_interpolates_the_middle() {
        let image = Image {
            size: Size {
                width: 2,
                height: 1,
            },
            rgba: vec![0, 0, 0, 255, 200, 0, 0, 255],
        };
        let output = image
            .scaled(Size {
                width: 3,
                height: 1,
            })
            .unwrap();
        assert_eq!(output.rgba, [0, 0, 0, 255, 100, 0, 0, 255, 200, 0, 0, 255]);
    }
}

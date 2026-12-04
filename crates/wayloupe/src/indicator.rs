use crate::render::{Image, Size};

pub const SIZE: Size = Size {
    width: 64,
    height: 24,
};

pub fn label(zoom: f64) -> String {
    let number = format!("{zoom:.2}");
    format!("{}×", number.trim_end_matches('0').trim_end_matches('.'))
}

// Small monoline glyphs keep the badge crisp without loading a font or adding a dependency.
type Point = [f32; 2];
type Stroke = &'static [Point];

fn glyph(character: char) -> &'static [Stroke] {
    match character {
        '0' => &[&[
            [2., 0.],
            [6., 0.],
            [8., 2.],
            [8., 12.],
            [6., 14.],
            [2., 14.],
            [0., 12.],
            [0., 2.],
            [2., 0.],
        ]],
        '1' => &[&[[1., 3.], [4., 0.], [4., 14.]], &[[1., 14.], [7., 14.]]],
        '2' => &[&[
            [0., 2.],
            [2., 0.],
            [6., 0.],
            [8., 2.],
            [8., 5.],
            [0., 12.],
            [0., 14.],
            [8., 14.],
        ]],
        '3' => &[
            &[[0., 1.], [6., 0.], [8., 2.], [8., 5.], [6., 7.], [3., 7.]],
            &[[6., 7.], [8., 9.], [8., 12.], [6., 14.], [0., 13.]],
        ],
        '4' => &[&[[6., 0.], [0., 9.], [8., 9.]], &[[6., 0.], [6., 14.]]],
        '5' => &[&[
            [8., 0.],
            [1., 0.],
            [0., 7.],
            [6., 7.],
            [8., 9.],
            [8., 12.],
            [6., 14.],
            [0., 13.],
        ]],
        '6' => &[&[
            [7., 0.],
            [3., 1.],
            [0., 5.],
            [0., 12.],
            [2., 14.],
            [6., 14.],
            [8., 12.],
            [8., 9.],
            [6., 7.],
            [0., 7.],
        ]],
        '7' => &[&[[0., 0.], [8., 0.], [3., 14.]]],
        '8' => &[
            &[
                [2., 0.],
                [6., 0.],
                [8., 2.],
                [8., 5.],
                [6., 7.],
                [2., 7.],
                [0., 5.],
                [0., 2.],
                [2., 0.],
            ],
            &[
                [2., 7.],
                [0., 9.],
                [0., 12.],
                [2., 14.],
                [6., 14.],
                [8., 12.],
                [8., 9.],
                [6., 7.],
            ],
        ],
        '9' => &[&[
            [1., 14.],
            [5., 13.],
            [8., 9.],
            [8., 2.],
            [6., 0.],
            [2., 0.],
            [0., 2.],
            [0., 5.],
            [2., 7.],
            [8., 7.],
        ]],
        '.' => &[&[[4., 14.]]],
        '×' => &[&[[1., 5.], [7., 11.]], &[[7., 5.], [1., 11.]]],
        _ => &[],
    }
}

fn distance([x, y]: Point, [ax, ay]: Point, [bx, by]: Point) -> f32 {
    let [dx, dy] = [bx - ax, by - ay];
    let length_squared = dx * dx + dy * dy;
    let t = if length_squared > 0. {
        (((x - ax) * dx + (y - ay) * dy) / length_squared).clamp(0., 1.)
    } else {
        0.
    };
    (x - ax - t * dx).hypot(y - ay - t * dy)
}

pub fn image(label: &str) -> Image {
    let width = SIZE.width as usize;
    let height = SIZE.height as usize;
    let mut rgba = vec![0; width * height * 4];
    const SCALE: f32 = 0.72;
    let glyphs: Vec<_> = label.chars().map(glyph).collect();
    let left = (width as f32 - (glyphs.len().saturating_sub(1) * 13 + 8) as f32 * SCALE) / 2.;
    for y in 0..height {
        for x in 0..width {
            let dx = 6usize.saturating_sub(x.min(width - 1 - x));
            let dy = 6usize.saturating_sub(y.min(height - 1 - y));
            let radius = (dx as f32).hypot(dy as f32);
            let alpha = (6.5 - radius).clamp(0., 1.);
            if alpha == 0. {
                continue;
            }
            let mut ink: f32 = 0.;
            for (index, strokes) in glyphs.iter().enumerate() {
                let point = [
                    (x as f32 - left) / SCALE - index as f32 * 13.,
                    (y as f32 - 6.5) / SCALE,
                ];
                if !(-2. ..=10.).contains(&point[0]) {
                    continue;
                }
                for stroke in *strokes {
                    if let [dot] = *stroke {
                        ink = ink.max((1.6 - distance(point, *dot, *dot)).clamp(0., 1.));
                    }
                    for pair in stroke.windows(2) {
                        ink = ink.max((1.5 - distance(point, pair[0], pair[1])).clamp(0., 1.));
                    }
                }
            }
            let outline = (radius - 5.0).clamp(0., 1.);
            let background = 23. + 36. * outline;
            let shade = background + (250. - background) * ink;
            let pixel = [
                shade as u8,
                (shade + 3.).min(255.) as u8,
                (shade + 8.).min(255.) as u8,
                (255. * alpha) as u8,
            ];
            let offset = (y * width + x) * 4;
            rgba[offset..offset + 4].copy_from_slice(&pixel);
        }
    }
    Image { size: SIZE, rgba }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_show_fractional_zoom_without_trailing_zeroes() {
        assert_eq!(label(2.25), "2.25×");
        assert_eq!(label(2.5), "2.5×");
        assert_eq!(label(10.0), "10×");
    }
}

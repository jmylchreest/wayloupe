use crate::render::Size;
use anyhow::{Result, bail};
use std::str::FromStr;

pub const DEFAULT_SIZE: u32 = 384;
const DEFAULT_STEP: u32 = 32;
const MIN_SIZE: u32 = 64;
const MAX_SIZE: u32 = 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum Shape {
    #[default]
    Round,
    Square,
    Horizontal,
    Vertical,
}

impl Shape {
    pub fn bounds(self, long_side: u32, output: Size) -> Size {
        let short_side = (long_side * 3).div_ceil(5);
        let (width, height) = match self {
            Self::Round | Self::Square => (long_side, long_side),
            Self::Horizontal => (long_side, short_side),
            Self::Vertical => (short_side, long_side),
        };

        // Fit the lens without distorting its shape on a small output.
        let scale = f64::from(output.width) / f64::from(width);
        let scale = scale
            .min(f64::from(output.height) / f64::from(height))
            .min(1.0);
        Size {
            width: ((f64::from(width) * scale).round() as u32).clamp(1, output.width),
            height: ((f64::from(height) * scale).round() as u32).clamp(1, output.height),
        }
    }
}

pub fn size(value: &str) -> Result<u32, String> {
    match value.parse::<u32>() {
        Ok(size) if (MIN_SIZE..=MAX_SIZE).contains(&size) => Ok(size),
        _ => Err(format!(
            "lens size must be an integer between {MIN_SIZE} and {MAX_SIZE}"
        )),
    }
}

pub enum Resize {
    Set(u32),
    Increase(u32),
    Decrease(u32),
}

impl FromStr for Resize {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        let mut args = value.split_whitespace();
        let action = args.next();
        let amount = args.next();
        if args.next().is_some() {
            bail!("expected at most one lens size amount");
        }
        let step = || match amount {
            None => Ok(DEFAULT_STEP),
            Some(amount) => match amount.parse::<u32>() {
                Ok(step) if (1..=MAX_SIZE).contains(&step) => Ok(step),
                _ => bail!("lens size step must be an integer between 1 and {MAX_SIZE}"),
            },
        };
        match (action, amount) {
            (Some("in"), _) => Ok(Self::Increase(step()?)),
            (Some("out"), _) => Ok(Self::Decrease(step()?)),
            (Some("reset"), None) => Ok(Self::Set(DEFAULT_SIZE)),
            (Some("set"), Some(value)) | (Some(value), None) => {
                Ok(Self::Set(size(value).map_err(anyhow::Error::msg)?))
            }
            _ => bail!("use lens size in [STEP], out [STEP], set PIXELS, or reset"),
        }
    }
}

impl Resize {
    pub fn apply(self, current: u32) -> u32 {
        let next = match self {
            Self::Set(value) => value,
            Self::Increase(step) => current.saturating_add(step),
            Self::Decrease(step) => current.saturating_sub(step),
        };
        next.clamp(MIN_SIZE, MAX_SIZE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjusts_size_without_changing_zoom_or_using_reset_as_exit() {
        let adjust = |change: &str, current| change.parse::<Resize>().unwrap().apply(current);
        assert_eq!(adjust("in", 256), 288);
        assert_eq!(adjust("out 16", 288), 272);
        assert_eq!(adjust("set 384", 272), 384);
        assert_eq!(adjust("out 1024", 384), 64);
        assert_eq!(adjust("in 32", 1024), 1024);
        assert_eq!(adjust("reset", 64), 384);
        assert!("set 0".parse::<Resize>().is_err());
    }

    #[test]
    fn fits_rectangles_and_round_lenses_without_distortion() {
        let output = Size {
            width: 160,
            height: 400,
        };
        assert_eq!(
            Shape::Round.bounds(256, output),
            Size {
                width: 160,
                height: 160
            }
        );
        assert_eq!(
            Shape::Horizontal.bounds(200, output),
            Size {
                width: 160,
                height: 96
            }
        );
        assert_eq!(
            Shape::Vertical.bounds(200, output),
            Size {
                width: 120,
                height: 200
            }
        );
    }
}

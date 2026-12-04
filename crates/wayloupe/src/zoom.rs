use anyhow::{Result, bail};
use std::str::FromStr;

pub const DEFAULT_STEP: f64 = 0.5;

pub fn factor(value: &str) -> Result<f64, String> {
    match value.parse::<f64>() {
        Ok(factor) if (1.0..=10.0).contains(&factor) => Ok(factor),
        _ => Err("zoom must be between 1 and 10".into()),
    }
}

pub fn step(value: &str) -> Result<f64, String> {
    match value.parse::<f64>() {
        Ok(step) if step > 0.0 && step <= 9.0 => Ok(step),
        _ => Err("zoom step must be greater than 0 and at most 9".into()),
    }
}

pub enum Change {
    Reset,
    Set(f64),
    Adjust { direction: f64, amount: Option<f64> },
}

impl FromStr for Change {
    type Err = anyhow::Error;

    fn from_str(request: &str) -> Result<Self> {
        let parse_factor = |value| factor(value).map_err(anyhow::Error::msg);
        match request.split_whitespace().collect::<Vec<_>>().as_slice() {
            ["reset"] => Ok(Self::Reset),
            ["set", value] if value.parse::<f64>() == Ok(0.0) => Ok(Self::Reset),
            ["set", value] => Ok(Self::Set(parse_factor(value)?)),
            [direction @ ("in" | "out"), rest @ ..] if rest.len() <= 1 => {
                let amount = rest
                    .first()
                    .map(|value| step(value))
                    .transpose()
                    .map_err(anyhow::Error::msg)?;
                Ok(Self::Adjust {
                    direction: if *direction == "in" { 1.0 } else { -1.0 },
                    amount,
                })
            }
            [value] => Ok(Self::Set(parse_factor(value)?)),
            _ => bail!("use zoom in [STEP], zoom out [STEP], zoom set FACTOR, or zoom reset"),
        }
    }
}

impl Change {
    pub fn apply(self, current: f64, step: f64) -> Option<f64> {
        match self {
            Self::Reset => None,
            Self::Set(value) => Some(value),
            Self::Adjust { direction, amount } => {
                Some((current + direction * amount.unwrap_or(step)).clamp(1.0, 10.0))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_commands_adjust_clamp_and_reset() {
        let apply = |command: &str, value| {
            command
                .parse::<Change>()
                .unwrap()
                .apply(value, DEFAULT_STEP)
        };
        assert_eq!(apply("in", 2.0), Some(2.5));
        assert_eq!(apply("out 0.5", 2.0), Some(1.5));
        assert_eq!(apply("in 1.0", 9.5), Some(10.0));
        assert_eq!(apply("out", 1.0), Some(1.0));
        assert_eq!(apply("reset", 3.0), None);
        assert_eq!(apply("set 0", 3.0), None);
        assert_eq!(apply("set 3.5", 1.0), Some(3.5));
        assert_eq!(apply("3.5", 1.0), Some(3.5));
        for invalid in ["in 0", "out NaN", "set 11", "reset 2"] {
            assert!(invalid.parse::<Change>().is_err());
        }
    }
}

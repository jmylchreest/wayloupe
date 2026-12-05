use crate::lens::{self, Shape};
use crate::render::Mode;
use anyhow::{Context, Result, bail, ensure};
use clap::ValueEnum;
use std::{fs, io::ErrorKind, path::PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum Corner {
    #[default]
    Off,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(clap::Args)]
pub struct StartOptions {
    /// Read an explicit KDL file instead of looking in the user configuration directory
    #[arg(long, conflicts_with = "no_config")]
    config: Option<PathBuf>,
    /// Use built-in defaults and command-line flags only
    #[arg(long)]
    no_config: bool,
    #[arg(long, value_enum, help = "Magnifier mode [default: lens]")]
    mode: Option<Mode>,
    #[arg(long, value_parser = crate::zoom::factor, help = "Magnification factor [default: 2]")]
    zoom: Option<f64>,
    #[arg(long, value_parser = crate::zoom::step, help = "Default increment for zoom in and out [default: 0.5]")]
    zoom_step: Option<f64>,
    #[arg(long, value_enum, help = "Zoom indicator position [default: off]")]
    indicator: Option<Corner>,
    #[arg(long, value_parser = lens::size, help = "Lens diameter or long side in logical pixels [default: 384]")]
    lens_size: Option<u32>,
    #[arg(long, value_enum, help = "Lens shape [default: round]")]
    lens_shape: Option<Shape>,
    /// Capture once using wlr-screencopy, then show the frozen view
    #[arg(long)]
    frozen: bool,
    /// Require live capture with the overlay excluded from screen capture
    #[arg(long, conflicts_with = "frozen")]
    overlay_hidden: bool,
    /// Hold the first live frame until the freeze command resumes capture
    #[arg(long, conflicts_with = "frozen")]
    start_paused: bool,
}

pub struct Options {
    pub mode: Mode,
    pub zoom: f64,
    pub zoom_step: f64,
    pub indicator: Corner,
    pub lens_size: u32,
    pub lens_shape: Shape,
    pub live: Option<bool>,
    pub start_paused: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            mode: Mode::Lens,
            zoom: 2.0,
            zoom_step: crate::zoom::DEFAULT_STEP,
            indicator: Corner::Off,
            lens_size: lens::DEFAULT_SIZE,
            lens_shape: Shape::Round,
            live: None,
            start_paused: false,
        }
    }
}

impl StartOptions {
    pub fn load(self) -> Result<Options> {
        let config = if self.no_config {
            Options::default()
        } else if let Some(path) = &self.config {
            let source =
                fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
            Options::parse(&source).with_context(|| format!("parsing {}", path.display()))?
        } else if let Some(base) = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        {
            let path = base.join("wayloupe/config.kdl");
            match fs::read_to_string(&path) {
                Ok(source) => Options::parse(&source)
                    .with_context(|| format!("parsing {}", path.display()))?,
                Err(error) if error.kind() == ErrorKind::NotFound => Options::default(),
                Err(error) => {
                    return Err(error).with_context(|| format!("reading {}", path.display()));
                }
            }
        } else {
            Options::default()
        };
        let options = self.resolve(config);
        ensure!(
            !options.start_paused || options.live != Some(false),
            "--start-paused requires live capture; remove live #false from the configuration"
        );
        Ok(options)
    }

    pub fn resolve(&self, mut config: Options) -> Options {
        config.mode = self.mode.unwrap_or(config.mode);
        config.zoom = self.zoom.unwrap_or(config.zoom);
        config.zoom_step = self.zoom_step.unwrap_or(config.zoom_step);
        config.indicator = self.indicator.unwrap_or(config.indicator);
        config.lens_size = self.lens_size.unwrap_or(config.lens_size);
        config.lens_shape = self.lens_shape.unwrap_or(config.lens_shape);
        if self.frozen || self.overlay_hidden {
            config.live = Some(self.overlay_hidden);
        }
        config.start_paused = self.start_paused;
        config
    }
}

impl Options {
    pub fn parse(source: &str) -> Result<Self> {
        let document: kdl::KdlDocument = source.parse()?;
        let mut config = Self::default();
        let mut seen = std::collections::HashSet::new();
        for node in document.nodes() {
            let name = node.name().value();
            ensure!(seen.insert(name), "duplicate setting {name}");
            ensure!(
                node.children().is_none() && node.entries().len() == 1,
                "{name} requires exactly one argument"
            );
            let value = node
                .get(0)
                .with_context(|| format!("{name} requires a positional argument"))?;
            let string = || {
                value
                    .as_string()
                    .with_context(|| format!("{name} requires a string"))
            };
            match name {
                "mode" => {
                    config.mode = Mode::from_str(string()?, false).map_err(anyhow::Error::msg)?
                }
                "zoom" | "zoom-step" => {
                    let number = value
                        .as_float()
                        .or_else(|| value.as_integer().map(|n| n as f64))
                        .with_context(|| format!("{name} requires a number"))?;
                    if name == "zoom" {
                        config.zoom =
                            crate::zoom::factor(&number.to_string()).map_err(anyhow::Error::msg)?;
                    } else {
                        config.zoom_step =
                            crate::zoom::step(&number.to_string()).map_err(anyhow::Error::msg)?;
                    }
                }
                "lens-size" => {
                    let number = value
                        .as_integer()
                        .context("lens-size requires an integer")?;
                    config.lens_size =
                        lens::size(&number.to_string()).map_err(anyhow::Error::msg)?;
                }
                "lens-shape" => {
                    config.lens_shape =
                        Shape::from_str(string()?, false).map_err(anyhow::Error::msg)?;
                }
                "indicator" => {
                    config.indicator =
                        Corner::from_str(string()?, false).map_err(anyhow::Error::msg)?
                }
                "live" => {
                    config.live = Some(value.as_bool().context("live requires #true or #false")?)
                }
                _ => bail!("unknown setting {name}"),
            }
        }
        Ok(config)
    }
}

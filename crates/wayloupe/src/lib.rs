mod indicator;
mod lens;
mod render;
mod settings;
mod wayland;
mod zoom;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
#[cfg(test)]
use render::Mode;
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::linux::net::SocketAddrExt,
    os::unix::net::{SocketAddr, UnixListener, UnixStream},
    path::PathBuf,
    time::Duration,
};

#[derive(Parser)]
#[command(about = "A local screen magnifier for Wayland")]
pub struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum Switch {
    On,
    Off,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum ModeAction {
    Lens,
    Fullscreen,
    Toggle,
}

#[derive(Subcommand)]
enum LensCommand {
    /// Resize the lens with in [STEP], out [STEP], set PIXELS, or reset
    Size {
        #[arg(value_name = "ACTION_OR_PIXELS")]
        action: String,
        #[arg(value_name = "PIXELS")]
        amount: Option<String>,
    },
    /// Choose the lens shape
    Shape { shape: lens::Shape },
}

#[derive(Subcommand)]
enum Command {
    /// Start a magnifier session
    Start {
        #[command(flatten)]
        options: settings::StartOptions,
    },
    /// Pause or resume the current capture
    Freeze,
    /// Switch between lens and fullscreen
    Mode { mode: ModeAction },
    /// Adjust magnification with in [STEP], out [STEP], set FACTOR, or reset
    Zoom {
        #[arg(value_name = "ACTION_OR_FACTOR")]
        action: String,
        #[arg(value_name = "AMOUNT")]
        amount: Option<String>,
    },
    /// Change the lens size or shape
    Lens {
        #[command(subcommand)]
        command: LensCommand,
    },
    /// Toggle the spotlight, or explicitly turn it on or off
    Spotlight { state: Option<Switch> },
    /// Save the current magnified view as PNG
    Screenshot { path: PathBuf },
    /// Close the magnifier
    Stop,
}

fn address() -> Result<SocketAddr> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    use std::os::unix::fs::MetadataExt;
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is unset")?;
    let display = std::env::var_os("WAYLAND_DISPLAY").unwrap_or_else(|| "wayland-0".into());
    let socket = PathBuf::from(runtime).join(display);
    let metadata = socket
        .metadata()
        .context("locating the Wayland display socket")?;
    let mut key = DefaultHasher::new();
    (metadata.uid(), socket).hash(&mut key);
    Ok(SocketAddr::from_abstract_name(format!(
        "wayloupe-{:016x}",
        key.finish()
    ))?)
}

pub fn run(cli: Cli) -> Result<()> {
    let address = address()?;
    if let Command::Start { options } = cli.command {
        let options = options.load()?;
        let listener =
            UnixListener::bind_addr(&address).context("starting session control socket")?;
        listener.set_nonblocking(true)?;
        return wayland::run(listener, options);
    }
    let request = match cli.command {
        Command::Freeze => "freeze".into(),
        Command::Spotlight { state } => match state {
            None => "spotlight",
            Some(Switch::On) => "spotlight on",
            Some(Switch::Off) => "spotlight off",
        }
        .into(),
        Command::Mode { mode } => match mode {
            ModeAction::Lens => "lens",
            ModeAction::Fullscreen => "fullscreen",
            ModeAction::Toggle => "mode toggle",
        }
        .into(),
        Command::Zoom { action, amount } => {
            let arguments =
                amount.map_or_else(|| action.clone(), |amount| format!("{action} {amount}"));
            arguments.parse::<zoom::Change>()?;
            format!(
                "zoom {}",
                arguments.split_whitespace().collect::<Vec<_>>().join(" ")
            )
        }
        Command::Lens { command } => match command {
            LensCommand::Size { action, amount } => {
                let arguments =
                    amount.map_or_else(|| action.clone(), |amount| format!("{action} {amount}"));
                arguments.parse::<lens::Resize>()?;
                format!(
                    "lens size {}",
                    arguments.split_whitespace().collect::<Vec<_>>().join(" ")
                )
            }
            LensCommand::Shape { shape } => {
                use clap::ValueEnum;
                let value = shape.to_possible_value().context("invalid lens shape")?;
                format!("lens shape {}", value.get_name())
            }
        },
        Command::Screenshot { path } => {
            let absolute = std::path::absolute(path)?;
            let path = absolute.to_str().context("screenshot path must be UTF-8")?;
            anyhow::ensure!(!path.contains('\n'), "screenshot path contains a newline");
            format!("screenshot {path}")
        }
        Command::Stop => "stop".into(),
        Command::Start { .. } => unreachable!(),
    };
    let mut stream =
        UnixStream::connect_addr(&address).context("connecting to the running magnifier")?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    writeln!(stream, "{request}")?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply)?;
    if reply.trim() != "ok" {
        bail!("{}", reply.trim());
    }
    Ok(())
}

fn control(listener: &UnixListener, mut handle: impl FnMut(&str) -> Result<()>) -> Result<()> {
    let (mut stream, _) = match listener.accept() {
        Ok(peer) => peer,
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    stream.set_read_timeout(Some(Duration::from_millis(100)))?;
    stream.set_write_timeout(Some(Duration::from_millis(100)))?;
    // Abstract sockets are visible system-wide. Only the display owner's tools may control capture.
    if rustix::net::sockopt::socket_peercred(&stream)?.uid != rustix::process::geteuid() {
        return Ok(());
    }
    let mut request = String::new();
    let reply = match BufReader::new((&mut stream).take(8192)).read_line(&mut request) {
        Ok(_) if request.ends_with('\n') => handle(request.trim_end_matches('\n')),
        _ => Err(anyhow::anyhow!("invalid command")),
    };
    let _ = match reply {
        Ok(()) => writeln!(stream, "ok"),
        Err(error) => writeln!(stream, "{error:#}"),
    };
    Ok(())
}

#[cfg(test)]
mod settings_contract {
    use super::*;

    #[test]
    fn start_flags_override_kdl_settings() {
        let configured = settings::Options::parse(
            "mode \"fullscreen\"\nzoom 3.5\nindicator \"bottom-left\"\nlens-size 480\nlens-shape \"horizontal\"\nlive #true",
        )
        .unwrap();
        let cli = Cli::try_parse_from([
            "wayloupe",
            "start",
            "--mode",
            "lens",
            "--zoom",
            "2",
            "--indicator",
            "off",
            "--frozen",
            "--lens-size",
            "320",
            "--lens-shape",
            "vertical",
        ])
        .unwrap();
        let Command::Start { options } = cli.command else {
            panic!("expected start");
        };
        let result = options.resolve(configured);
        assert!(matches!(result.mode, Mode::Lens));
        assert_eq!(result.zoom, 2.0);
        assert_eq!(result.indicator, settings::Corner::Off);
        assert_eq!(result.live, Some(false));
        assert_eq!(result.lens_size, 320);
        assert_eq!(result.lens_shape, lens::Shape::Vertical);
    }
}

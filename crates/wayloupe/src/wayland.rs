use crate::render::{self, Frame, Image, Mode, Size};
use crate::{indicator, settings::Corner};
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::BTreeMap,
    fs::File,
    os::unix::{fs::FileExt, net::UnixListener},
    path::Path,
    time::{Duration, Instant},
};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop,
    protocol::{
        wl_buffer, wl_callback, wl_compositor, wl_output, wl_pointer, wl_registry, wl_seat, wl_shm,
        wl_shm_pool, wl_surface,
    },
};
use wayland_protocols::ext::{
    image_capture_source::v1::client::{
        ext_image_capture_source_v1 as source,
        ext_output_image_capture_source_manager_v1 as sources,
    },
    image_copy_capture::v1::client::{
        ext_image_copy_capture_cursor_session_v1 as cursor,
        ext_image_copy_capture_frame_v1 as copy_frame, ext_image_copy_capture_manager_v1 as copy,
        ext_image_copy_capture_session_v1 as session,
    },
};
use wayland_protocols::wp::viewporter::client::{wp_viewport, wp_viewporter};
use wayland_protocols::xdg::xdg_output::zv1::client::{
    zxdg_output_manager_v1 as logical_manager, zxdg_output_v1 as logical_output,
};
use wayland_protocols_wlr::{
    layer_shell::v1::client::{zwlr_layer_shell_v1 as shell, zwlr_layer_surface_v1 as layer},
    screencopy::v1::client::{
        zwlr_screencopy_frame_v1 as legacy_frame, zwlr_screencopy_manager_v1 as legacy,
    },
};

type OutputId = u32;

struct Buffer {
    proxy: wl_buffer::WlBuffer,
    file: File,
    size: Size,
    stride: usize,
    format: wl_shm::Format,
}

impl Buffer {
    fn new(
        shm: &wl_shm::WlShm,
        q: &QueueHandle<State>,
        size: Size,
        stride: usize,
        format: wl_shm::Format,
    ) -> Result<Self> {
        use std::os::fd::AsFd;
        ensure!(stride >= size.width as usize * 4, "invalid buffer stride");
        size.byte_len()?;
        let len = stride
            .checked_mul(size.height as usize)
            .filter(|&len| len <= 256 * 1024 * 1024)
            .context("shared buffer exceeds memory limit")?;
        let file = File::from(rustix::fs::memfd_create(
            "wayloupe",
            rustix::fs::MemfdFlags::CLOEXEC,
        )?);
        file.set_len(len as u64)?;
        let pool = shm.create_pool(file.as_fd(), len as i32, q, ());
        let proxy = pool.create_buffer(
            0,
            size.width as i32,
            size.height as i32,
            stride as i32,
            format,
            q,
            (),
        );
        pool.destroy();
        Ok(Self {
            proxy,
            file,
            size,
            stride,
            format,
        })
    }

    fn read(
        &self,
        transform: wl_output::Transform,
        flipped_y: bool,
        mut pixels: Vec<u8>,
    ) -> Result<Frame> {
        pixels.resize(self.stride * self.size.height as usize, 0);
        self.file.read_exact_at(&mut pixels, 0)?;
        Ok(Frame {
            size: self.size,
            stride: self.stride,
            transform,
            flipped_y,
            pixels,
        })
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        self.proxy.destroy();
    }
}

#[derive(Default)]
struct Capture {
    session: Option<session::ExtImageCopyCaptureSessionV1>,
    cursor: Option<cursor::ExtImageCopyCaptureCursorSessionV1>,
    pending_size: Size,
    pending_format: Option<wl_shm::Format>,
    constraints: Option<(Size, wl_shm::Format)>,
    buffer: Option<Buffer>,
    frame: Option<copy_frame::ExtImageCopyCaptureFrameV1>,
    legacy: Option<legacy_frame::ZwlrScreencopyFrameV1>,
    transform: Option<wl_output::Transform>,
    flipped_y: bool,
    valid_buffer: bool,
}

impl Drop for Capture {
    fn drop(&mut self) {
        if let Some(frame) = self.frame.take() {
            frame.destroy();
        }
        if let Some(frame) = self.legacy.take() {
            frame.destroy();
        }
        if let Some(cursor) = self.cursor.take() {
            cursor.destroy();
        }
        if let Some(session) = self.session.take() {
            session.destroy();
        }
    }
}

struct Output {
    proxy: wl_output::WlOutput,
    name: String,
    logical: Option<(logical_output::ZxdgOutputV1, Size)>,
    size: Size,
    scale: u32,
    transform: wl_output::Transform,
    capture: Capture,
    latest: Option<Frame>,
}

struct Overlay {
    output: OutputId,
    surface: wl_surface::WlSurface,
    layer: layer::ZwlrLayerSurfaceV1,
    configured: bool,
    frame_pending: bool,
    requested_size: Size,
    size: Size,
    scale: u32,
    buffers: Vec<(Buffer, bool)>,
    image: Option<Image>,
    viewport: Option<wp_viewport::WpViewport>,
    destination: Size,
}

impl Overlay {
    fn available_buffer(
        &mut self,
        shm: &wl_shm::WlShm,
        q: &QueueHandle<State>,
        size: Size,
    ) -> Result<Option<&mut (Buffer, bool)>> {
        let allocate = || {
            Buffer::new(
                shm,
                q,
                size,
                size.width as usize * 4,
                wl_shm::Format::Argb8888,
            )
        };
        if let Some(index) = self.buffers.iter().position(|(_, busy)| !*busy) {
            let slot = &mut self.buffers[index];
            if slot.0.size != size {
                slot.0 = allocate()?;
            }
            return Ok(Some(slot));
        }
        if self.buffers.len() < 2 {
            self.buffers.push((allocate()?, false));
            return Ok(self.buffers.last_mut());
        }
        Ok(None)
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        if let Some(viewport) = &self.viewport {
            viewport.destroy();
        }
        self.layer.destroy();
        self.surface.destroy();
    }
}

struct Badge {
    output: OutputId,
    surface: wl_surface::WlSurface,
    layer: layer::ZwlrLayerSurfaceV1,
    configured: bool,
    label: String,
    buffer: Option<Buffer>,
}

impl Drop for Badge {
    fn drop(&mut self) {
        self.layer.destroy();
        self.surface.destroy();
    }
}

struct SnapshotInput {
    output: OutputId,
    surface: wl_surface::WlSurface,
    layer: layer::ZwlrLayerSurfaceV1,
    viewport: wp_viewport::WpViewport,
    buffer: Buffer,
    size: Size,
}

impl Drop for SnapshotInput {
    fn drop(&mut self) {
        self.viewport.destroy();
        self.layer.destroy();
        self.surface.destroy();
    }
}

struct State {
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    shell: Option<shell::ZwlrLayerShellV1>,
    viewporter: Option<wp_viewporter::WpViewporter>,
    logical_manager: Option<logical_manager::ZxdgOutputManagerV1>,
    sources: Option<sources::ExtOutputImageCaptureSourceManagerV1>,
    copy: Option<copy::ExtImageCopyCaptureManagerV1>,
    legacy: Option<legacy::ZwlrScreencopyManagerV1>,
    seat: Option<wl_seat::WlSeat>,
    pointer: Option<wl_pointer::WlPointer>,
    outputs: BTreeMap<OutputId, Output>,
    active: Option<OutputId>,
    center: [f64; 2],
    pointer_position: Option<(OutputId, [f64; 2])>,
    overlay: Option<Overlay>,
    badge: Option<Badge>,
    spotlight_enabled: bool,
    spotlight: Option<Overlay>,
    spotlight_drawn: Option<(Size, [f64; 2], render::SpotlightEdge)>,
    frozen_backdrop: Option<Overlay>,

    snapshot_input: Option<SnapshotInput>,
    indicator: Corner,
    zoom_step: f64,
    mode: Mode,
    lens_opened: Option<Instant>,
    lens_size: u32,
    lens_shape: crate::lens::Shape,
    zoom: f64,
    one_shot: bool,
    pause_first_frame: bool,
    frozen: bool,
    dirty: bool,
    quit: bool,
    error: Option<anyhow::Error>,
}

pub fn run(listener: UnixListener, options: crate::settings::Options) -> Result<()> {
    let crate::settings::Options {
        mode,
        lens_size,
        lens_shape,
        zoom,
        zoom_step,
        live,
        start_paused,
        indicator,
    } = options;
    let conn = Connection::connect_to_env().context("connecting to Wayland")?;
    let mut queue = conn.new_event_queue();
    let q = queue.handle();
    let _registry = conn.display().get_registry(&q, ());
    let mut state = State {
        compositor: None,
        shm: None,
        shell: None,
        viewporter: None,
        logical_manager: None,
        sources: None,
        copy: None,
        legacy: None,
        seat: None,
        pointer: None,
        outputs: BTreeMap::new(),
        active: None,
        center: [0.5; 2],
        pointer_position: None,
        overlay: None,
        badge: None,
        spotlight_enabled: false,
        spotlight: None,
        spotlight_drawn: None,
        frozen_backdrop: None,

        snapshot_input: None,
        indicator,
        zoom_step,
        mode,
        lens_opened: None,
        lens_size,
        lens_shape,
        zoom,
        one_shot: false,
        pause_first_frame: start_paused,
        frozen: false,
        dirty: true,
        quit: false,
        error: None,
    };
    queue.roundtrip(&mut state)?;
    queue.roundtrip(&mut state)?;
    ensure!(
        state.compositor.is_some() && state.shm.is_some() && state.shell.is_some(),
        "Wayland compositor must provide wl_compositor, wl_shm, and layer-shell"
    );
    ensure!(!state.outputs.is_empty(), "no Wayland outputs available");
    let supports_live = state.copy.is_some() && state.sources.is_some() && state.pointer.is_some();
    if live == Some(true) || start_paused {
        ensure!(
            supports_live,
            "live zoom requires output and pointer capture via ext-image-copy-capture; try --frozen"
        );
    }
    state.one_shot = !live.unwrap_or(supports_live);
    if state.one_shot {
        ensure!(
            state.legacy.is_some(),
            "the frozen view requires wlr-screencopy"
        );
        if state.viewporter.is_some() && state.pointer.is_some() {
            tracing::info!(
                "Move the pointer to inspect the frozen snapshot. Right-click or run wayloupe stop to dismiss it."
            );
        } else {
            tracing::info!("Showing a frozen snapshot. Run wayloupe stop to dismiss it.");
        }
    }
    let mut waiting_since = Instant::now();
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use wayland_client::backend::WaylandError;

    while !state.quit {
        queue.dispatch_pending(&mut state)?;
        if let Some(error) = state.error.take() {
            return Err(error);
        }
        state.update(&q)?;
        crate::control(&listener, |request| state.command(request))?;
        state.update(&q)?;
        let timeout = if state.overlay.as_ref().is_some_and(|o| o.image.is_some()) {
            waiting_since = Instant::now();
            None
        } else {
            ensure!(
                waiting_since.elapsed() < Duration::from_secs(8),
                "timed out waiting for a magnified frame"
            );
            Some(Timespec {
                tv_sec: 0,
                tv_nsec: 100_000_000,
            })
        };
        if state.quit {
            break;
        }
        let mut flags = PollFlags::IN;
        match conn.flush() {
            Ok(()) => {}
            Err(WaylandError::Io(error)) if error.kind() == std::io::ErrorKind::WouldBlock => {
                flags |= PollFlags::OUT;
            }
            Err(error) => return Err(error.into()),
        }
        let Some(read) = queue.prepare_read() else {
            continue;
        };
        let mut fds = [
            PollFd::new(&conn, flags),
            PollFd::new(&listener, PollFlags::IN),
        ];
        match poll(&mut fds, timeout.as_ref()) {
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => continue,
            Err(error) => return Err(error.into()),
        }
        if fds[0]
            .revents()
            .intersects(PollFlags::IN | PollFlags::HUP | PollFlags::ERR)
        {
            match read.read() {
                Ok(_) => {}
                Err(WaylandError::Io(error)) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(error.into()),
            }
        }
    }
    drop(state);
    conn.flush()?;
    Ok(())
}

impl State {
    fn command(&mut self, request: &str) -> Result<()> {
        match request {
            "stop" => self.quit = true,
            "freeze" => {
                ensure!(
                    !self.one_shot,
                    "restart the one-shot session to capture a new frame"
                );
                ensure!(
                    self.active
                        .and_then(|id| self.outputs.get(&id))
                        .is_some_and(|o| o.latest.is_some()),
                    "waiting for a capture frame"
                );
                self.frozen = !self.frozen;
                if self.frozen
                    && let Some(output) = self.active.and_then(|id| self.outputs.get_mut(&id))
                    && let Some(frame) = output.capture.frame.take()
                {
                    frame.destroy();
                    output.capture.buffer = None;
                    output.capture.valid_buffer = false;
                } else if !self.frozen
                    && let Some((id, position)) = self.pointer_position
                {
                    self.move_to(id, position);
                }
            }
            "lens" | "fullscreen" | "mode toggle" => {
                let mode = match request {
                    "lens" => Mode::Lens,
                    "fullscreen" => Mode::Fullscreen,
                    _ if self.mode == Mode::Lens => Mode::Fullscreen,
                    _ => Mode::Lens,
                };
                if self.mode != mode {
                    self.mode = mode;
                    self.lens_opened = None;
                    self.overlay = None;
                    self.badge = None;
                    self.spotlight = None;
                    self.dirty = true;
                }
            }
            "spotlight" | "spotlight on" | "spotlight off" => {
                let enabled = match request {
                    "spotlight on" => true,
                    "spotlight off" => false,
                    _ => !self.spotlight_enabled,
                };
                ensure!(
                    !enabled || self.viewporter.is_some(),
                    "spotlight requires Wayland viewporter"
                );
                self.spotlight_enabled = enabled;
            }
            _ if let Some(value) = request.strip_prefix("lens size ") => {
                self.lens_size = value.parse::<crate::lens::Resize>()?.apply(self.lens_size);
                self.dirty = true;
            }
            _ if let Some(value) = request.strip_prefix("lens shape ") => {
                use clap::ValueEnum;
                self.lens_shape =
                    crate::lens::Shape::from_str(value, false).map_err(anyhow::Error::msg)?;
                self.dirty = true;
            }
            _ if let Some(value) = request.strip_prefix("zoom ") => {
                match value
                    .parse::<crate::zoom::Change>()?
                    .apply(self.zoom, self.zoom_step)
                {
                    Some(zoom) => {
                        self.zoom = zoom;
                        self.dirty = true;
                    }
                    None => self.quit = true,
                }
            }
            _ if let Some(path) = request.strip_prefix("screenshot ") => {
                let overlay = self
                    .overlay
                    .as_ref()
                    .context("waiting for the magnified view")?;
                overlay
                    .image
                    .as_ref()
                    .context("waiting for the magnified view")?
                    .save(Path::new(path), overlay.destination)?;
            }
            _ => bail!("unknown command"),
        }
        Ok(())
    }

    fn update(&mut self, q: &QueueHandle<Self>) -> Result<()> {
        self.update_view(q)?;
        self.update_frozen_backdrop(q)?;
        self.update_snapshot_input(q)?;
        self.update_spotlight(q)?;
        self.update_badge(q)
    }

    fn update_frozen_backdrop(&mut self, q: &QueueHandle<Self>) -> Result<()> {
        if !self.frozen || !matches!(self.mode, Mode::Lens) {
            self.frozen_backdrop = None;
            return Ok(());
        }
        let (Some(id), Some(shell), Some(compositor), Some(shm)) =
            (self.active, &self.shell, &self.compositor, &self.shm)
        else {
            return Ok(());
        };
        let Some(output) = self.outputs.get(&id) else {
            return Ok(());
        };
        let Some(frame) = &output.latest else {
            return Ok(());
        };

        if self
            .frozen_backdrop
            .as_ref()
            .is_none_or(|view| view.output != id || view.scale != output.scale)
        {
            let surface = compositor.create_surface(q, ());
            let empty = compositor.create_region(q, ());
            surface.set_input_region(Some(&empty));
            empty.destroy();
            let viewport = self
                .viewporter
                .as_ref()
                .map(|manager| manager.get_viewport(&surface, q, ()));
            if viewport.is_none() {
                surface.set_buffer_scale(output.scale as i32);
            }
            // Render the held desktop below the lens, spotlight, and position-independent controls.
            let layer = shell.get_layer_surface(
                &surface,
                Some(&output.proxy),
                shell::Layer::Top,
                "wayloupe".into(),
                q,
                id,
            );
            layer.set_anchor(layer::Anchor::all());
            layer.set_size(0, 0);
            layer.set_exclusive_zone(-1);
            layer.set_keyboard_interactivity(layer::KeyboardInteractivity::None);
            surface.commit();
            self.frozen_backdrop = Some(Overlay {
                output: id,
                surface,
                layer,
                configured: false,
                frame_pending: false,
                requested_size: Size::default(),
                size: Size::default(),
                scale: output.scale,
                buffers: Vec::new(),
                image: None,
                viewport,
                destination: Size::default(),
            });
        }
        let Some(view) = &mut self.frozen_backdrop else {
            return Ok(());
        };
        let logical = view.size;
        if !view.configured
            || logical.width == 0
            || logical.height == 0
            || logical == view.destination
        {
            return Ok(());
        }
        let native = frame.oriented_size();
        let size = if let Some(viewport) = &view.viewport {
            viewport.set_destination(logical.width as i32, logical.height as i32);
            native
        } else {
            Size {
                width: logical.width * view.scale,
                height: logical.height * view.scale,
            }
        };
        let image = render::render(frame, native, [0.5; 2], 1.0, render::Crop::Fit)?;
        let image = if size == native {
            image
        } else {
            image.scaled(size)?
        };
        let surface = view.surface.clone();
        let Some(slot) = view.available_buffer(shm, q, size)? else {
            return Ok(());
        };
        render::write_surface(&image, &slot.0.file)?;
        surface.attach(Some(&slot.0.proxy), 0, 0);
        surface.damage_buffer(0, 0, size.width as i32, size.height as i32);
        surface.commit();
        slot.1 = true;
        view.destination = logical;
        Ok(())
    }

    fn update_snapshot_input(&mut self, q: &QueueHandle<Self>) -> Result<()> {
        let active = self
            .active
            .filter(|_| self.one_shot && self.frozen && self.pointer.is_some());
        if self
            .snapshot_input
            .as_ref()
            .is_some_and(|input| Some(input.output) == active)
        {
            return Ok(());
        }
        self.snapshot_input = None;
        let (Some(id), Some(compositor), Some(shell), Some(shm), Some(viewporter)) = (
            active,
            &self.compositor,
            &self.shell,
            &self.shm,
            &self.viewporter,
        ) else {
            return Ok(());
        };
        let Some(output) = self.outputs.get(&id) else {
            return Ok(());
        };
        // Old compositors report pointer motion only to the surface under the pointer.
        // A transparent input surface lets snapshot inspection leave the captured pixels fixed.
        let surface = compositor.create_surface(q, ());
        let viewport = viewporter.get_viewport(&surface, q, ());
        let layer = shell.get_layer_surface(
            &surface,
            Some(&output.proxy),
            shell::Layer::Overlay,
            "wayloupe".into(),
            q,
            id,
        );
        layer.set_anchor(layer::Anchor::all());
        layer.set_size(0, 0);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(layer::KeyboardInteractivity::None);
        let buffer = Buffer::new(
            shm,
            q,
            Size {
                width: 1,
                height: 1,
            },
            4,
            wl_shm::Format::Argb8888,
        )?;
        surface.commit();
        self.snapshot_input = Some(SnapshotInput {
            output: id,
            surface,
            layer,
            viewport,
            buffer,
            size: Size::default(),
        });
        Ok(())
    }

    fn update_spotlight(&mut self, q: &QueueHandle<Self>) -> Result<()> {
        let (true, Some(view), Some(compositor), Some(shell), Some(shm), Some(viewporter)) = (
            self.spotlight_enabled,
            &self.overlay,
            &self.compositor,
            &self.shell,
            &self.shm,
            &self.viewporter,
        ) else {
            self.spotlight = None;
            return Ok(());
        };
        let id = view.output;
        let Some(output) = self.outputs.get(&id) else {
            return Ok(());
        };
        if self.spotlight.as_ref().is_none_or(|mask| mask.output != id) {
            let surface = compositor.create_surface(q, ());
            let empty = compositor.create_region(q, ());
            surface.set_input_region(Some(&empty));
            empty.destroy();
            let viewport = viewporter.get_viewport(&surface, q, ());
            let layer = shell.get_layer_surface(
                &surface,
                Some(&output.proxy),
                shell::Layer::Overlay,
                "wayloupe".into(),
                q,
                id,
            );
            layer.set_anchor(layer::Anchor::all());
            layer.set_size(0, 0);
            layer.set_exclusive_zone(-1);
            layer.set_keyboard_interactivity(layer::KeyboardInteractivity::None);
            surface.commit();
            self.spotlight = Some(Overlay {
                output: id,
                surface,
                layer,
                configured: false,
                frame_pending: false,
                requested_size: Size::default(),
                size: Size::default(),
                scale: 1,
                buffers: Vec::new(),
                image: None,
                viewport: Some(viewport),
                destination: Size::default(),
            });
            self.spotlight_drawn = None;
            self.badge = None;
        }
        let Some(mask) = &mut self.spotlight else {
            return Ok(());
        };
        let logical = mask.size;
        if !mask.configured || mask.frame_pending || logical.width == 0 || logical.height == 0 {
            return Ok(());
        }
        let (center, edge) = if matches!(self.mode, Mode::Lens) {
            (
                self.center,
                if self.lens_shape == crate::lens::Shape::Round {
                    render::SpotlightEdge::Circle(f64::from(view.size.width) / 2.0)
                } else {
                    render::SpotlightEdge::Rectangle(view.size)
                },
            )
        } else {
            (self.center, render::SpotlightEdge::Circle(92.0))
        };
        let key = (logical, center, edge);
        if self.spotlight_drawn == Some(key) {
            return Ok(());
        }
        let viewport = mask
            .viewport
            .clone()
            .context("spotlight viewport unavailable")?;
        let surface = mask.surface.clone();
        let size = Size {
            width: logical.width.div_ceil(4),
            height: logical.height.div_ceil(4),
        };
        let Some(slot) = mask.available_buffer(shm, q, size)? else {
            return Ok(());
        };
        let image = render::spotlight_mask(logical, center, edge)?;
        render::write_surface(&image, &slot.0.file)?;
        viewport.set_destination(logical.width as i32, logical.height as i32);
        surface.attach(Some(&slot.0.proxy), 0, 0);
        surface.damage_buffer(0, 0, size.width as i32, size.height as i32);
        surface.frame(q, surface.id());
        surface.commit();
        slot.1 = true;
        mask.frame_pending = true;
        self.spotlight_drawn = Some(key);
        Ok(())
    }

    fn update_badge(&mut self, q: &QueueHandle<Self>) -> Result<()> {
        let (Some(view), Some(compositor), Some(shell), Some(shm)) =
            (&self.overlay, &self.compositor, &self.shell, &self.shm)
        else {
            self.badge = None;
            return Ok(());
        };
        if self.indicator == Corner::Off || view.image.is_none() {
            self.badge = None;
            return Ok(());
        }
        let id = view.output;
        let Some(output) = self.outputs.get(&id) else {
            return Ok(());
        };
        if self.badge.as_ref().is_none_or(|badge| badge.output != id) {
            let surface = compositor.create_surface(q, ());
            let empty = compositor.create_region(q, ());
            surface.set_input_region(Some(&empty));
            empty.destroy();
            // Both overlays use the same namespace so the Niri hide rule excludes both.
            let layer = shell.get_layer_surface(
                &surface,
                Some(&output.proxy),
                shell::Layer::Overlay,
                "wayloupe".into(),
                q,
                id,
            );
            let anchor = match self.indicator {
                Corner::TopLeft => layer::Anchor::Top | layer::Anchor::Left,
                Corner::TopRight => layer::Anchor::Top | layer::Anchor::Right,
                Corner::BottomLeft => layer::Anchor::Bottom | layer::Anchor::Left,
                Corner::BottomRight => layer::Anchor::Bottom | layer::Anchor::Right,
                Corner::Off => return Ok(()),
            };
            layer.set_anchor(anchor);
            layer.set_margin(16, 16, 16, 16);
            layer.set_size(indicator::SIZE.width, indicator::SIZE.height);
            layer.set_exclusive_zone(-1);
            layer.set_keyboard_interactivity(layer::KeyboardInteractivity::None);
            surface.commit();
            self.badge = Some(Badge {
                output: id,
                surface,
                layer,
                configured: false,
                label: String::new(),
                buffer: None,
            });
        }
        let Some(badge) = &mut self.badge else {
            return Ok(());
        };
        let label = indicator::label(self.zoom);
        if badge.configured && label != badge.label {
            let image = indicator::image(&label);
            let buffer = Buffer::new(
                shm,
                q,
                image.size,
                image.size.width as usize * 4,
                wl_shm::Format::Argb8888,
            )?;
            render::write_surface(&image, &buffer.file)?;
            badge.surface.attach(Some(&buffer.proxy), 0, 0);
            badge
                .surface
                .damage_buffer(0, 0, image.size.width as i32, image.size.height as i32);
            badge.surface.commit();
            badge.buffer = Some(buffer);
            badge.label = label;
        }
        Ok(())
    }

    fn update_view(&mut self, q: &QueueHandle<Self>) -> Result<()> {
        if let Some(manager) = &self.logical_manager {
            for (&id, output) in &mut self.outputs {
                if output.logical.is_none() {
                    output.logical = Some((
                        manager.get_xdg_output(&output.proxy, q, id),
                        Size::default(),
                    ));
                }
            }
        }
        if !self.one_shot {
            self.start_sessions(q);
        }
        let Some(id) = self.active.or_else(|| self.outputs.keys().next().copied()) else {
            return Ok(());
        };
        self.active = Some(id);
        if !self.frozen {
            self.capture(id, q)?;
        }
        if self
            .overlay
            .as_ref()
            .is_some_and(|overlay| overlay.output != id)
        {
            self.overlay = None;
        }
        let Some(output) = self.outputs.get(&id) else {
            return Ok(());
        };
        let Some(frame) = &output.latest else {
            return Ok(());
        };
        let lens = matches!(self.mode, Mode::Lens);
        let scale = output.scale;
        let oriented = frame.oriented_size();
        let logical = output
            .logical
            .as_ref()
            .map(|(_, size)| *size)
            .filter(|size| size.width != 0 && size.height != 0)
            .unwrap_or(Size {
                width: (oriented.width / scale).max(1),
                height: (oriented.height / scale).max(1),
            });
        let (width, height) = if lens {
            let bounds = self.lens_shape.bounds(self.lens_size, logical);
            (bounds.width, bounds.height)
        } else {
            (0, 0)
        };
        let (Some(compositor), Some(shell), Some(shm)) = (&self.compositor, &self.shell, &self.shm)
        else {
            bail!("Wayland graphics globals disappeared");
        };
        if self
            .overlay
            .as_ref()
            .is_none_or(|overlay| overlay.output != id || overlay.scale != scale)
        {
            let surface = compositor.create_surface(q, ());
            let empty = compositor.create_region(q, ());
            surface.set_input_region(Some(&empty));
            empty.destroy();
            let viewport = self
                .viewporter
                .as_ref()
                .map(|manager| manager.get_viewport(&surface, q, ()));
            if viewport.is_none() {
                surface.set_buffer_scale(scale as i32);
            }
            let layer = shell.get_layer_surface(
                &surface,
                Some(&output.proxy),
                shell::Layer::Overlay,
                "wayloupe".into(),
                q,
                id,
            );
            let anchor = layer::Anchor::Top | layer::Anchor::Left;
            layer.set_anchor(if lens {
                anchor
            } else {
                anchor | layer::Anchor::Right | layer::Anchor::Bottom
            });
            layer.set_size(width, height);
            layer.set_exclusive_zone(-1);
            layer.set_keyboard_interactivity(layer::KeyboardInteractivity::None);
            surface.commit();
            self.spotlight = None;
            self.badge = None;
            self.overlay = Some(Overlay {
                output: id,
                surface,
                layer,
                configured: false,
                frame_pending: false,
                requested_size: Size { width, height },
                size: Size { width, height },
                scale,
                buffers: Vec::new(),
                image: None,
                viewport,
                destination: Size::default(),
            });
            self.dirty = true;
        }
        let Some(overlay) = self.overlay.as_mut() else {
            return Ok(());
        };
        let requested_size = Size { width, height };
        if overlay.requested_size != requested_size {
            // Commit the new size and buffer together. The compositor can keep the same
            // size hint when the lens already extends past the edge.
            overlay.requested_size = requested_size;
            overlay.size = requested_size;
            overlay.layer.set_size(width, height);
            self.dirty = true;
        }
        if !overlay.configured || overlay.frame_pending {
            return Ok(());
        }
        let opening_progress = if lens {
            let opened = self.lens_opened.get_or_insert_with(Instant::now);
            (opened.elapsed().as_secs_f64() / 0.12).min(1.0)
        } else {
            1.0
        };
        let animate = opening_progress < 1.0;
        if !self.dirty && !animate {
            return Ok(());
        }
        if let Some(viewport) = &overlay.viewport {
            viewport.set_destination(overlay.size.width as i32, overlay.size.height as i32);
        }
        let destination = if overlay.viewport.is_some() && lens {
            let native = |span: u32, physical: u32, logical: u32| {
                (u64::from(span) * u64::from(physical)).div_ceil(u64::from(logical)) as u32
            };
            Size {
                width: native(overlay.size.width, oriented.width, logical.width),
                height: native(overlay.size.height, oriented.height, logical.height),
            }
        } else if overlay.viewport.is_some() {
            oriented
        } else {
            Size {
                width: overlay.size.width * scale,
                height: overlay.size.height * scale,
            }
        };
        let (size, sample_zoom) = if overlay.viewport.is_some() && !lens {
            // Let the compositor upscale the cropped pixels. The full-resolution image is only
            // materialized when exporting a PNG.
            let reduced = |span| ((f64::from(span) / self.zoom).round() as u32).max(1);
            (
                Size {
                    width: reduced(destination.width),
                    height: reduced(destination.height),
                },
                1.0,
            )
        } else {
            let zoom = 1.0 + (self.zoom - 1.0) * opening_progress;
            (destination, zoom)
        };
        let layer = overlay.layer.clone();
        let surface = overlay.surface.clone();
        let lens_size = overlay.size;
        let Some(slot) = overlay.available_buffer(shm, q, size)? else {
            return Ok(());
        };
        let crop = if lens {
            let left = render::lens_margin(self.center[0], logical.width, lens_size.width);
            let top = render::lens_margin(self.center[1], logical.height, lens_size.height);
            layer.set_margin(top, 0, 0, left);
            render::Crop::Lens {
                round: self.lens_shape == crate::lens::Shape::Round,
            }
        } else {
            render::Crop::Fit
        };
        let image = render::render(frame, size, self.center, sample_zoom, crop)?;
        render::write_surface(&image, &slot.0.file)?;
        surface.attach(Some(&slot.0.proxy), 0, 0);
        surface.damage_buffer(0, 0, size.width as i32, size.height as i32);
        surface.frame(q, surface.id());
        surface.commit();
        slot.1 = true;
        overlay.frame_pending = true;
        overlay.image = Some(image);
        overlay.destination = destination;
        self.dirty = animate;
        Ok(())
    }

    fn move_to(&mut self, id: OutputId, position: [f64; 2]) {
        self.active = Some(id);
        self.center = position;
        self.dirty = true;
    }

    fn remove_output(&mut self, id: OutputId) {
        if let Some(output) = self.outputs.remove(&id) {
            if self
                .pointer_position
                .is_some_and(|(output, _)| output == id)
            {
                self.pointer_position = None;
            }
            if self.active == Some(id) {
                self.overlay = None;
                self.active = None;
                self.frozen = false;
                self.center = [0.5; 2];
            }
            if let Some((logical, _)) = output.logical {
                logical.destroy();
            }
            if output.proxy.version() >= 3 {
                output.proxy.release();
            }
        }
    }

    fn start_sessions(&mut self, q: &QueueHandle<Self>) {
        let (Some(sources), Some(copy), Some(pointer)) = (&self.sources, &self.copy, &self.pointer)
        else {
            return;
        };
        for (&id, output) in &mut self.outputs {
            if output.capture.session.is_some() {
                continue;
            }
            let source = sources.create_source(&output.proxy, q, ());
            output.capture.session =
                Some(copy.create_session(&source, copy::Options::empty(), q, id));
            output.capture.cursor =
                Some(copy.create_pointer_cursor_session(&source, pointer, q, id));
            source.destroy();
        }
    }

    fn capture(&mut self, id: OutputId, q: &QueueHandle<Self>) -> Result<()> {
        let output = self
            .outputs
            .get_mut(&id)
            .context("active output disappeared")?;
        let capture = &mut output.capture;
        if self.one_shot {
            if capture.legacy.is_none() && output.latest.is_none() {
                let legacy = self.legacy.as_ref().context("wlr-screencopy unavailable")?;
                capture.legacy = Some(legacy.capture_output(0, &output.proxy, q, id));
            }
        } else if let Some((size, format)) = capture.constraints
            && let Some(session) = &capture.session
            && capture.frame.is_none()
        {
            if capture
                .buffer
                .as_ref()
                .is_none_or(|buffer| buffer.size != size || buffer.format != format)
            {
                let shm = self.shm.as_ref().context("wl_shm unavailable")?;
                capture.valid_buffer = false;
                capture.buffer = Some(Buffer::new(shm, q, size, size.width as usize * 4, format)?);
            }
            let buffer = capture.buffer.as_ref().context("missing capture buffer")?;
            let frame = session.create_frame(q, id);
            frame.attach_buffer(&buffer.proxy);
            if !capture.valid_buffer {
                frame.damage_buffer(0, 0, size.width as i32, size.height as i32);
            }
            frame.capture();
            capture.frame = Some(frame);
        }
        Ok(())
    }

    fn capture_ready(&mut self, id: OutputId, transform: wl_output::Transform, flipped_y: bool) {
        if let Some(output) = self.outputs.get_mut(&id)
            && !(self.frozen && self.active == Some(id))
            && let Some(buffer) = &output.capture.buffer
        {
            let pixels = output
                .latest
                .take()
                .map_or_else(Vec::new, |frame| frame.pixels);
            match buffer.read(transform, flipped_y, pixels) {
                Ok(frame) => {
                    output.latest = Some(frame);
                    self.dirty |= self.active == Some(id);
                    if self.active == Some(id) {
                        self.frozen |= self.one_shot || std::mem::take(&mut self.pause_first_frame);
                    }
                }
                Err(error) => self.error = Some(error),
            }
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        q: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } => match interface.as_str() {
                "wl_compositor" if version >= 4 => {
                    state.compositor = Some(registry.bind(name, 4, q, ()))
                }
                "zxdg_output_manager_v1" => {
                    state.logical_manager = Some(registry.bind(name, version.min(3), q, ()))
                }
                "wp_viewporter" => state.viewporter = Some(registry.bind(name, 1, q, ())),
                "wl_shm" => state.shm = Some(registry.bind(name, 1, q, ())),
                "zwlr_layer_shell_v1" => state.shell = Some(registry.bind(name, 1, q, ())),
                "ext_output_image_capture_source_manager_v1" => {
                    state.sources = Some(registry.bind(name, 1, q, ()))
                }
                "ext_image_copy_capture_manager_v1" => {
                    state.copy = Some(registry.bind(name, 1, q, ()))
                }
                "zwlr_screencopy_manager_v1" if version >= 3 => {
                    state.legacy = Some(registry.bind(name, 3, q, ()))
                }
                "wl_seat" if state.seat.is_none() => {
                    state.seat = Some(registry.bind(name, version.min(7), q, ()))
                }
                "wl_output" => {
                    state.outputs.insert(
                        name,
                        Output {
                            proxy: registry.bind(name, version.min(4), q, name),
                            name: name.to_string(),
                            logical: None,
                            size: Size::default(),
                            scale: 1,
                            transform: wl_output::Transform::Normal,
                            capture: Capture::default(),
                            latest: None,
                        },
                    );
                }
                _ => {}
            },
            wl_registry::Event::GlobalRemove { name } => state.remove_output(name),
            _ => {}
        }
    }
}

impl Dispatch<wl_output::WlOutput, OutputId> for State {
    fn event(
        state: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        id: &OutputId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(output) = state.outputs.get_mut(id) else {
            return;
        };
        match event {
            wl_output::Event::Geometry {
                transform: WEnum::Value(transform),
                ..
            } => output.transform = transform,
            wl_output::Event::Mode {
                flags: WEnum::Value(flags),
                width,
                height,
                ..
            } if flags.contains(wl_output::Mode::Current) && width > 0 && height > 0 => {
                output.size = Size {
                    width: width as u32,
                    height: height as u32,
                };
            }
            wl_output::Event::Scale { factor } => output.scale = factor.max(1) as u32,
            wl_output::Event::Name { name } => output.name = name,
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(
        state: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        q: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(caps),
        } = event
        {
            if caps.contains(wl_seat::Capability::Pointer) {
                if state.pointer.is_none() {
                    state.pointer = Some(seat.get_pointer(q, ()));
                }
            } else if let Some(pointer) = state.pointer.take() {
                for output in state.outputs.values_mut() {
                    output.capture = Capture::default();
                }
                if pointer.version() >= 3 {
                    pointer.release();
                }
            }
        }
    }
}

impl Dispatch<session::ExtImageCopyCaptureSessionV1, OutputId> for State {
    fn event(
        state: &mut Self,
        proxy: &session::ExtImageCopyCaptureSessionV1,
        event: session::Event,
        id: &OutputId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(output) = state.outputs.get_mut(id) else {
            return;
        };
        let capture = &mut output.capture;
        if capture.session.as_ref() != Some(proxy) {
            return;
        }
        match event {
            session::Event::BufferSize { width, height } => {
                capture.pending_size = Size { width, height }
            }
            session::Event::ShmFormat {
                format: WEnum::Value(format @ (wl_shm::Format::Xrgb8888 | wl_shm::Format::Argb8888)),
            } => capture.pending_format = Some(format),
            session::Event::Done => {
                capture.constraints = capture
                    .pending_format
                    .take()
                    .map(|format| (capture.pending_size, format));
                if capture.constraints.is_none() {
                    state.error = Some(anyhow::anyhow!(
                        "output {} offered no supported shared-memory formats",
                        output.name
                    ));
                }
            }
            session::Event::Stopped => {
                tracing::debug!(output = %output.name, "capture session stopped");
                state.remove_output(*id);
            }
            _ => {}
        }
    }
}

impl Dispatch<copy_frame::ExtImageCopyCaptureFrameV1, OutputId> for State {
    fn event(
        state: &mut Self,
        proxy: &copy_frame::ExtImageCopyCaptureFrameV1,
        event: copy_frame::Event,
        id: &OutputId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(output) = state.outputs.get_mut(id) else {
            return;
        };
        let capture = &mut output.capture;
        if capture.frame.as_ref() != Some(proxy) {
            return;
        }
        match event {
            copy_frame::Event::Transform {
                transform: WEnum::Value(transform),
            } => capture.transform = Some(transform),
            copy_frame::Event::Ready => {
                let transform = capture
                    .transform
                    .take()
                    .unwrap_or(wl_output::Transform::Normal);
                capture.frame = None;
                capture.valid_buffer = true;
                proxy.destroy();
                state.capture_ready(*id, transform, false);
            }
            copy_frame::Event::Failed { reason } => {
                capture.frame = None;
                capture.transform = None;
                capture.valid_buffer = false;
                proxy.destroy();
                if !matches!(
                    reason,
                    WEnum::Value(copy_frame::FailureReason::BufferConstraints)
                ) {
                    tracing::warn!(output = %output.name, ?reason, "capture frame failed");
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<cursor::ExtImageCopyCaptureCursorSessionV1, OutputId> for State {
    fn event(
        state: &mut Self,
        proxy: &cursor::ExtImageCopyCaptureCursorSessionV1,
        event: cursor::Event,
        id: &OutputId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(output) = state.outputs.get(id) else {
            return;
        };
        if output.capture.cursor.as_ref() != Some(proxy) {
            return;
        }
        if let cursor::Event::Position { x, y } = event {
            let size = output.size.transformed(output.transform);
            if (0..size.width as i32).contains(&x) && (0..size.height as i32).contains(&y) {
                let position = [
                    f64::from(x) / f64::from(size.width),
                    f64::from(y) / f64::from(size.height),
                ];
                state.pointer_position = Some((*id, position));
                if !state.frozen || state.active == Some(*id) {
                    state.move_to(*id, position);
                }
            }
        }
    }
}

impl Dispatch<legacy_frame::ZwlrScreencopyFrameV1, OutputId> for State {
    fn event(
        state: &mut Self,
        proxy: &legacy_frame::ZwlrScreencopyFrameV1,
        event: legacy_frame::Event,
        id: &OutputId,
        _: &Connection,
        q: &QueueHandle<Self>,
    ) {
        let Some(output) = state.outputs.get_mut(id) else {
            return;
        };
        let capture = &mut output.capture;
        if capture.legacy.as_ref() != Some(proxy) {
            return;
        }
        match event {
            legacy_frame::Event::Buffer {
                format: WEnum::Value(format @ (wl_shm::Format::Xrgb8888 | wl_shm::Format::Argb8888)),
                width,
                height,
                stride,
            } => {
                if let Some(shm) = &state.shm {
                    match Buffer::new(shm, q, Size { width, height }, stride as usize, format) {
                        Ok(buffer) => capture.buffer = Some(buffer),
                        Err(error) => state.error = Some(error),
                    }
                }
            }
            legacy_frame::Event::BufferDone => {
                if let Some(buffer) = &capture.buffer {
                    proxy.copy(&buffer.proxy);
                } else if state.error.is_none() {
                    state.error = Some(anyhow::anyhow!(
                        "screencopy offered no supported shared-memory format"
                    ));
                }
            }
            legacy_frame::Event::Flags {
                flags: WEnum::Value(flags),
            } => capture.flipped_y = flags.contains(legacy_frame::Flags::YInvert),
            legacy_frame::Event::Ready { .. } => {
                let flipped_y = capture.flipped_y;
                capture.legacy = None;
                proxy.destroy();
                state.capture_ready(*id, wl_output::Transform::Normal, flipped_y);
            }
            legacy_frame::Event::Failed => {
                state.error = Some(anyhow::anyhow!(
                    "screencopy failed on output {}",
                    output.name
                ));
            }
            _ => {}
        }
    }
}

impl Dispatch<layer::ZwlrLayerSurfaceV1, OutputId> for State {
    fn event(
        state: &mut Self,
        proxy: &layer::ZwlrLayerSurfaceV1,
        event: layer::Event,
        _: &OutputId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let Some(input) = &mut state.snapshot_input
            && &input.layer == proxy
        {
            match event {
                layer::Event::Configure {
                    serial,
                    width,
                    height,
                } => {
                    proxy.ack_configure(serial);
                    if width > 0 && height > 0 {
                        input.size = Size { width, height };
                        input.viewport.set_destination(width as i32, height as i32);
                        input.surface.attach(Some(&input.buffer.proxy), 0, 0);
                        input.surface.damage_buffer(0, 0, 1, 1);
                        input.surface.commit();
                    }
                }
                layer::Event::Closed => state.snapshot_input = None,
                _ => {}
            }
            return;
        }
        if let Some(badge) = &mut state.badge
            && &badge.layer == proxy
        {
            match event {
                layer::Event::Configure { serial, .. } => {
                    proxy.ack_configure(serial);
                    badge.configured = true;
                }
                layer::Event::Closed => state.badge = None,
                _ => {}
            }
            return;
        }
        let is_spotlight = state
            .spotlight
            .as_ref()
            .is_some_and(|overlay| &overlay.layer == proxy);
        let is_backdrop = state
            .frozen_backdrop
            .as_ref()
            .is_some_and(|overlay| &overlay.layer == proxy);
        let target = if is_spotlight {
            &mut state.spotlight
        } else if is_backdrop {
            &mut state.frozen_backdrop
        } else {
            &mut state.overlay
        };
        let Some(overlay) = target.as_mut().filter(|overlay| &overlay.layer == proxy) else {
            return;
        };
        match event {
            layer::Event::Configure {
                serial,
                width,
                height,
            } => {
                proxy.ack_configure(serial);
                // A lens has an explicit size so it can extend past the output edge.
                // The compositor may suggest only the portion that fits on screen.
                if overlay.requested_size == Size::default()
                    && width != 0
                    && height != 0
                    && overlay.size != (Size { width, height })
                {
                    overlay.size = Size { width, height };
                    state.dirty = true;
                }
                overlay.configured = true;
            }
            layer::Event::Closed => {
                *target = None;
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_buffer::WlBuffer, ()> for State {
    fn event(
        state: &mut Self,
        proxy: &wl_buffer::WlBuffer,
        _: wl_buffer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        for overlay in state
            .overlay
            .iter_mut()
            .chain(&mut state.spotlight)
            .chain(&mut state.frozen_backdrop)
        {
            if let Some((_, busy)) = overlay
                .buffers
                .iter_mut()
                .find(|(buffer, _)| &buffer.proxy == proxy)
            {
                *busy = false;
            }
        }
    }
}

impl Dispatch<wl_callback::WlCallback, wayland_client::backend::ObjectId> for State {
    fn event(
        state: &mut Self,
        _: &wl_callback::WlCallback,
        _: wl_callback::Event,
        id: &wayland_client::backend::ObjectId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        for overlay in state.overlay.iter_mut().chain(&mut state.spotlight) {
            if overlay.surface.id() == *id {
                overlay.frame_pending = false;
            }
        }
    }
}

delegate_noop!(State: ignore wl_compositor::WlCompositor);
delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
impl Dispatch<wl_pointer::WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(input) = &state.snapshot_input else {
            return;
        };
        // Wayland sends these events only while the snapshot input surface has pointer focus.
        let (x, y) = match event {
            wl_pointer::Event::Enter {
                surface,
                surface_x,
                surface_y,
                ..
            } if surface == input.surface => (surface_x, surface_y),
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => (surface_x, surface_y),
            wl_pointer::Event::Button {
                button: 0x111,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } => {
                state.quit = true;
                return;
            }
            _ => return,
        };
        if input.size.width > 0 && input.size.height > 0 {
            state.move_to(
                input.output,
                [
                    (x / f64::from(input.size.width)).clamp(0.0, 1.0),
                    (y / f64::from(input.size.height)).clamp(0.0, 1.0),
                ],
            );
        }
    }
}
delegate_noop!(State: ignore wl_surface::WlSurface);
delegate_noop!(State: ignore wayland_client::protocol::wl_region::WlRegion);
delegate_noop!(State: ignore shell::ZwlrLayerShellV1);
delegate_noop!(State: ignore sources::ExtOutputImageCaptureSourceManagerV1);
delegate_noop!(State: ignore source::ExtImageCaptureSourceV1);
delegate_noop!(State: ignore copy::ExtImageCopyCaptureManagerV1);
delegate_noop!(State: ignore legacy::ZwlrScreencopyManagerV1);

delegate_noop!(State: ignore wp_viewport::WpViewport);
delegate_noop!(State: ignore wp_viewporter::WpViewporter);

impl Dispatch<logical_output::ZxdgOutputV1, OutputId> for State {
    fn event(
        state: &mut Self,
        _: &logical_output::ZxdgOutputV1,
        event: logical_output::Event,
        id: &OutputId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let logical_output::Event::LogicalSize { width, height } = event
            && width > 0
            && height > 0
            && let Some((_, size)) = state
                .outputs
                .get_mut(id)
                .and_then(|output| output.logical.as_mut())
        {
            *size = Size {
                width: width as u32,
                height: height as u32,
            };
            state.dirty |= state.active == Some(*id);
        }
    }
}

delegate_noop!(State: ignore logical_manager::ZxdgOutputManagerV1);

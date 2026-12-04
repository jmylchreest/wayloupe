use std::{fs::File, os::fd::AsFd, os::unix::fs::FileExt};

use wayland_client::{
    Connection, Dispatch, QueueHandle, WEnum, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_buffer, wl_compositor, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface,
    },
};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1 as shell, zwlr_layer_surface_v1 as layer,
};

pub const LEFT: [u8; 4] = [230, 140, 32, 255];
pub const STRIPES: [[u8; 4]; 2] = [[200, 60, 200, 255], [50, 240, 100, 255]];
pub const RIGHT: [u8; 4] = [20, 170, 190, 255];

#[derive(Default)]
pub struct Pattern {
    pub size: [u32; 2],
    pub clicks: u32,
    pub pointer: Option<[f64; 2]>,
}

impl Pattern {
    pub fn init(conn: &Connection) -> (Self, wayland_client::EventQueue<Self>) {
        let (globals, mut queue) = registry_queue_init(conn).unwrap();
        let q = queue.handle();
        let compositor: wl_compositor::WlCompositor = globals.bind(&q, 4..=4, ()).unwrap();
        let shell: shell::ZwlrLayerShellV1 = globals.bind(&q, 1..=1, ()).unwrap();
        let shm: wl_shm::WlShm = globals.bind(&q, 1..=1, ()).unwrap();
        let _seat: wl_seat::WlSeat = globals.bind(&q, 1..=7, ()).unwrap();
        let surface = compositor.create_surface(&q, ());
        let layer = shell.get_layer_surface(
            &surface,
            None,
            shell::Layer::Top,
            "wayloupe-test-pattern".into(),
            &q,
            (),
        );
        layer.set_anchor(layer::Anchor::all());
        layer.set_size(0, 0);
        layer.set_exclusive_zone(-1);
        surface.commit();
        let mut state = Self::default();
        super::eventually(|| {
            queue.roundtrip(&mut state).unwrap();
            (state.size != [0, 0]).then_some(())
        });
        let [width, height] = state.size;
        let bytes: Vec<_> = (0..height)
            .flat_map(|_| {
                (0..width).flat_map(|x| {
                    let [r, g, b, a] = if x.abs_diff(width / 4) <= 3 {
                        STRIPES[0]
                    } else if x.abs_diff(width * 3 / 4) <= 3 {
                        STRIPES[1]
                    } else if x < width / 2 {
                        LEFT
                    } else {
                        RIGHT
                    };
                    u32::from_be_bytes([a, r, g, b]).to_ne_bytes()
                })
            })
            .collect();
        let file = File::from(
            rustix::fs::memfd_create("wayloupe-test-pattern", rustix::fs::MemfdFlags::CLOEXEC)
                .unwrap(),
        );
        file.set_len(bytes.len() as u64).unwrap();
        file.write_all_at(&bytes, 0).unwrap();
        let pool = shm.create_pool(file.as_fd(), bytes.len() as i32, &q, ());
        let buffer = pool.create_buffer(
            0,
            width as i32,
            height as i32,
            width as i32 * 4,
            wl_shm::Format::Xrgb8888,
            &q,
            (),
        );
        surface.attach(Some(&buffer), 0, 0);
        surface.damage_buffer(0, 0, width as i32, height as i32);
        surface.commit();
        queue.roundtrip(&mut state).unwrap();
        (state, queue)
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Pattern {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<layer::ZwlrLayerSurfaceV1, ()> for Pattern {
    fn event(
        state: &mut Self,
        proxy: &layer::ZwlrLayerSurfaceV1,
        event: layer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let layer::Event::Configure {
            serial,
            width,
            height,
        } = event
        {
            proxy.ack_configure(serial);
            state.size = [width, height];
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Pattern {
    fn event(
        _: &mut Self,
        proxy: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        q: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(caps),
        } = event
            && caps.contains(wl_seat::Capability::Pointer)
        {
            proxy.get_pointer(q, ());
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Pattern {
    fn event(
        state: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter {
                surface_x,
                surface_y,
                ..
            }
            | wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => {
                state.pointer = Some([surface_x, surface_y]);
            }
            wl_pointer::Event::Button {
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } => {
                state.clicks += 1;
            }
            _ => {}
        }
    }
}

delegate_noop!(Pattern: ignore wl_buffer::WlBuffer);
delegate_noop!(Pattern: ignore wl_compositor::WlCompositor);
delegate_noop!(Pattern: ignore wl_shm::WlShm);
delegate_noop!(Pattern: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Pattern: ignore wl_surface::WlSurface);
delegate_noop!(Pattern: ignore shell::ZwlrLayerShellV1);

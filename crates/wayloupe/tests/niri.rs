#[path = "support/pattern.rs"]
mod pattern;

use std::{
    ffi::OsString,
    fs::{self, File},
    io::{BufRead, BufReader},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use x11rb::{
    connection::Connection as _,
    protocol::{xproto, xproto::ConnectionExt, xtest},
};

struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[track_caller]
fn eventually<T>(mut attempt: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        if let Some(result) = attempt() {
            return result;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the nested Wayland session"
        );
        thread::sleep(Duration::from_millis(40));
    }
}

struct Session {
    _niri: Process,
    _xvfb: Process,
    directory: tempfile::TempDir,
    display: OsString,
    x11_display: String,
}

impl Session {
    fn start(live: bool) -> Self {
        let directory = tempfile::Builder::new()
            .prefix("wltest-")
            .tempdir()
            .unwrap();
        let root = directory.path();
        fs::set_permissions(root, fs::Permissions::from_mode(0o700)).unwrap();
        let mut xvfb = Process(
            Command::new("Xvfb")
                .args([
                    "-displayfd",
                    "1",
                    "-nolisten",
                    "tcp",
                    "-screen",
                    "0",
                    "1920x1080x24",
                ])
                .stdout(Stdio::piped())
                .stderr(File::create(root.join("xvfb.log")).unwrap())
                .spawn()
                .expect("install Xvfb to run the isolated compositor tests"),
        );
        let stdout = xvfb.0.stdout.take().unwrap();
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let mut display = String::new();
            let _ = sender.send(
                BufReader::new(stdout)
                    .read_line(&mut display)
                    .map(|_| display),
            );
        });
        let display = receiver
            .recv_timeout(Duration::from_secs(10))
            .expect("Xvfb startup timeout")
            .unwrap();
        assert!(
            !display.trim().is_empty(),
            "{}",
            fs::read_to_string(root.join("xvfb.log"))
                .unwrap()
                .lines()
                .take(12)
                .collect::<Vec<_>>()
                .join("\n")
        );
        let x11_display = format!(":{}", display.trim());
        let config = root.join("niri.kdl");
        let hide = if live {
            "layer-rule { match namespace=\"^wayloupe$\"; block-out-from \"screen-capture\" kind=\"hide\"; }"
        } else {
            ""
        };
        fs::write(
            &config,
            format!("hotkey-overlay {{ skip-at-startup; }}\nanimations {{ off; }}\nlayout {{ background-color \"#286caa\"; }}\noverview {{ backdrop-color \"#286caa\"; }}\n{hide}\n"),
        )
        .unwrap();
        let log = root.join("niri.log");
        let log_file = File::create(&log).unwrap();
        let compositor = std::env::var_os("WAYLOUPE_TEST_NIRI").unwrap_or_else(|| "niri".into());
        let mut niri = Process(
            Command::new(compositor)
                .arg("--config")
                .arg(&config)
                .env("XDG_RUNTIME_DIR", root)
                .env("DISPLAY", &x11_display)
                .env("WINIT_UNIX_BACKEND", "x11")
                .env("LIBGL_ALWAYS_SOFTWARE", "1")
                .env_remove("WAYLAND_DISPLAY")
                .env_remove("WAYLAND_SOCKET")
                .env_remove("NIRI_SOCKET")
                .env_remove("NIRI_CONFIG")
                .env_remove("XAUTHORITY")
                .env_remove("DBUS_SESSION_BUS_ADDRESS")
                .stdout(log_file.try_clone().unwrap())
                .stderr(log_file)
                .spawn()
                .expect("install Niri or set WAYLOUPE_TEST_NIRI"),
        );
        let display = eventually(|| {
            assert!(
                niri.0.try_wait().unwrap().is_none(),
                "{}",
                fs::read_to_string(&log).unwrap()
            );
            fs::read_dir(root).unwrap().flatten().find_map(|entry| {
                let name = entry.file_name();
                let text = name.to_str()?;
                (text.starts_with("wayland-") && !text.ends_with(".lock")).then_some(name)
            })
        });
        Self {
            _niri: niri,
            _xvfb: xvfb,
            directory,
            display,
            x11_display,
        }
    }

    fn client(&self, executable: &str) -> Command {
        let mut command = Command::new(executable);
        command
            .env("XDG_RUNTIME_DIR", self.directory.path())
            .env("WAYLAND_DISPLAY", &self.display)
            .env("XDG_CONFIG_HOME", self.directory.path())
            .env_remove("WAYLAND_SOCKET")
            .env_remove("NIRI_SOCKET")
            .env_remove("DISPLAY");
        command
    }

    fn magnifier(&self) -> Command {
        self.client(env!("CARGO_BIN_EXE_wayloupe"))
    }

    fn screenshot(&self, path: &Path, process: &mut Process) -> (png::OutputInfo, Vec<u8>) {
        eventually(|| {
            assert!(
                process.0.try_wait().unwrap().is_none(),
                "{}",
                fs::read_to_string(self.directory.path().join("magnifier.log")).unwrap()
            );
            let result = self
                .magnifier()
                .arg("screenshot")
                .arg(path)
                .output()
                .unwrap();
            result.status.success().then_some(())
        });
        decode(path)
    }

    fn control(&self, args: &[&str]) {
        let result = self.magnifier().args(args).output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
}

fn decode(path: &Path) -> (png::OutputInfo, Vec<u8>) {
    let mut reader = png::Decoder::new(BufReader::new(File::open(path).unwrap()))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    pixels.truncate(info.buffer_size());
    (info, pixels)
}

fn check_pointer(session: &Session, process: &mut Process) {
    let connection = wayland_client::Connection::from_socket(
        std::os::unix::net::UnixStream::connect(session.directory.path().join(&session.display))
            .unwrap(),
    )
    .unwrap();
    let (mut fixture, mut events) = pattern::Pattern::init(&connection);
    let (x11, screen) = x11rb::connect(Some(&session.x11_display)).unwrap();
    let root = x11.setup().roots[screen].root;
    let window = eventually(|| {
        x11.query_tree(root)
            .unwrap()
            .reply()
            .unwrap()
            .children
            .into_iter()
            .find(|&window| {
                let geometry = x11.get_geometry(window).unwrap().reply().unwrap();
                u32::from(geometry.width) == fixture.size[0]
                    && u32::from(geometry.height) == fixture.size[1]
            })
    });

    session.control(&["mode", "lens"]);
    for (index, color) in pattern::STRIPES.into_iter().enumerate() {
        let [width, height] = fixture.size;
        let x = (width * (1 + 2 * index as u32) / 4) as i16;
        let y = (height / 2) as i16;
        let root_position = x11
            .translate_coordinates(window, root, x, y)
            .unwrap()
            .reply()
            .unwrap();
        xtest::fake_input(
            &x11,
            xproto::MOTION_NOTIFY_EVENT,
            0,
            0,
            root,
            root_position.dst_x,
            root_position.dst_y,
            0,
        )
        .unwrap()
        .check()
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        eventually(|| {
            events.roundtrip(&mut fixture).unwrap();
            assert!(
                Instant::now() < deadline,
                "Wayland pointer location {:?}, expected ({x}, {y}); X11 pointer at {:?}",
                fixture.pointer,
                x11.query_pointer(window).unwrap().reply().unwrap()
            );
            fixture.pointer.filter(|&[actual_x, actual_y]| {
                (actual_x - f64::from(x)).abs() <= 2.0 && (actual_y - f64::from(y)).abs() <= 2.0
            })
        });
        let path = session.directory.path().join("pointer.png");
        eventually(|| {
            let (info, pixels) = session.screenshot(&path, process);
            fs::remove_file(&path).unwrap();
            let center = ((info.height / 2 * info.width + info.width / 2) * 4) as usize;
            (pixels[center..center + 4] == color).then_some(())
        });
        // The desktop has a seven-pixel stripe. At 2× the stripe extends five
        // pixels right of the pointer only when the displayed lens follows it.
        eventually(|| {
            let reply = x11
                .get_image(
                    xproto::ImageFormat::Z_PIXMAP,
                    root,
                    root_position.dst_x + 5,
                    root_position.dst_y,
                    1,
                    1,
                    u32::MAX,
                )
                .unwrap()
                .reply()
                .unwrap();
            let [red, green, blue, _] = color;
            (reply.data.get(..3) == Some(&[blue, green, red])).then_some(())
        });
        for event in [xproto::BUTTON_PRESS_EVENT, xproto::BUTTON_RELEASE_EVENT] {
            xtest::fake_input(&x11, event, 1, 0, root, 0, 0, 0)
                .unwrap()
                .check()
                .unwrap();
        }
        eventually(|| {
            events.roundtrip(&mut fixture).unwrap();
            (fixture.clicks == index as u32 + 1).then_some(())
        });
    }
}

fn check_indicator(session: &Session, width: u32, height: u32) {
    let (x11, screen) = x11rb::connect(Some(&session.x11_display)).unwrap();
    let root = x11.setup().roots[screen].root;
    let window = eventually(|| {
        x11.query_tree(root)
            .unwrap()
            .reply()
            .unwrap()
            .children
            .into_iter()
            .find(|&window| {
                let geometry = x11.get_geometry(window).unwrap().reply().unwrap();
                u32::from(geometry.width) == width && u32::from(geometry.height) == height
            })
    });
    let pixels = |x| {
        x11.get_image(
            xproto::ImageFormat::Z_PIXMAP,
            window,
            x,
            16,
            64,
            24,
            u32::MAX,
        )
        .unwrap()
        .reply()
        .unwrap()
        .data
    };
    let pixel = |x, y| {
        let reply = x11
            .get_image(xproto::ImageFormat::Z_PIXMAP, window, x, y, 1, 1, u32::MAX)
            .unwrap()
            .reply()
            .unwrap();
        [reply.data[0], reply.data[1], reply.data[2]]
    };
    let motion = |x, y| {
        let target = x11
            .translate_coordinates(window, root, x, y)
            .unwrap()
            .reply()
            .unwrap();
        xtest::fake_input(
            &x11,
            xproto::MOTION_NOTIFY_EVENT,
            0,
            0,
            root,
            target.dst_x,
            target.dst_y,
            0,
        )
        .unwrap()
        .check()
        .unwrap();
    };
    let x = (width / 3) as i16;
    let y = (height / 2) as i16;
    let next = (width * 2 / 3) as i16;
    let original = [0xaa, 0x6c, 0x28];
    motion(x, y);
    session.control(&["spotlight"]);
    let deadline = Instant::now() + Duration::from_secs(4);
    eventually(|| {
        let near = pixel(x, y + 28);
        let far = pixel(next, y + 28);
        assert!(
            Instant::now() < deadline,
            "spotlight pixels {near:?} {far:?}; {}",
            fs::read_to_string(session.directory.path().join("magnifier.log")).unwrap()
        );
        (near == original && far[0] < original[0]).then_some(())
    });
    session.control(&["spotlight", "on"]);
    motion(next, y);
    eventually(|| {
        (pixel(next, y + 28) == original && pixel(x, y + 28)[0] < original[0]).then_some(())
    });
    let screenshot = session.directory.path().join("spotlight.png");
    session.control(&["screenshot", screenshot.to_str().unwrap()]);
    let (_, exported) = decode(&screenshot);
    assert!(
        exported
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| *pixel == [0x28, 0x6c, 0xaa, 255])
    );
    session.control(&["spotlight", "off"]);
    eventually(|| (pixel(x, y + 28) == original).then_some(()));
    let right = width as i16 - 80;
    let initial = eventually(|| {
        let actual = pixels(right);
        let (pixels, _) = actual.as_chunks::<4>();
        let has_background = pixels
            .iter()
            .any(|pixel| pixel[..3].iter().all(|&value| value < 60));
        let has_label = pixels
            .iter()
            .any(|pixel| pixel[..3].iter().all(|&value| value > 220));
        (has_background && has_label).then_some(actual)
    });
    assert_ne!(pixels(16), initial);
    session.control(&["zoom", "in"]);
    let increased = eventually(|| {
        let actual = pixels(right);
        (actual != initial).then_some(actual)
    });
    session.control(&["zoom", "set", "2.5"]);
    assert_eq!(pixels(right), increased);
    session.control(&["zoom", "out", "0.5"]);
    eventually(|| (pixels(right) == initial).then_some(()));
    session.control(&["zoom", "set", "1"]);
    let reset = eventually(|| {
        let actual = pixels(right);
        (actual != initial).then_some(actual)
    });
    assert_ne!(reset, initial);
    session.control(&["zoom", "set", "2"]);
}

fn check_lens_geometry(session: &Session, process: &mut Process) {
    let path = session.directory.path().join("lens-geometry.png");
    let check = |process: &mut Process, expected, alpha| {
        eventually(|| {
            let (info, pixels) = session.screenshot(&path, process);
            fs::remove_file(&path).unwrap();
            ((info.width, info.height) == expected && pixels[3] == alpha).then_some(())
        });
    };
    session.control(&["lens", "size", "in"]);
    check(process, (416, 416), 0);
    session.control(&["lens", "size", "out", "16"]);
    check(process, (400, 400), 0);
    session.control(&["lens", "size", "set", "320"]);
    session.control(&["lens", "shape", "square"]);
    check(process, (320, 320), 255);
    session.control(&["lens", "shape", "horizontal"]);
    check(process, (320, 192), 255);
    session.control(&["lens", "shape", "vertical"]);
    check(process, (192, 320), 255);
    session.control(&["lens", "size", "reset"]);
    session.control(&["lens", "shape", "round"]);
    check(process, (384, 384), 0);
}

fn check_view(live: bool) {
    let session = Session::start(live);
    let root = session.directory.path();
    let log = File::create(root.join("magnifier.log")).unwrap();
    fs::create_dir(root.join("wayloupe")).unwrap();
    fs::write(
        root.join("wayloupe/config.kdl"),
        "indicator \"bottom-left\"\n",
    )
    .unwrap();
    let mut command = session.magnifier();
    command.args(["start", "--indicator", "top-right"]);
    if live {
        command.arg("--start-paused");
    } else {
        command.arg("--frozen");
    }
    let mut process = Process(command.stderr(log).spawn().unwrap());

    let (info, lens) = session.screenshot(&root.join("lens.png"), &mut process);
    assert_eq!((info.width, info.height), (384, 384));
    assert_eq!(info.color_type, png::ColorType::Rgba);
    assert_eq!(&lens[..4], &[0, 0, 0, 0]);
    let center = (192 * 384 + 192) * 4;
    assert_eq!(&lens[center..center + 4], &[0x28, 0x6c, 0xaa, 255]);

    check_lens_geometry(&session, &mut process);
    session.control(&["mode", "toggle"]);
    let (info, fullscreen) = session.screenshot(&root.join("fullscreen.png"), &mut process);
    assert!(info.width > 384 && info.height > 384);
    assert!(
        fullscreen
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| *pixel == [0x28, 0x6c, 0xaa, 255])
    );
    session.control(&["mode", "toggle"]);
    let (restored, _) = session.screenshot(&root.join("restored-lens.png"), &mut process);
    assert_eq!((restored.width, restored.height), (384, 384));
    session.control(&["mode", "fullscreen"]);
    check_indicator(&session, info.width, info.height);
    if live {
        // Change the actual scene under the frozen overlay, then resume capture.
        fs::write(root.join("niri.kdl"), "hotkey-overlay { skip-at-startup; }\nanimations { off; }\nlayout { background-color \"#814629\"; }\noverview { backdrop-color \"#814629\"; }\nlayer-rule { match namespace=\"^wayloupe$\"; block-out-from \"screen-capture\" kind=\"hide\"; }\n").unwrap();
        let (_, held) = session.screenshot(&root.join("held.png"), &mut process);
        assert_eq!(held, fullscreen);
        session.control(&["freeze"]);
        let path = root.join("updated.png");
        let deadline = Instant::now() + Duration::from_secs(8);
        eventually(|| {
            let (_, pixels) = session.screenshot(&path, &mut process);
            assert!(
                Instant::now() < deadline,
                "updated pixel: {:?}\nNiri:\n{}\nWayloupe:\n{}",
                pixels.get(..4),
                fs::read_to_string(root.join("niri.log")).unwrap(),
                fs::read_to_string(root.join("magnifier.log")).unwrap()
            );
            fs::remove_file(&path).unwrap();
            (pixels.get(..4) == Some(&[0x81, 0x46, 0x29, 255])).then_some(())
        });
    }
    if live {
        session.control(&["freeze"]);
        let (_, held_again) = session.screenshot(&root.join("held-again.png"), &mut process);
        assert_eq!(&held_again[..4], &[0x81, 0x46, 0x29, 255]);
        session.control(&["freeze"]);
        session.control(&["spotlight", "on"]);
        check_pointer(&session, &mut process);
        session.control(&["spotlight", "off"]);
    }
    session.control(if live {
        &["zoom", "reset"]
    } else {
        &["zoom", "set", "0"]
    });
    eventually(|| process.0.try_wait().unwrap())
        .success()
        .then_some(())
        .expect("clean shutdown");
}

#[test]
#[ignore = "requires Niri and Xvfb"]
fn frozen_capture_and_overlay_on_isolated_niri() {
    check_view(false);
}

#[test]
#[ignore = "requires Niri with ext-image-copy-capture and the layer hide rule, plus Xvfb"]
fn live_capture_excludes_its_overlay_on_isolated_niri() {
    check_view(true);
}

#[test]
#[ignore = "requires Niri and Xvfb"]
fn frozen_navigation_uses_original_pixels_after_scene_disappears() {
    let session = Session::start(false);
    let root_path = session.directory.path();
    let connection = wayland_client::Connection::from_socket(
        std::os::unix::net::UnixStream::connect(root_path.join(&session.display)).unwrap(),
    )
    .unwrap();
    let (fixture, events) = pattern::Pattern::init(&connection);
    let [width, height] = fixture.size;
    let (x11, screen) = x11rb::connect(Some(&session.x11_display)).unwrap();
    let root = x11.setup().roots[screen].root;
    let window = eventually(|| {
        x11.query_tree(root)
            .unwrap()
            .reply()
            .unwrap()
            .children
            .into_iter()
            .find(|&window| {
                let geometry = x11.get_geometry(window).unwrap().reply().unwrap();
                u32::from(geometry.width) == width && u32::from(geometry.height) == height
            })
    });
    let motion = |x: u32, y: u32| {
        let target = x11
            .translate_coordinates(window, root, x as i16, y as i16)
            .unwrap()
            .reply()
            .unwrap();
        xtest::fake_input(
            &x11,
            xproto::MOTION_NOTIFY_EVENT,
            0,
            0,
            root,
            target.dst_x,
            target.dst_y,
            0,
        )
        .unwrap()
        .check()
        .unwrap();
    };
    let log = File::create(root_path.join("magnifier.log")).unwrap();
    let mut process = Process(
        session
            .magnifier()
            .args(["start", "--frozen"])
            .stderr(log)
            .spawn()
            .unwrap(),
    );
    session.screenshot(&root_path.join("initial.png"), &mut process);
    drop(events);
    drop(connection);

    let outside_lens = || {
        let reply = x11
            .get_image(
                xproto::ImageFormat::Z_PIXMAP,
                window,
                24,
                24,
                1,
                1,
                u32::MAX,
            )
            .unwrap()
            .reply()
            .unwrap();
        [reply.data[2], reply.data[1], reply.data[0], 255]
    };
    // The Wayland scene is gone. The captured frame must still cover the area outside the lens.
    eventually(|| (outside_lens() == pattern::LEFT).then_some(()));
    let sample = |process: &mut Process, color| {
        let path = root_path.join("navigation.png");
        let deadline = Instant::now() + Duration::from_secs(3);
        eventually(|| {
            let (info, pixels) = session.screenshot(&path, process);
            fs::remove_file(&path).unwrap();
            let center = ((info.height / 2 * info.width + info.width / 2) * 4) as usize;
            assert!(
                Instant::now() < deadline,
                "expected {color:?}, got {:?} at center of {}x{}; {}",
                &pixels[center..center + 4],
                info.width,
                info.height,
                fs::read_to_string(root_path.join("magnifier.log")).unwrap()
            );
            (pixels[center..center + 4] == color).then_some(())
        });
    };
    motion(width / 4, height / 2);
    sample(&mut process, pattern::STRIPES[0]);
    session.control(&["zoom", "set", "3"]);
    let stripe_at_current_zoom = |process: &mut Process, diameter| {
        let path = root_path.join("resize-zoom.png");
        eventually(|| {
            let (info, pixels) = session.screenshot(&path, process);
            fs::remove_file(&path).unwrap();
            (info.width == diameter && info.height == diameter).then(|| {
                let offset = ((info.height / 2 * info.width + info.width / 2 + 8) * 4) as usize;
                pixels[offset..offset + 4].to_vec()
            })
        })
    };
    // The first PNG with the new geometry must still sample the stripe at 3×.
    session.control(&["lens", "size", "set", "320"]);
    assert_eq!(
        stripe_at_current_zoom(&mut process, 320),
        pattern::STRIPES[0]
    );
    session.control(&["lens", "size", "reset"]);
    assert_eq!(
        stripe_at_current_zoom(&mut process, 384),
        pattern::STRIPES[0]
    );
    motion(width / 4, 12);
    let edge_pixel = |y| {
        let reply = x11
            .get_image(
                xproto::ImageFormat::Z_PIXMAP,
                window,
                (width / 4 + 8) as i16,
                y,
                1,
                1,
                u32::MAX,
            )
            .unwrap()
            .reply()
            .unwrap();
        [reply.data[2], reply.data[1], reply.data[0], 255]
    };
    // The magnified stripe is visible below the pointer, but the lens only
    // extends half its diameter down from that point, even at the output edge.
    eventually(|| {
        (edge_pixel(80) == pattern::STRIPES[0] && edge_pixel(240) == pattern::LEFT).then_some(())
    });
    motion(width / 4, height - 12);
    let bottom = height as i16;
    eventually(|| (edge_pixel(bottom - 50) == pattern::STRIPES[0]).then_some(()));
    // A resize at the edge must keep the full diameter and the same magnification.
    session.control(&["lens", "size", "set", "400"]);
    assert_eq!(
        stripe_at_current_zoom(&mut process, 400),
        pattern::STRIPES[0]
    );
    eventually(|| {
        (edge_pixel(bottom - 150) == pattern::STRIPES[0]
            && edge_pixel(bottom - 240) == pattern::LEFT)
            .then_some(())
    });
    session.control(&["lens", "size", "reset"]);
    session.control(&["zoom", "set", "2"]);
    motion(width * 3 / 4, height / 2);
    sample(&mut process, pattern::STRIPES[1]);
    session.control(&["mode", "fullscreen"]);
    motion(width / 8, height / 2);
    sample(&mut process, pattern::STRIPES[0]);
    motion(width * 7 / 8, height / 2);
    sample(&mut process, pattern::STRIPES[1]);

    for event in [xproto::BUTTON_PRESS_EVENT, xproto::BUTTON_RELEASE_EVENT] {
        xtest::fake_input(&x11, event, 3, 0, root, 0, 0, 0)
            .unwrap()
            .check()
            .unwrap();
    }
    assert!(eventually(|| process.0.try_wait().unwrap()).success());
    eventually(|| (outside_lens() == [0x28, 0x6c, 0xaa, 255]).then_some(()));
}

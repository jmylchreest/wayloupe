# Wayloupe

Wayloupe is a screen magnifier for Wayland, built for Niri. The lens follows your pointer. You can resize it, change its shape, or dim the rest of the screen with a spotlight. Freeze the display to inspect a frame, or switch to fullscreen to look around one output.

https://github.com/user-attachments/assets/8782f65c-7079-48f4-b316-a4d2c0500e7e

[Download the MP4](docs/demo/wayloupe-demo.mp4) · [Browse the screenshots](docs/demo/chapters.md)

## Try it

Download the Linux x86-64 binary from [GitHub Releases](https://github.com/jmylchreest/wayloupe/releases), or install from a checkout with Rustup:

```sh
cargo install --locked --path crates/wayloupe
wayloupe start
```

Move the pointer to explore a frozen snapshot. Right-click to close it, or run `wayloupe stop` from another terminal. Snapshot mode works on Niri 26.04.

Live mode keeps the desktop usable under the lens. It requires a compatible Niri build and a layer rule that hides the overlay from its own capture. See [the live setup and keybinding examples](docs/usage.md#make-live-capture-the-default-in-niri).

## Controls

Send these commands from another terminal or bind them in Niri.

| Command | What it does |
| --- | --- |
| `wayloupe zoom in` / `zoom out` | Change zoom by 0.5×. Add a number for a custom step. |
| `wayloupe lens size in` / `lens size out` | Resize the lens without changing zoom. |
| `wayloupe lens shape horizontal` | Switch to a wide rectangle. |
| `wayloupe spotlight` | Toggle dimming around the lens. |
| `wayloupe freeze` | Hold or resume the current live view. |
| `wayloupe mode fullscreen` | Magnify the active output for inspection. |
| `wayloupe screenshot lens.png` | Save the magnified view as a PNG. |
| `wayloupe zoom reset` / `stop` | Close Wayloupe. |

[Configuration and commands](docs/usage.md) · [Tests and demo recording](docs/development.md)

# Wayloupe

Wayloupe is a screen magnifier for Wayland. The lens follows your pointer. You can resize it, change its shape, or dim the rest of the screen with a spotlight. Freeze the display to inspect a frame, or switch to fullscreen to look around one output.

https://github.com/user-attachments/assets/8782f65c-7079-48f4-b316-a4d2c0500e7e

[Download the MP4](docs/demo/wayloupe-demo.mp4) · [Browse the screenshots](docs/demo/chapters.md)

## Try it

Download the Linux x86-64 binary from [GitHub Releases](https://github.com/jmylchreest/wayloupe/releases), or install from a checkout with Rustup:

```sh
cargo install --locked --path crates/wayloupe
wayloupe start
```

On Arch Linux x86-64, choose one AUR package. All three install `/usr/bin/wayloupe`.

| Install | What you get |
| --- | --- |
| `paru -S wayloupe` | Build the [stable release](contrib/aur/wayloupe/PKGBUILD) from source |
| `paru -S wayloupe-bin` | Install the prebuilt release binary |
| `paru -S wayloupe-git` | Build the [latest commit](contrib/aur/wayloupe-git/PKGBUILD) from Git |

Through `0.1.2-2`, `wayloupe` installed the prebuilt binary. From `0.1.2-3`, upgrading it builds from source. To keep using prebuilt releases, switch explicitly with `paru -S wayloupe-bin`.

Wayloupe uses live capture when the running compositor supports output and cursor capture. In live mode, the magnifier follows the pointer across monitors. When those protocols are unavailable, Wayloupe opens a frozen snapshot of a single output. Right-click to close a snapshot, or run `wayloupe stop`.

Live capture requires the compositor to exclude Wayloupe from its own capture. Use `wayloupe start --frozen` on Sway and Hyprland for snapshot mode. See the [compositor compatibility guide](docs/usage.md#compositor-compatibility) and [Niri setup](docs/usage.md#set-up-live-capture-in-niri).

## Controls

Send these commands from another terminal or bind them in Niri.

| Command | What it does |
| --- | --- |
| `wayloupe zoom in` / `zoom out` | Change zoom by 0.5×. Add a number for a custom step. |
| `wayloupe lens size in` / `lens size out` | Resize the lens without changing zoom. |
| `wayloupe lens shape horizontal` | Switch to a wide rectangle. |
| `wayloupe spotlight` | Toggle dimming around the lens. |
| `wayloupe freeze` | Hold or resume the current live view. |
| `wayloupe mode toggle` | Switch the running magnifier between lens and fullscreen. |
| `wayloupe mode fullscreen` | Magnify the active output for inspection. |
| `wayloupe screenshot lens.png` | Save the magnified view as a PNG. |
| `wayloupe zoom reset` / `stop` | Close Wayloupe. |

### Example niri keybindings

Add these entries inside your existing `binds` block. Adjust `~/.local/bin/wayloupe` to match your installation. Scroll up with **Mod+Ctrl** to open the lens at 1.25×. **Mod+Ctrl+F12** starts in fullscreen if Wayloupe is closed, or switches modes while it’s running.

```kdl
Mod+Ctrl+WheelScrollUp cooldown-ms=100 { spawn-sh "~/.local/bin/wayloupe zoom in 2>/dev/null || exec ~/.local/bin/wayloupe start --zoom 1.25"; }
Mod+Ctrl+WheelScrollDown cooldown-ms=100 { spawn-sh "~/.local/bin/wayloupe zoom out"; }
Mod+Ctrl+Alt+WheelScrollUp cooldown-ms=100 { spawn-sh "~/.local/bin/wayloupe lens size in"; }
Mod+Ctrl+Alt+WheelScrollDown cooldown-ms=100 { spawn-sh "~/.local/bin/wayloupe lens size out"; }
Mod+Ctrl+MouseMiddle hotkey-overlay-title="Reset screen zoom" { spawn-sh "~/.local/bin/wayloupe zoom reset"; }
Mod+Ctrl+MouseLeft hotkey-overlay-title="Toggle magnifier spotlight" { spawn-sh "~/.local/bin/wayloupe spotlight"; }
Mod+Ctrl+MouseRight hotkey-overlay-title="Toggle magnifier freeze" { spawn-sh "~/.local/bin/wayloupe freeze"; }
Mod+Ctrl+BackSpace hotkey-overlay-title="Close screen magnifier" { spawn-sh "~/.local/bin/wayloupe stop"; }
Mod+Ctrl+F12 repeat=false hotkey-overlay-title="Toggle fullscreen magnifier" { spawn-sh "~/.local/bin/wayloupe mode toggle 2>/dev/null || exec ~/.local/bin/wayloupe start --mode fullscreen"; }
```

To change a running lens’s shape, bind a key to `wayloupe lens shape` with one of `round`, `square`, `horizontal`, or `vertical`. Each shortcut selects a specific shape. For example, these optional bindings switch between a wide lens and a round one.

```kdl
Mod+Ctrl+F10 repeat=false { spawn-sh "~/.local/bin/wayloupe lens shape horizontal"; }
Mod+Ctrl+F11 repeat=false { spawn-sh "~/.local/bin/wayloupe lens shape round"; }
```

[KDL options and defaults](docs/usage.md#optional-configuration) · [Commands](docs/usage.md#session-commands) · [Tests and demo recording](docs/development.md)

## License

[MIT](LICENSE)

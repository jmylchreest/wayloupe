# Using Wayloupe

## Build and run

The repository pins Rust 1.100.1 and uses edition 2024.

```sh
cargo install --locked --path crates/wayloupe
wayloupe start --indicator top-right
```

By default, Wayloupe selects live capture when the running compositor advertises output and cursor capture through `ext-image-copy-capture-v1` and exposes a pointer. Otherwise, it uses `wlr-screencopy` to capture the first advertised output once. Right-click, run `wayloupe stop`, or press Ctrl+C in the starting terminal to dismiss the snapshot.

### Compositor compatibility

Wayloupe needs Wayland shared-memory buffers and `zwlr_layer_shell_v1` to display its overlay. Snapshot mode requires `zwlr_screencopy_manager_v1` version 3. A pointer and `wp_viewporter` enable panning inside the snapshot and right-click dismissal.

| Compositor | Setup |
| --- | --- |
| Niri | Use the layer rule below on a build that supports live output and cursor capture. Niri 26.04 supports snapshots. |
| Sway | Start with `wayloupe start --frozen`. [Sway 1.11 added the live capture protocols](https://github.com/swaywm/sway/releases/tag/1.11), which can trigger automatic live selection. Use `live #false` to keep using snapshots. |
| Hyprland | Start with `wayloupe start --frozen`. Hyprland's [documented `no_screen_share` layer rule](https://wiki.hypr.land/0.53.0/configuring/window-rules/#layer-rules) blacks out the layer. Wayloupe needs to see the desktop underneath it. |
| Other Wayland compositors | Use snapshots if the required protocols are available. Live capture also needs the compositor to omit the `wayloupe` layer from the captured scene. |

Snapshot startup and PNG export were verified in headless Sway 1.12 and nested Hyprland 0.57.0.

Automatic selection checks the advertised protocols and pointer availability. Wayland provides no standard way for Wayloupe to detect whether its overlay is excluded from capture. If the lens shows its own image or a black patch, use `--frozen` for that launch or set `live #false` in KDL.

### Set up live capture in Niri

Run a Niri build with output and cursor support for `ext-image-copy-capture-v1` and layer hiding for direct screen capture. The Niri 26.04 release supports Wayloupe snapshots and rejects the hide rule below. An upstream build can still report `26.04` in its version string, so check the revision and validate the rule. The integration suite uses revision `531038d81871ab68c5d279156333ff52bee4df4b`.

Add this to your Niri `rules.kdl` if your main config includes it, or directly to `config.kdl`. The `kind="hide"` property lets Wayloupe capture the desktop behind its own overlay. The plain `block-out-from "screen-capture"` rule paints the overlay area black in the captured frame.

```kdl
layer-rule {
    match namespace="^wayloupe$"
    block-out-from "screen-capture" kind="hide"
}
```

Validate with the same compatible Niri binary you’ll run for the desktop session. If validation rejects `kind`, use `--frozen` or set `live #false` until you switch builds. Wayloupe detects the capture protocols at launch and relies on the configured Niri rule to exclude its overlay.

```sh
niri validate -c "${XDG_CONFIG_HOME:-$HOME/.config}/niri/config.kdl"
```

Then put the following in `$XDG_CONFIG_HOME/wayloupe/config.kdl` or `~/.config/wayloupe/config.kdl` when `XDG_CONFIG_HOME` is unset.

```kdl
mode "lens"
zoom 1.25
zoom-step 0.5
lens-size 384
lens-shape "round"
indicator "top-right"
```

Omit the `live` setting for automatic selection. Set `live #false` to always start with a snapshot, or `live #true` to require live capture. The `--frozen` and `--overlay-hidden` flags override that setting for one launch. Use `--start-paused` to require live capture and hold its first frame.

### Example Niri keybindings

Add these entries inside the existing Niri `binds` block. Replace `~/.local/bin/wayloupe` if your binary lives elsewhere. The bindings use `Mod` for the compositor modifier, usually Super or Meta on a desktop session.

```kdl
Mod+Ctrl+WheelScrollUp cooldown-ms=100 {
    spawn-sh "~/.local/bin/wayloupe zoom in 2>/dev/null || exec ~/.local/bin/wayloupe start --zoom 1.25";
}
Mod+Ctrl+WheelScrollDown cooldown-ms=100 { spawn-sh "~/.local/bin/wayloupe zoom out"; }
Mod+Ctrl+Alt+WheelScrollUp cooldown-ms=100 { spawn-sh "~/.local/bin/wayloupe lens size in"; }
Mod+Ctrl+Alt+WheelScrollDown cooldown-ms=100 { spawn-sh "~/.local/bin/wayloupe lens size out"; }
Mod+Ctrl+MouseMiddle hotkey-overlay-title="Reset screen zoom" { spawn-sh "~/.local/bin/wayloupe zoom reset"; }
Mod+Ctrl+MouseLeft hotkey-overlay-title="Toggle magnifier spotlight" { spawn-sh "~/.local/bin/wayloupe spotlight"; }
Mod+Ctrl+MouseRight hotkey-overlay-title="Toggle magnifier freeze" { spawn-sh "~/.local/bin/wayloupe freeze"; }
Mod+Ctrl+BackSpace hotkey-overlay-title="Close screen magnifier" { spawn-sh "~/.local/bin/wayloupe stop"; }
Mod+Ctrl+F12 repeat=false hotkey-overlay-title="Toggle fullscreen magnifier" {
    spawn-sh "~/.local/bin/wayloupe mode toggle 2>/dev/null || exec ~/.local/bin/wayloupe start --mode fullscreen";
}
```

With a live Wayloupe session running, Meta+Ctrl+right-click holds the latest frame across the active output. Press it again to resume live capture. Press it a third time to hold a new frame. On Niri 26.04, the launch bindings use the snapshot fallback with default Wayloupe settings, and it can be dismissed with Meta+Ctrl+Backspace.

### Session commands

```sh
wayloupe start --overlay-hidden --zoom 2
wayloupe mode fullscreen
wayloupe zoom in
wayloupe zoom out 0.5
wayloupe zoom set 3
wayloupe freeze
wayloupe screenshot ~/Pictures/magnified.png
wayloupe zoom reset
```

Run the first command in a terminal or from a Niri keybinding, then send subsequent commands from another terminal. `zoom in` and `zoom out` adjust by 0.5× unless you supply an amount. Zoom stays within 1×–10×. `zoom reset` and `zoom set 0` both close the session. Use `zoom set 1` to keep it open at 1×. The shorter `zoom 3` form sets 3×.

In a live session, `freeze` holds the whole output on a fixed frame you can pan around. Toggle it again to bring the output and magnifier back to live content. Start with `wayloupe start --overlay-hidden --start-paused` to hold the first live frame and resume with `wayloupe freeze` in the same process. Use a fresh filename for each screenshot.

Run `wayloupe spotlight` to toggle a soft spotlight around the lens or, in fullscreen, around the pointer. Use `wayloupe spotlight on` or `wayloupe spotlight off` for an explicit state. The spotlight starts dimming at the lens outline with a soft transition and stays out of screenshots.

### Lens size and shape

```sh
wayloupe lens size in
wayloupe lens size out 16
wayloupe lens size set 384
wayloupe lens size reset
wayloupe lens shape horizontal
```

Size changes by 32 logical pixels unless you supply a step. The value is the diameter for `round`, the side for `square`, or the long side for `horizontal` and `vertical` rectangles. Rectangles use a 5:3 aspect ratio. Size is limited to 64–1024 logical pixels and fits within the output. Reset restores 384 pixels while leaving the session running.

### Optional configuration

Wayloupe reads `$XDG_CONFIG_HOME/wayloupe/config.kdl` when `XDG_CONFIG_HOME` is an absolute path. Otherwise it uses `~/.config/wayloupe/config.kdl`. A missing default file is fine. Use `wayloupe start --config PATH` to read a specific file or `wayloupe start --no-config` to skip the file. Explicit startup flags override corresponding file settings.

Each setting takes one positional value and can appear once. Omitted settings use the defaults below. Wayloupe reports an error for unknown settings or invalid values.

| KDL option | Default | Accepted values and effect | CLI override |
| --- | --- | --- | --- |
| `mode` | `"lens"` | `"lens"` opens a local magnifier. `"fullscreen"` magnifies the active output. | `--mode` |
| `zoom` | `2` | Number from 1 to 10 inclusive. Sets the initial magnification factor. | `--zoom` |
| `zoom-step` | `0.5` | Number greater than 0 and at most 9. Sets the increment for `zoom in` and `zoom out` when no amount is given. | `--zoom-step` |
| `lens-size` | `384` | Integer from 64 to 1024 logical pixels. Sets the diameter, side, or long side for the chosen shape. | `--lens-size` |
| `lens-shape` | `"round"` | `"round"`, `"square"`, `"horizontal"`, or `"vertical"`. | `--lens-shape` |
| `indicator` | `"off"` | `"off"`, `"top-left"`, `"top-right"`, `"bottom-left"`, or `"bottom-right"`. Shows the zoom level on the display and stays out of exported PNGs. | `--indicator` |
| `live` | Automatic when omitted | `#true` requires live capture. `#false` forces a single frozen snapshot. | `--overlay-hidden` or `--frozen` |

For example, this opens a 2× snapshot with the zoom level in the top-right corner.

```kdl
zoom 2
indicator "top-right"
live #false
```

`--start-paused` is a CLI-only option. It requires live capture, holds the first frame, and lets `wayloupe freeze` resume capture.

The lens resamples only its visible area. Fullscreen uses Wayland viewporter when available so the compositor scales a small cropped buffer. PNG export applies the same crop with bilinear scaling on this path. Capture uses shared memory, so it still involves a GPU-to-CPU readback on GPU-backed compositors.

# Using Wayloupe

## Build and run

The repository pins Rust 1.100.1 and uses edition 2024.

```sh
cargo install --locked --path crates/wayloupe
wayloupe start --indicator top-right
```

With no configuration or live flag, Wayloupe captures the first advertised output once and opens the frozen lens. This works with Niri 26.04. The whole output stays visually frozen while you move the pointer to explore it in lens or fullscreen mode. The snapshot takes pointer input on that output while you inspect it. Right-click, use `wayloupe stop` from another terminal, or press Ctrl+C in the starting terminal to dismiss it.

### Make live capture the default in Niri

Run a Niri build with output and cursor support for `ext-image-copy-capture-v1` and layer hiding for direct screen capture. The Niri 26.04 release supports Wayloupe snapshots and rejects the hide rule below. An upstream build can still report `26.04` in its version string, so check the revision and validate the rule. The integration suite uses revision `531038d81871ab68c5d279156333ff52bee4df4b`.

Add this to your Niri `rules.kdl` if your main config includes it, or directly to `config.kdl`. The `kind="hide"` property lets Wayloupe capture the desktop behind its own overlay. The plain `block-out-from "screen-capture"` rule paints the overlay area black in the captured frame.

```kdl
layer-rule {
    match namespace="^wayloupe$"
    block-out-from "screen-capture" kind="hide"
}
```

Validate with the same compatible Niri binary you’ll run for the desktop session. If validation rejects `kind`, keep using snapshot mode until you switch builds.

```sh
niri validate -c "${XDG_CONFIG_HOME:-$HOME/.config}/niri/config.kdl"
```

Then put the following in `$XDG_CONFIG_HOME/wayloupe/config.kdl` or `~/.config/wayloupe/config.kdl` when `XDG_CONFIG_HOME` is unset.

```kdl
live #true
mode "lens"
zoom 1.25
zoom-step 0.5
lens-size 384
lens-shape "round"
indicator "top-right"
```

Once the compatible compositor and hide rule are active, `live #true` makes the existing launch shortcuts and plain `wayloupe start` start live. Meta+Ctrl+right-click then pauses or resumes capture in the same session. Use `--frozen` when you want a one-shot snapshot or `--start-paused` when you want to hold the first live frame and resume later.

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
Mod+Ctrl+F12 hotkey-overlay-title="Fullscreen magnifier" {
    spawn-sh "~/.local/bin/wayloupe mode fullscreen 2>/dev/null || exec ~/.local/bin/wayloupe start --mode fullscreen";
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

Wayloupe looks for `$XDG_CONFIG_HOME/wayloupe/config.kdl`, or `~/.config/wayloupe/config.kdl` if `XDG_CONFIG_HOME` is unset. Use `start --config PATH` to select a file or `start --no-config` to use defaults and explicit flags. Startup flags override values in the file.

```kdl
mode "lens"
zoom 2
zoom-step 0.5
lens-size 384
lens-shape "round"
indicator "top-right"
live #false
```

`--lens-size` and `--lens-shape` override the corresponding KDL settings at startup.

The indicator defaults to `off`. Choose `top-left`, `top-right`, `bottom-left`, or `bottom-right` in the file or with `--indicator`. It shows the current zoom and stays out of exported PNGs. Set `live #true` once the Niri hide rule is in place, or start with `--overlay-hidden` for a single live session. Use `--frozen` to override a live setting.

The lens resamples only its visible area. Fullscreen uses Wayland viewporter when available so the compositor scales a small cropped buffer. PNG export applies the same crop with bilinear scaling on this path. Capture uses shared memory, so it still involves a GPU-to-CPU readback on GPU-backed compositors.

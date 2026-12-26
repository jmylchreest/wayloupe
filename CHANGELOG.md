# Changelog

## Unreleased

## 0.1.3

### Changed

- The `wayloupe` AUR package now builds from the tagged source. Choose `wayloupe-bin` for the prebuilt binary or `wayloupe-git` to track the main branch.
- Refresh the Rust dependencies for system calls, tracing and PNG compression.

## 0.1.2

### Fixed

- Preserve the magnifier lens shape and zoom as it crosses a screen edge.
- Both AUR packages now explicitly conflict with each other.

## 0.1.1

### Added

- MIT license for Wayloupe.
- Signed release commands and automated AUR publication with a dry-run option.
- Arch Linux package recipes for the x86-64 release binary and upstream git builds.
- Switch between lens and fullscreen with `wayloupe mode toggle`.

### Changed

- Select live capture when the running compositor supports it and fall back to a frozen snapshot. Explicit capture settings take precedence.

## 0.1.0

### Added

- Animated live lens and fullscreen inspection modes for Niri.
- Freeze, one-shot capture for Niri 26.04, and PNG export.
- Isolated Niri integration tests and rendering geometry tests.
- Optional KDL settings with CLI overrides and a configurable corner zoom indicator.
- Relative zoom controls with a 0.5× default step and a reset command that closes the magnifier.
- Pointer navigation within a frozen snapshot and right-click dismissal of one-shot inspection.
- Start a live session paused and resume with the same freeze toggle.
- Toggle a spotlight around the magnifier lens or fullscreen pointer.
- Resize the lens and switch between round, square, horizontal, and vertical shapes.
- Freeze the full visible output during lens inspection and feather the spotlight at the lens outline.
- Preserve magnification and keep the lens visible when changing its diameter.
- Keep the lens and spotlight centered on the pointer when they cross an output edge.
- Reduce release binary size and avoid distance calculations outside the spotlight feather.

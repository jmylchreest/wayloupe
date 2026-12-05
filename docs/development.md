# Testing and recording Wayloupe

## Test

```sh
cargo test --locked
cargo test --locked --test niri frozen_capture -- --ignored
WAYLOUPE_TEST_NIRI=/path/to/niri cargo test --locked --test niri -- --ignored
```

The compositor tests require Xvfb, XTEST, and an EGL software renderer such as Mesa llvmpipe. Each test starts its own X server, Niri process, and private Wayland socket. The fixture exercises the magnifier binary's CLI, checks rendered PNG pixels, updates the desktop while capture is frozen or live, and uses XTEST to move the pointer and click through the lens into a real Wayland surface.

Use Niri 26.04 for the frozen test or a compatible upstream Niri build for both tests. The live test targets upstream revision `531038d81871ab68c5d279156333ff52bee4df4b`, which can be built with `cargo build --locked --no-default-features` from the Niri checkout. The nested backend exposes one output. Rotation and edge clamping have unit coverage, while physical multi-output handoff and hotplug require a multi-output test session.

## Record demo media

The **Demo media** GitHub Actions workflow runs on demand and uploads cropped PNGs.
Enable its **video** input to also get a 1280×800 H.264 MP4. Download the
`wayloupe-demo` artifact from the completed run. For an inline GitHub player,
upload the MP4 as a video attachment and use GitHub's generated media URL.

Run the same recorder locally in Docker:

```sh
docker build -f scripts/demo/Dockerfile -t wayloupe-demo .
mkdir -p demo-output
docker run --rm --network=none --shm-size=256m --user "$(id -u):$(id -g)" \
  -v "$PWD/demo-output:/output" wayloupe-demo --video
```

With rootless Podman, add `--userns=keep-id` to the run command so the container
can write to the bind-mounted output directory.

With `--video`, each 960×600 PNG is a still from the captioned MP4 at the
timestamp listed in `chapters.md`. Omit `--video` for captioned crops captured
directly from the desktop. Both modes show the lens, spotlight, frozen timer,
and resumed timer.
The browser opens a bundled clock page without external assets.
The container disables Chromium's own sandbox and runs the demo as a non-root
user in a container with networking disabled.

For a native run, build Wayloupe with `cargo build --locked --release` and
install a live-compatible Niri, Xvfb, xauth, Python 3, kitty, Chromium, and
FFmpeg with libx264 and libass. Run `scripts/record-demo.sh --video`. Set
`WAYLOUPE_DEMO_NIRI`, `WAYLOUPE_DEMO_BIN`, or `WAYLOUPE_DEMO_BROWSER` to
select different binaries. The script starts a private desktop and accepts
`--output DIRECTORY`.

The shared nested desktop and FFmpeg helpers live in `scripts/demo/desktop.sh`.
The Wayloupe-specific application launches and feature sequence live in
`scripts/record-demo.sh`.

## Release Wayloupe

With `just`, `cargo-release`, and Git signing configured, preview the next
patch with `just release-patch`. From a clean `main`, run
`just release-patch push` to bump the crate version, check formatting, lint and
test, then create and push the signed release commit and tag. Use
`release-minor`, `release-major`, or `just release 1.2.3` for other stable
versions. The same `push` argument applies to each.

The **Binary release** workflow builds the tagged code and publishes the Linux
x86-64 archive with its SHA-256 checksum on GitHub Releases. **Publish AUR**
then verifies those assets, renders the two package recipes, generates
`.SRCINFO`, and pushes changed files to each package’s AUR Git repository.
Configure the GitHub Actions secret `AUR_KEY` with an SSH private key for
the AUR maintainer account. Set `AUR_USERNAME` and `AUR_EMAIL` to choose the
public Git commit author. The publisher uses the pinned Arch SSH host key.

### Validate or retry AUR publication

Run **Publish AUR** on `main` for an existing stable release. It defaults to a
dry run. For example, to validate the first release:

```sh
gh workflow run aur.yml --ref main -f tag=v0.1.0 -F dry_run=true
```

For a live retry, set `dry_run=false`. Set `package=wayloupe` or
`package=wayloupe-git` to retry one package. Publishing the git recipe
requires the latest stable release. Each push verifies the remote commit
and preserves existing AUR history.

The publisher reads the packaging and license from the release tag. For
`v0.1.0`, which predates both files, dispatch from `main` to supply them.
The checksum is taken from the verified archive at publication time. The
git package calculates its version when built.

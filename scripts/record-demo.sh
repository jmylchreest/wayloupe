#!/usr/bin/env bash
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
niri=${WAYLOUPE_DEMO_NIRI:-niri}
wayloupe=${WAYLOUPE_DEMO_BIN:-"$root/target/release/wayloupe"}
browser=${WAYLOUPE_DEMO_BROWSER:-chromium}
output="$root/demo-output"
video=false
while (($#)); do
    case "$1" in
        --video) video=true; shift ;;
        --output) output=${2:?missing output directory}; shift 2 ;;
        --help) echo "Usage: $0 [--video] [--output DIRECTORY]"; exit ;;
        *) echo "Unknown argument: $1" >&2; exit 2 ;;
    esac
done
for command in "$niri" "$wayloupe" "$browser" kitty Xvfb xauth python3 ffmpeg ffprobe; do
    command -v "$command" >/dev/null || { echo "Missing command: $command" >&2; exit 1; }
done
source "$root/scripts/demo/desktop.sh"

config="$root/scripts/demo/niri.kdl"
"$niri" validate -c "$config"
mkdir -p -- "$output"
output=$(cd -- "$output" && pwd)
start_desktop "$config"
# Keep the browser off the developer's profile and session. The page has no external requests.
cp "$root/scripts/demo/clock.html" "$session/clock.html"
# Captions are composited after capture, so they can change while the desktop is frozen.
ass_time() {
    local now=${EPOCHREALTIME/./} ticks
    ticks=$(( (10#$now - 10#$recording_start) / 10000 ))
    printf '%d:%02d:%02d.%02d' "$((ticks / 360000))" "$((ticks / 6000 % 60))" \
        "$((ticks / 100 % 60))" "$((ticks % 100))"
}

write_cues() {
    local start=$1 end=$2
    if [[ -n ${caption_text:-} ]]; then
        printf 'Dialogue: 0,%s,%s,Caption,,0,0,0,,%s\n' "$start" "$end" "$caption_text"
    fi
    if [[ -n ${shortcut_text:-} ]]; then
        printf 'Dialogue: 0,%s,%s,Shortcut,,0,0,0,,%s\n' "$start" "$end" "$shortcut_text"
    fi
}

caption() {
    if $video; then
        local now
        now=$(ass_time)
        write_cues "${caption_start:-$now}" "$now" >> "$session/captions.ass"
        caption_start=$now
    fi
    caption_text=$1
    shortcut_text=${2:-}
}

# Capture the current chapter and log the corresponding point in the video.
chapter_frame() {
    local filename=$1
    shift
    if $video; then
        local timestamp
        timestamp=$(ass_time)
        frames+=("$filename")
        frame_times+=("$timestamp")
        printf '| %s | %s | [%s](%s) |\n' "$caption_start" "$timestamp" "$filename" "$filename" >> "$output/chapters.md"
        sleep 0.2
        return
    fi
    capture_crop "$session/chapter.png" "$@"
    (
        cd "$session"
        cat "$root/scripts/demo/captions.ass" > chapter.ass
        write_cues 0:00:00.00 0:00:01.00 >> chapter.ass
        ffmpeg -hide_banner -loglevel error -y -i chapter.png -vf ass=chapter.ass \
            -frames:v 1 -threads 1 -update 1 "$output/$filename"
    )
}

if $video; then
    frames=()
    frame_times=()
    cp "$root/scripts/demo/captions.ass" "$session/captions.ass"
    printf '| Chapter starts | Screenshot time | Screenshot |\n|---|---|---|\n' > "$output/chapters.md"
    start_recording
fi
caption 'Wayloupe | A screen magnifier for Niri'
sleep 1
kitty --config NONE -o background='#152230' -o foreground='#dce9ef' -o font_size=17 \
    --title 'Wayloupe demo terminal' sh -c 'printf "\n  Wayloupe\n\n  Lens and fullscreen magnification for Wayland\n  Zoom, resize, change shape, or hold a frame.\n"; exec sleep 300' \
    >"$session/terminal.log" 2>&1 &
clients+=("$!")
window_present() { "$niri" msg windows | grep -F -- "$1" >/dev/null; }
wait_for window_present 'Wayloupe demo terminal'
sleep 1
chapter_frame "01-terminal.png" 16 16

browser_flags=()
if [[ ${WAYLOUPE_DEMO_CONTAINER:-0} == 1 ]]; then browser_flags+=(--no-sandbox); fi
"$browser" --ozone-platform=wayland --user-data-dir="$session/browser" \
    --no-first-run --no-default-browser-check --disable-background-networking \
    "${browser_flags[@]}" --app="file://$session/clock.html" >"$session/browser.log" 2>&1 &
clients+=("$!")
wait_for window_present 'Wayloupe demo clock'
"$niri" msg action maximize-column
sleep 1
move_pointer 520 355
"$wayloupe" start --no-config --overlay-hidden --zoom 1.5 --indicator top-right \
    >"$session/wayloupe.log" 2>&1 &
clients+=("$!")
wait_for "$wayloupe" spotlight off
caption 'The lens follows the pointer across the live desktop' 'Meta + Ctrl + wheel up to open'
for ((step=0; step<=30; step++)); do
    move_pointer "$((520 + 7 * step))" "$((355 + 2 * step))"
    sleep 0.045
done
for ((step=0; step<=20; step++)); do
    move_pointer "$((730 - 5 * step))" "$((415 - step))"
    sleep 0.045
done
sleep 1
chapter_frame "02-lens.png"
caption 'Zoom in to bring small details into focus' 'Meta + Ctrl + wheel up'
for step in 1 2 3; do
    "$wayloupe" zoom in
    sleep 0.2
done
sleep 1
chapter_frame "03-zoom-in.png"
caption 'Zoom back out for context' 'Meta + Ctrl + wheel down'
"$wayloupe" zoom out
sleep 0.2
"$wayloupe" zoom out
sleep 1
chapter_frame "04-zoom-out.png"
caption 'Resize the lens independently of zoom' 'Meta + Ctrl + Alt + wheel'
"$wayloupe" lens size in 128
sleep 1
chapter_frame "05-larger-lens.png"
caption 'Switch to a wider lens for a line of text' 'wayloupe lens shape horizontal'
"$wayloupe" lens shape horizontal
sleep 1
chapter_frame "06-rectangular-lens.png"
caption 'Spotlight dims the desktop around the lens' 'Meta + Ctrl + left-click'
"$wayloupe" spotlight on
sleep 1
chapter_frame "07-spotlight.png"
"$wayloupe" lens size set 560
"$wayloupe" zoom set 1.5
move_pointer 630 400
sleep 0.4
caption 'Freeze holds the whole output. Watch the timer stop.' 'Meta + Ctrl + right-click'
"$wayloupe" freeze
sleep 1
chapter_frame "08-frozen.png"
sleep 3
caption 'Resume live capture. The clock catches up.' 'Meta + Ctrl + right-click'
"$wayloupe" freeze
sleep 1
chapter_frame "09-resumed.png"
"$wayloupe" spotlight off
caption 'Magnify the whole output' 'Meta + Ctrl + F12'
"$wayloupe" mode fullscreen
sleep 1
chapter_frame "10-fullscreen.png"
caption 'Close the magnifier and return to the desktop' 'Meta + Ctrl + Backspace'
"$wayloupe" stop
sleep 1
chapter_frame "11-desktop.png"
sleep 1
if $video; then
    caption ''
    finish_recording "$output/wayloupe-demo.mp4" captions.ass
    for index in "${!frames[@]}"; do
        ffmpeg -hide_banner -loglevel error -y -ss "${frame_times[index]}" \
            -i "$output/wayloupe-demo.mp4" -vf scale=960:600:flags=lanczos \
            -frames:v 1 -threads 1 -update 1 "$output/${frames[index]}"
    done
fi
printf 'Demo media saved to %s\n' "$output"

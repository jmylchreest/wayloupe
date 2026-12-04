# Shared nested-desktop capture helpers. Source from a Bash script.
cleanup_desktop() {
    local status=$?
    if [[ -n ${recorder:-} ]]; then kill -INT "$recorder" 2>/dev/null || true; wait "$recorder" || true; fi
    if (( status != 0 )); then tail -n 30 "$session"/*.log >&2 || true; fi
    for pid in "${clients[@]}" "${compositor:-}" "${xserver:-}"; do
        [[ -z $pid ]] || kill "$pid" 2>/dev/null || true
    done
    wait
    rm -rf -- "$session"
    return "$status"
}

wait_for() {
    local attempt
    for ((attempt=0; attempt<150; attempt++)); do
        if "$@" 2>/dev/null; then return; fi
        sleep 0.1
    done
    printf 'Timed out waiting for %s\n' "$*" >&2
    return 1
}

start_desktop() {
    local config=$1 cookie
    session=$(mktemp -d)
    clients=()
    trap cleanup_desktop EXIT
    trap 'exit 130' INT
    trap 'exit 143' TERM
    unset WAYLAND_DISPLAY WAYLAND_SOCKET NIRI_SOCKET NIRI_CONFIG DBUS_SESSION_BUS_ADDRESS
    export XDG_RUNTIME_DIR="$session" XDG_CONFIG_HOME="$session/config"
    export XDG_CACHE_HOME="$session/cache" XDG_DATA_HOME="$session/data"
    export XAUTHORITY="$session/Xauthority" WINIT_UNIX_BACKEND=x11 LIBGL_ALWAYS_SOFTWARE=1
    cookie=$(python3 -c 'import secrets; print(secrets.token_hex(16))')
    touch "$XAUTHORITY"
    xauth add :0 . "$cookie"
    Xvfb -displayfd 3 -auth "$XAUTHORITY" -nolisten tcp -screen 0 1280x800x24 \
        3>"$session/display" >"$session/xvfb.log" 2>&1 &
    xserver=$!
    wait_for test -s "$session/display"
    export DISPLAY=":$(cat "$session/display")"
    xauth add "$DISPLAY" . "$cookie"
    "$niri" --config "$config" >"$session/niri.log" 2>&1 &
    compositor=$!
    wait_for test -S "$session/wayland-1"
    export WAYLAND_DISPLAY=wayland-1
    wait_for find_socket
    export NIRI_SOCKET
}

find_socket() {
    local socket
    for socket in "$session"/niri.wayland-1.*.sock; do
        if [[ -S $socket ]]; then NIRI_SOCKET=$socket; return; fi
    done
    return 1
}

move_pointer() {
    python3 - "$@" <<'PY'
import ctypes as c
import sys
x11 = c.CDLL("libX11.so.6")
x11.XOpenDisplay.restype = c.c_void_p
x11.XDefaultRootWindow.argtypes = [c.c_void_p]
x11.XDefaultRootWindow.restype = c.c_ulong
x11.XWarpPointer.argtypes = [c.c_void_p, c.c_ulong, c.c_ulong] + [c.c_int] * 2 + [c.c_uint] * 2 + [c.c_int] * 2
x11.XCloseDisplay.argtypes = [c.c_void_p]
display = x11.XOpenDisplay(None)
if not display:
    sys.exit("Cannot connect to the demo X server")
x11.XWarpPointer(display, 0, x11.XDefaultRootWindow(display), 0, 0, 0, 0, *map(int, sys.argv[1:]))
x11.XCloseDisplay(display)
PY
}

capture_crop() {
    ffmpeg -hide_banner -loglevel error -y -f x11grab -framerate 10 \
        -video_size 1280x800 -draw_mouse 0 -i "$DISPLAY" \
        -vf "crop=960:600:${2:-160}:${3:-100}" -frames:v 1 -threads 1 -update 1 "$1"
}

start_recording() {
    recording_start=${EPOCHREALTIME/./}
    ffmpeg -hide_banner -loglevel warning -nostdin -y -f x11grab -framerate 24 \
        -video_size 1280x800 -i "$DISPLAY" -an -c:v libx264 -preset fast \
        -threads 2 -crf 24 -maxrate 1500k -bufsize 3000k -pix_fmt yuv420p \
        -movflags +faststart "$session/demo.mp4" >"$session/ffmpeg.log" 2>&1 &
    recorder=$!
}

finish_recording() {
    kill -INT "$recorder"
    local status=0
    wait "$recorder" || status=$?
    recorder=
    [[ $status == 0 || $status == 255 ]]
    ffprobe -v error "$session/demo.mp4"
    if [[ -n ${2:-} ]]; then
        (cd "$session" && ffmpeg -hide_banner -loglevel error -y -i demo.mp4 \
            -vf "ass=$2" -an -c:v libx264 -preset fast -threads 2 -crf 22 \
            -pix_fmt yuv420p -movflags +faststart captioned.mp4)
        mv -f -- "$session/captioned.mp4" "$1"
    else
        mv -f -- "$session/demo.mp4" "$1"
    fi
}

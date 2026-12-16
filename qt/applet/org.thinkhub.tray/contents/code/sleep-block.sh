#!/bin/sh
# Manual block of sleep and screen locking for the ThinkHub tray applet, like Plasma's battery applet.
# The sleep block is a systemd inhibitor process, so "status" only reports it while that process runs.
# Usage: sleep-block.sh start|stop|status|allow <app> <reason> <true|false>|app-info <app>
STATE="${XDG_RUNTIME_DIR:-/tmp}/thinkhub-sleep-block.v2"
LOCK="$STATE.lock"
APP="io.github.thinkhub.ThinkHub"
REASON="The ThinkHub tray applet has enabled suppressing sleep and screen locking"

first_number() {
    grep -o '[0-9][0-9]*' | head -1
}

# Prints the sleep inhibitor's PID only when that PID is still our systemd-inhibit process.
# A PID saved long ago may have been reused by another program, so the command line is checked too.
live_pid() {
    [ -s "$STATE" ] || return 1
    pid=$(cut -d' ' -f1 "$STATE")
    case "$pid" in
        ''|*[!0-9]*) return 1 ;;
    esac
    program=$({ tr '\0' ' ' < "/proc/$pid/cmdline"; } 2>/dev/null | cut -d' ' -f1)
    [ "$(basename "$program")" = "systemd-inhibit" ] || return 1
    echo "$pid"
}

# Releases a screen-lock inhibit by its cookie. An empty cookie means there is nothing to release.
release_screen() {
    [ -n "$1" ] || return 0
    gdbus call --session --dest org.freedesktop.ScreenSaver \
        --object-path /ScreenSaver \
        --method org.freedesktop.ScreenSaver.UnInhibit "$1" >/dev/null 2>&1
}

# Waits until systemd lists the new inhibitor. Returns non-zero if the process dies or never registers.
wait_registered() {
    i=0
    while [ "$i" -lt 30 ]; do
        systemd-inhibit --list 2>/dev/null | grep -q 'ThinkHub' && return 0
        kill -0 "$1" 2>/dev/null || return 1
        sleep 0.1
        i=$((i + 1))
    done
    return 1
}

# Prints "Name<TAB>Icon" of the desktop entry that matches the inhibiting application, like Plasma does.
app_info() {
    base=$(basename "$1")
    for dir in "$HOME/.local/share/applications" /usr/local/share/applications /usr/share/applications; do
        for f in "$dir"/*.desktop; do
            [ -f "$f" ] || continue
            stem=$(basename "$f" .desktop)
            info=$(awk -v base="$base" -v who="$1" -v stem="$stem" '
                /^\[Desktop Entry\]/ { inentry = 1; next }
                /^\[/ { inentry = 0 }
                inentry && /^Name=/ && !name { name = substr($0, 6) }
                inentry && /^Icon=/ && !icon { icon = substr($0, 6) }
                inentry && /^Exec=/ && !exec { split(substr($0, 6), parts, " "); exec = parts[1]; sub(/.*\//, "", exec) }
                END { if (stem == who || exec == base || icon == base) printf "%s\t%s\n", name, icon }' "$f")
            if [ -n "$info" ]; then
                echo "$info"
                return
            fi
        done
    done
    echo ""
}

case "$1" in
    start)
        # One start or stop at a time, so two clicks cannot launch two inhibitors.
        exec 9>"$LOCK"
        flock -w 10 9 || exit 1
        live_pid >/dev/null && exit 0
        # Forget a block whose process has gone, and release the screen-lock inhibit it still holds.
        if [ -s "$STATE" ]; then
            release_screen "$(cut -d' ' -f2 "$STATE")"
            rm -f "$STATE"
        fi
        # The lock file descriptor is closed for the child so it does not keep the lock.
        systemd-inhibit --what=sleep:idle --who=ThinkHub \
            --why="$REASON" --mode=block sleep infinity >/dev/null 2>&1 9>&- &
        pid=$!
        # Only take the screen-lock inhibit once the sleep inhibitor is really registered.
        if ! wait_registered "$pid"; then
            pkill -P "$pid" 2>/dev/null
            kill "$pid" 2>/dev/null
            exit 1
        fi
        screen_cookie=$(gdbus call --session --dest org.freedesktop.ScreenSaver \
            --object-path /ScreenSaver \
            --method org.freedesktop.ScreenSaver.Inhibit "$APP" "$REASON" | first_number)
        echo "$pid $screen_cookie" > "$STATE"
        ;;
    stop)
        exec 9>"$LOCK"
        flock -w 10 9 || exit 1
        [ -s "$STATE" ] || exit 0
        screen_cookie=$(cut -d' ' -f2 "$STATE")
        if pid=$(live_pid); then
            pkill -P "$pid" 2>/dev/null
            kill "$pid" 2>/dev/null
        fi
        release_screen "$screen_cookie"
        rm -f "$STATE"
        ;;
    status)
        live_pid >/dev/null && echo on
        ;;
    allow)
        case "$4" in
            true|false) ;;
            *) echo "allow: last argument must be true or false" >&2; exit 2 ;;
        esac
        busctl --user call org.kde.Solid.PowerManagement /org/kde/Solid/PowerManagement/PolicyAgent \
            org.kde.Solid.PowerManagement.PolicyAgent SetInhibitionAllowed ssb "$2" "$3" "$4"
        ;;
    app-info)
        app_info "$2"
        ;;
esac

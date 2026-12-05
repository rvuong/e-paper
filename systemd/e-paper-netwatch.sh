#!/bin/bash
# Network watchdog of the e-paper dashboard (guide 18), run every minute as
# root by e-paper-netwatch.timer.
#
# The Pi 3B Wi-Fi firmware can crash and never come back (seen 2026-12-04:
# wlan0 removed, the panel frozen until a power cycle). When the Freebox (the
# default gateway) stays unreachable for GRACE seconds, the Pi reboots, but
# never before MIN_UPTIME seconds of uptime: a Freebox outage costs at most
# one reboot an hour. The failure start is kept in /run, cleared at boot.
#
# The NETWATCH_* variables replace the real check, clock, uptime and reboot
# in the tests (tests/netwatch.rs).

set -u

GRACE=600
MIN_UPTIME=3600

state_dir=${NETWATCH_STATE_DIR:-/run/e-paper-netwatch}
now=${NETWATCH_NOW:-$(date +%s)}
uptime=${NETWATCH_UPTIME:-$(cut -d. -f1 /proc/uptime)}
check=${NETWATCH_CHECK:-gateway_reachable}
reboot=${NETWATCH_REBOOT:-systemctl reboot}

# The default gateway answers a ping. No default route (wlan0 gone) counts
# as unreachable.
gateway_reachable() {
    local gateway
    gateway=$(ip route show default | awk '/^default/ {print $3; exit}')
    [ -n "$gateway" ] && ping -c 1 -W 3 "$gateway" > /dev/null 2>&1
}

mkdir -p "$state_dir"
since_file=$state_dir/failing-since

if $check; then
    if [ -f "$since_file" ]; then
        echo "Freebox reachable again after $((now - $(cat "$since_file"))) s"
        rm -f "$since_file"
    fi
    exit 0
fi

if [ ! -f "$since_file" ]; then
    echo "$now" > "$since_file"
fi
elapsed=$((now - $(cat "$since_file")))

if [ "$elapsed" -ge "$GRACE" ] && [ "$uptime" -ge "$MIN_UPTIME" ]; then
    echo "Freebox unreachable for $elapsed s: rebooting"
    $reboot
else
    echo "Freebox unreachable for $elapsed s (uptime $uptime s)"
fi

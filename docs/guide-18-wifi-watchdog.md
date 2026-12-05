# Guide 18: reboot the Pi when the Wi-Fi dies

Written 2026-12-05 after the incident of 2026-12-04. Implemented by Claude
at Rémy's request the same day, in TDD (6 tests), deployed and checked on
the Pi.

## Why

On 2026-12-04 at 20:57:07 the Pi 3B Wi-Fi firmware crashed:

```text
kernel: ieee80211 phy0: brcmf_fw_crashed: Firmware has halted or crashed
kernel: mmc1: card 0001 removed
kernel: mmc1: error -22 whilst initialising SDIO card
NetworkManager: device (wlan0): state change: activated -> unmanaged (reason 'removed')
```

`wlan0` disappeared and never came back. The Pi kept running, but every
cycle failed on the Freebox (`failed to lookup address information`)
before drawing: the panel showed 20:57 for 17 hours, until a power cycle.

## Behaviour

- A second timer, `e-paper-netwatch.timer`, runs a small script as root
  every minute (at :30, half a minute after the dashboard cycle).
- The script pings the default gateway (the Freebox, 192.168.1.254). No
  default route, as when `wlan0` is gone, counts as unreachable.
- Reachable: nothing happens (and nothing is logged), and a failure in
  progress is cleared.
- Unreachable: the start of the failure is kept in
  `/run/e-paper-netwatch/failing-since` (`/run` is cleared at boot).
- After **10 minutes** of failure (bound included), the Pi reboots, but
  only once it has been up for **an hour**: if the Freebox itself is down
  for hours, the Pi reboots at most once an hour instead of in a loop. A
  failure shorter than the grace does not reboot, even past the hour.
- Each failing check logs one line in the journal
  (`journalctl -u e-paper-netwatch`).

Discarded:

- Reloading the Wi-Fi driver (`brcmfmac`) before rebooting: the kernel
  failed to re-initialise the SDIO card on its own, a reload would likely
  fail the same way, and it adds a path that is hard to test.
- systemd `StartLimitAction=reboot` on `e-paper.service`: the start limit
  counts every start, not only failures; with a start a minute it would
  trigger on a healthy Pi.
- The hardware watchdog: the Pi was not hung.

## Code

| File | Content | Tests |
|---|---|---|
| `systemd/e-paper-netwatch.sh` | the check and the decision | 6 |
| `systemd/e-paper-netwatch.service` | oneshot, as root | — |
| `systemd/e-paper-netwatch.timer` | every minute at :30 | — |
| `tests/netwatch.rs` | runs the script with fakes | — |
| `Makefile` | `deploy` installs the script and both timers; `status` lists both timers | — |

The script is shell: it only needs `ip`, `ping` and `systemctl`. The tests
are cargo integration tests that run it with `bash`, so they run in CI. The
`NETWATCH_*` variables replace the check, the clock, the uptime, the state
folder and the reboot command.

## 1. Tests first (red)

Create the file `tests/netwatch.rs` with this content:

```rust
//! The network watchdog script (`systemd/e-paper-netwatch.sh`, guide 18),
//! run with fakes: the reachability check, the clock, the uptime and the
//! reboot command are replaced through environment variables.

use std::path::{Path, PathBuf};
use std::process::Command;

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/systemd/e-paper-netwatch.sh");

/// Ten minutes of failure before a reboot.
const GRACE: u64 = 600;
/// No reboot before an hour of uptime.
const MIN_UPTIME: u64 = 3600;

struct Watch {
    dir: tempfile::TempDir,
}

impl Watch {
    fn new() -> Self {
        Watch {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn state(&self) -> PathBuf {
        self.dir.path().join("state")
    }

    fn rebooted(&self) -> PathBuf {
        self.dir.path().join("rebooted")
    }

    /// Runs the script once: `reachable` decides the check, `now` and
    /// `uptime` are in seconds.
    fn run(&self, reachable: bool, now: u64, uptime: u64) {
        let status = Command::new("bash")
            .arg(SCRIPT)
            .env("NETWATCH_STATE_DIR", self.state())
            .env("NETWATCH_CHECK", if reachable { "true" } else { "false" })
            .env("NETWATCH_NOW", now.to_string())
            .env("NETWATCH_UPTIME", uptime.to_string())
            .env(
                "NETWATCH_REBOOT",
                format!("touch {}", self.rebooted().display()),
            )
            .status()
            .unwrap();
        assert!(status.success());
    }

    fn has_rebooted(&self) -> bool {
        self.rebooted().exists()
    }
}

fn failing_since(state: &Path) -> Option<String> {
    std::fs::read_to_string(state.join("failing-since"))
        .ok()
        .map(|s| s.trim().to_string())
}

#[test]
fn reachable_freebox_does_nothing() {
    let watch = Watch::new();
    watch.run(true, 10_000, 10_000);
    assert!(!watch.has_rebooted());
    assert_eq!(failing_since(&watch.state()), None);
}

#[test]
fn first_failure_is_recorded_without_reboot() {
    let watch = Watch::new();
    watch.run(false, 10_000, 10_000);
    assert!(!watch.has_rebooted());
    assert_eq!(failing_since(&watch.state()).as_deref(), Some("10000"));
}

#[test]
fn failure_shorter_than_the_grace_does_not_reboot() {
    let watch = Watch::new();
    watch.run(false, 10_000, 10_000);
    watch.run(false, 10_000 + GRACE - 1, 10_000 + GRACE - 1);
    assert!(!watch.has_rebooted());
    assert_eq!(failing_since(&watch.state()).as_deref(), Some("10000"));
}

#[test]
fn failure_for_the_grace_reboots_bound_included() {
    let watch = Watch::new();
    watch.run(false, 10_000, 10_000);
    watch.run(false, 10_000 + GRACE, 10_000 + GRACE);
    assert!(watch.has_rebooted());
}

#[test]
fn no_reboot_before_the_minimum_uptime() {
    let watch = Watch::new();
    watch.run(false, 10_000, 60);
    watch.run(false, 10_000 + GRACE, 60 + GRACE);
    assert!(!watch.has_rebooted());
    // Once the uptime is reached, the failure still counts from its start.
    watch.run(false, 10_000 + MIN_UPTIME, MIN_UPTIME);
    assert!(watch.has_rebooted());
}

#[test]
fn freebox_back_clears_the_failure() {
    let watch = Watch::new();
    watch.run(false, 10_000, 10_000);
    watch.run(true, 10_300, 10_300);
    assert_eq!(failing_since(&watch.state()), None);
    // A new failure starts a new count.
    watch.run(false, 10_400, 10_400);
    watch.run(false, 10_000 + GRACE, 10_000 + GRACE);
    assert!(!watch.has_rebooted());
}
```

What each test checks:

1. `reachable_freebox_does_nothing`: the normal case, every minute: no
   reboot, no state written.
2. `first_failure_is_recorded_without_reboot`: a single failed check (a
   lost ping) only records when the failure started.
3. `failure_shorter_than_the_grace_does_not_reboot`: 599 s of failure is
   not enough; the start is kept, not reset at each check.
4. `failure_for_the_grace_reboots_bound_included`: exactly 600 s reboots.
5. `no_reboot_before_the_minimum_uptime`: no reboot loop when the Freebox
   is down at boot; once the hour is reached, the reboot happens.
6. `freebox_back_clears_the_failure`: a short outage is forgotten; the
   next one counts from its own start.

```sh
cargo test --test netwatch
```

Expected: the 6 tests fail (the script does not exist yet).

## 2. The script (green)

Create the file `systemd/e-paper-netwatch.sh` with this content:

```bash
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
```

```sh
chmod +x systemd/e-paper-netwatch.sh
cargo test
```

Expected: everything passes. Two mutations were tried when the guide was
written, to check the tests catch them: `-gt` instead of `-ge` for the
grace (test 4 fails), the uptime condition removed (test 5 fails).

## 3. The units

Create the file `systemd/e-paper-netwatch.service` with this content:

```ini
[Unit]
Description=Household e-paper dashboard: reboot when the Freebox stays unreachable

[Service]
Type=oneshot
# Root: it reboots the Pi. See the script and guide 18.
ExecStart=/usr/local/sbin/e-paper-netwatch
TimeoutStartSec=30
```

Create the file `systemd/e-paper-netwatch.timer` with this content:

```ini
[Unit]
Description=Household e-paper dashboard: network check every minute

[Timer]
# Half a minute after the dashboard cycle, so they do not run together.
OnCalendar=*:*:30
AccuracySec=1s

[Install]
WantedBy=timers.target
```

## 4. The Makefile

Replace the `deploy` and `status` targets with:

```makefile
UNITS := systemd/e-paper.service systemd/e-paper.timer \
	systemd/e-paper-netwatch.service systemd/e-paper-netwatch.timer

deploy: build ## Build, copy the binary, the watchdog and units to the Pi, restart the timers
	scp $(BINARY) systemd/e-paper-netwatch.sh $(UNITS) $(PI):/tmp/
	ssh $(PI) 'sudo install -m 755 /tmp/e-paper /usr/local/bin/e-paper \
		&& sudo install -m 755 /tmp/e-paper-netwatch.sh /usr/local/sbin/e-paper-netwatch \
		&& sudo install -m 644 $(addprefix /tmp/,$(notdir $(UNITS))) /etc/systemd/system/ \
		&& rm /tmp/e-paper /tmp/e-paper-netwatch.sh $(addprefix /tmp/,$(notdir $(UNITS))) \
		&& sudo systemctl daemon-reload \
		&& sudo systemctl enable --now e-paper.timer e-paper-netwatch.timer'

status: ## Show the timers and the last cycle on the Pi
	@# `systemctl status` exits with 3 when the service is inactive, as it is between cycles.
	ssh $(PI) 'systemctl list-timers "e-paper*"; systemctl status e-paper.service --no-pager || true'
```

(Makefile recipes are indented with tabs.) Check without running it:

```sh
make -n deploy
```

## 5. Deploy and check

```sh
make deploy
make status
```

`make status` lists both timers. Then check, without rebooting:

1. The real check passes (no output, exit 0):

   ```sh
   ssh epaper 'sudo systemctl start e-paper-netwatch.service; systemctl status e-paper-netwatch.service --no-pager'
   ```

   Expected: `status=0/SUCCESS`, no journal line from the script.

2. The decision on the Pi, with a fake failure and a fake reboot (the real
   check and reboot replaced, state in `/tmp`):

   ```sh
   ssh epaper 'S=/tmp/netwatch-test; rm -rf $S; for t in 0 300 600; do NETWATCH_STATE_DIR=$S NETWATCH_CHECK=false NETWATCH_NOW=$((1000 + t)) NETWATCH_REBOOT="echo REBOOT" /usr/local/sbin/e-paper-netwatch; done; rm -rf $S'
   ```

   Expected: `unreachable for 0 s`, `unreachable for 300 s`, then
   `unreachable for 600 s: rebooting` and `REBOOT` (the Pi has been up
   for more than an hour; otherwise the last line says the uptime and no
   `REBOOT`).

3. After a few minutes, `journalctl -u e-paper-netwatch` only shows the
   systemd start and finish lines: the Freebox answers.

A real end-to-end test (Wi-Fi off for 10 minutes, `sudo nmcli radio wifi
off`) is possible, but it cuts SSH: only with a keyboard and screen on the
Pi, or by waiting for the reboot to bring the Wi-Fi back.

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

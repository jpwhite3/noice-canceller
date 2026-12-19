//! Lightweight OS power-source detection for automatic Low Power Mode on battery.

use std::time::{Duration, Instant};

/// How often to re-check AC vs battery status.
pub const POWER_POLL_INTERVAL: Duration = Duration::from_secs(20);

/// Parses `pmset -g batt` output and returns `true` when running on battery power.
pub fn parse_pmset_on_battery(output: &str) -> bool {
    output.contains("Battery Power")
}

#[cfg(target_os = "macos")]
fn query_on_battery() -> bool {
    std::process::Command::new("pmset")
        .args(["-g", "batt"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .is_some_and(|s| parse_pmset_on_battery(&s))
}

#[cfg(not(target_os = "macos"))]
fn query_on_battery() -> bool {
    false
}

/// Polls AC vs battery state infrequently so the check itself adds negligible overhead.
pub struct PowerMonitor {
    on_battery: bool,
    last_checked: Instant,
}

impl Default for PowerMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl PowerMonitor {
    /// Creates a monitor initialized with the current OS power source.
    pub fn new() -> Self {
        Self {
            on_battery: query_on_battery(),
            last_checked: Instant::now(),
        }
    }

    /// Creates a monitor with a fixed initial state (useful for deterministic tests).
    #[cfg(test)]
    pub fn fixed(on_battery: bool) -> Self {
        Self {
            on_battery,
            last_checked: Instant::now(),
        }
    }

    /// Returns whether the machine is currently running on battery power.
    pub fn on_battery(&self) -> bool {
        self.on_battery
    }

    /// Re-checks the power source when [`POWER_POLL_INTERVAL`] has elapsed.
    ///
    /// Returns `true` if the AC/battery state changed.
    pub fn poll_if_due(&mut self, now: Instant) -> bool {
        if now.saturating_duration_since(self.last_checked) < POWER_POLL_INTERVAL {
            return false;
        }
        self.last_checked = now;
        let next = query_on_battery();
        let changed = next != self.on_battery;
        self.on_battery = next;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_pmset_detects_ac_and_battery() {
        let ac = "Now drawing from 'AC Power'\n -InternalBattery-0 (id=1)\t100%; charged; 0:00 remaining present: true\n";
        let batt = "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=1)\t78%; discharging; 4:12 remaining present: true\n";

        assert!(!parse_pmset_on_battery(ac));
        assert!(parse_pmset_on_battery(batt));
        assert!(!parse_pmset_on_battery(""));
    }
}

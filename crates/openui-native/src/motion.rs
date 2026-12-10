//! The motion tokens: every spring in openui-native and the overlay comes from
//! here. All are critically damped (bounce 0): Max ruled overshoot out.

use weaver_motion::SpringConfig;

/// Layout moves, reveals and fades.
pub fn ui() -> SpringConfig {
    SpringConfig::from_duration_bounce(0.3, 0.0).expect("constant spring is valid")
}

/// Progress: count-up numbers, chart and anchor growth.
pub fn progress() -> SpringConfig {
    SpringConfig::from_duration_bounce(0.75, 0.0).expect("constant spring is valid")
}

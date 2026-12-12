//! Moving the card (and the ball) with the mouse, and remembering where the
//! card was put. Pure geometry plus a tiny `key=value` state file.

use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How far the pointer must travel before a press becomes a drag, so a
/// shaky click is still a click.
pub const THRESHOLD: f64 = 4.0;
/// Two clicks this close in time (and [`THRESHOLD`] in space) are a double-click.
pub const DOUBLE_CLICK: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Card,
    Ball,
    /// A pinned widget, by id.
    Pin(u64),
}

/// A press that may become a drag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drag {
    pub target: Target,
    grab: (f64, f64),
    origin: (f64, f64),
    moved: bool,
}

impl Drag {
    /// Pressed at `pointer` on something whose top-left is `origin`.
    pub fn start(target: Target, pointer: (f64, f64), origin: (f64, f64)) -> Drag {
        Drag { target, grab: pointer, origin, moved: false }
    }

    /// The pointer moved: the new top-left once past the threshold, kept on
    /// a `screen` for something `size` big.
    pub fn to(&mut self, pointer: (f64, f64), size: (f64, f64), screen: (f64, f64)) -> Option<(f64, f64)> {
        let (dx, dy) = (pointer.0 - self.grab.0, pointer.1 - self.grab.1);
        self.moved |= dx.hypot(dy) >= THRESHOLD;
        self.moved.then(|| clamp((self.origin.0 + dx, self.origin.1 + dy), size, screen))
    }

    /// It became a drag (so the release is not a click).
    pub fn moved(&self) -> bool {
        self.moved
    }
}

/// Keep something `size` big wholly on a `screen` (pinned to the top-left
/// when it is bigger than the screen).
pub fn clamp(pos: (f64, f64), size: (f64, f64), screen: (f64, f64)) -> (f64, f64) {
    let fit = |p: f64, s: f64, max: f64| p.min(max - s).max(0.0).round();
    (fit(pos.0, size.0, screen.0), fit(pos.1, size.1, screen.1))
}

/// A press is the second of a double-click.
pub fn double_click(prev: Option<(Instant, (f64, f64))>, now: Instant, at: (f64, f64)) -> bool {
    prev.is_some_and(|(t, p)| now.duration_since(t) <= DOUBLE_CLICK && (at.0 - p.0).hypot(at.1 - p.1) < THRESHOLD)
}

/// `$XDG_CONFIG_HOME/weaver-overlay/state` (default `~/.config`).
pub fn state_path() -> Option<PathBuf> {
    crate::permissions::config_dir().map(|d| d.join("state"))
}

/// The card's saved top-left, from the state file's text.
pub fn parse_state(text: &str) -> Option<(f64, f64)> {
    let get = |key: &str| {
        text.lines()
            .filter_map(|l| l.split_once('='))
            .find(|(k, _)| k.trim() == key)
            .and_then(|(_, v)| v.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite())
    };
    Some((get("card_x")?, get("card_y")?))
}

pub fn format_state(pos: (f64, f64)) -> String {
    format!("card_x={}\ncard_y={}\n", pos.0.round(), pos.1.round())
}

/// The saved card position, if any. A missing or unreadable file means centred.
pub fn load() -> Option<(f64, f64)> {
    parse_state(&std::fs::read_to_string(state_path()?).ok()?)
}

/// Remember where the user put the card (`None`: centred again).
pub fn save(pos: Option<(f64, f64)>) -> Result<(), String> {
    let path = state_path().ok_or("no $XDG_CONFIG_HOME or $HOME to keep the card's position in")?;
    match pos {
        Some(p) => {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            }
            std::fs::write(&path, format_state(p)).map_err(|e| format!("{}: {e}", path.display()))
        }
        None => match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {e}", path.display())),
            _ => Ok(()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (f64, f64) = (1280.0, 800.0);
    const CARD: (f64, f64) = (440.0, 200.0);

    #[test]
    fn small_moves_stay_a_click() {
        let mut d = Drag::start(Target::Card, (100.0, 100.0), (50.0, 60.0));
        assert_eq!(d.to((102.0, 102.0), CARD, SCREEN), None);
        assert!(!d.moved());
        assert_eq!(d.to((110.0, 90.0), CARD, SCREEN), Some((60.0, 50.0)));
        assert!(d.moved());
        assert_eq!(d.to((101.0, 101.0), CARD, SCREEN), Some((51.0, 61.0)), "once dragging, every move counts");
    }

    #[test]
    fn the_card_stays_on_screen() {
        let mut d = Drag::start(Target::Card, (500.0, 300.0), (400.0, 250.0));
        assert_eq!(d.to((2000.0, 2000.0), CARD, SCREEN), Some((840.0, 600.0)));
        assert_eq!(d.to((-900.0, -900.0), CARD, SCREEN), Some((0.0, 0.0)));
        assert_eq!(clamp((10.0, 10.0), (2000.0, 900.0), SCREEN), (0.0, 0.0), "too big: top-left");
    }

    #[test]
    fn double_clicks_are_quick_and_still() {
        let t = Instant::now();
        assert!(double_click(Some((t, (10.0, 10.0))), t + Duration::from_millis(200), (11.0, 11.0)));
        assert!(!double_click(Some((t, (10.0, 10.0))), t + Duration::from_millis(600), (10.0, 10.0)));
        assert!(!double_click(Some((t, (10.0, 10.0))), t, (30.0, 10.0)));
        assert!(!double_click(None, t, (10.0, 10.0)));
    }

    #[test]
    fn state_round_trips_and_ignores_junk() {
        assert_eq!(parse_state(&format_state((120.4, 33.0))), Some((120.0, 33.0)));
        assert_eq!(parse_state("# note\ncard_y = 5\nother=1\ncard_x=7\n"), Some((7.0, 5.0)));
        assert_eq!(parse_state("card_x=NaN\ncard_y=1"), None);
        assert_eq!(parse_state(""), None);
    }
}

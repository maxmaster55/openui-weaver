//! Who has the keyboard while the overlay is up. Pure: the daemon feeds it
//! what the user did and asks it which [`Keyboard`] the backend gets.
//!
//! Rules:
//! - The hotkey (or `weaver-overlay ask`) engages the card: it gets what the
//!   state machine asks for (the prompt and replies take the keyboard).
//! - A click outside the card (or the desktop moving focus away) leaves it on
//!   screen, dimmed, with no keyboard at all: not even Escape.
//! - A click on the card takes the keyboard back, even for a busy card, so
//!   Escape can stop the agent.
//! - Nothing the agent does (a reply, a permission card) changes focus: a
//!   card that arrives while the user works elsewhere waits for a click.

use crate::machine::Keyboard;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    /// Opened by the user; the state machine decides.
    Engaged,
    /// The user clicked the card: it holds the keyboard.
    Clicked,
    /// The user is working elsewhere.
    Away,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusEvent {
    Hotkey,
    CardClicked,
    /// A click outside the card, or the desktop focused another window.
    Elsewhere,
}

impl Focus {
    pub fn on(self, event: FocusEvent) -> Focus {
        match event {
            FocusEvent::Hotkey => Focus::Engaged,
            FocusEvent::CardClicked => Focus::Clicked,
            FocusEvent::Elsewhere => Focus::Away,
        }
    }

    /// The keyboard the backend gets when the state machine wants `wanted`.
    pub fn keyboard(self, wanted: Keyboard) -> Keyboard {
        match (self, wanted) {
            (_, Keyboard::Passive) | (Focus::Away, _) => Keyboard::Passive,
            (Focus::Clicked, _) => Keyboard::Exclusive,
            (Focus::Engaged, w) => w,
        }
    }

    /// The card stays visible but steps back while the user works elsewhere.
    pub fn dimmed(self) -> bool {
        self == Focus::Away
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use FocusEvent::*;
    use Keyboard::*;

    #[test]
    fn the_hotkey_gives_the_prompt_the_keyboard() {
        let f = Focus::Away.on(Hotkey);
        assert_eq!(f.keyboard(Exclusive), Exclusive);
        assert!(!f.dimmed());
    }

    #[test]
    fn a_click_outside_releases_everything_and_dims() {
        let f = Focus::Engaged.on(Elsewhere);
        for wanted in [Exclusive, OnDemand, Passive] {
            assert_eq!(f.keyboard(wanted), Passive, "{wanted:?}");
        }
        assert!(f.dimmed());
    }

    #[test]
    fn a_permission_card_while_away_waits_for_a_click() {
        let f = Focus::Engaged.on(Elsewhere);
        assert_eq!(f.keyboard(Exclusive), Passive, "the permit card does not steal the keyboard");
        let f = f.on(CardClicked);
        assert_eq!(f.keyboard(Exclusive), Exclusive);
        assert!(!f.dimmed());
    }

    #[test]
    fn clicking_a_busy_card_takes_the_keyboard_so_escape_works() {
        assert_eq!(Focus::Engaged.keyboard(OnDemand), OnDemand);
        assert_eq!(Focus::Away.on(CardClicked).keyboard(OnDemand), Exclusive);
    }

    #[test]
    fn the_ball_never_takes_keys() {
        assert_eq!(Focus::Clicked.keyboard(Passive), Passive);
    }
}

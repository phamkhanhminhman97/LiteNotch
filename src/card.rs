//! The card that drops out of the closed notch: two lines about what happened, and one thing to do.

use agent_sessions::AgentKind;
use objc2_foundation::{NSPoint, NSRect};

use crate::agents;
use crate::app::app;
use crate::draw::{Rgba, Text, Weight, draw_symbol, fill_circle, fill_rrect, rect};

pub const CARD_H: f64 = 54.0;
const MIN_W: f64 = 300.0;
const MAX_W: f64 = 460.0;
const TEXT_X: f64 = 54.0;
const PAD: f64 = 14.0;
const BUTTON_H: f64 = 26.0;
const TITLE: Text = Text::new(13.0, Rgba::WHITE).weight(Weight::Semibold);
const DETAIL: Text = Text::new(11.5, Rgba::white(0.6)).tabular();
const BUTTON: Text = Text::new(11.5, Rgba::WHITE).weight(Weight::Semibold);

#[derive(Clone, PartialEq, Debug)]
pub struct Card {
    pub title: String,
    pub detail: String,
    pub button: Option<(&'static str, Act)>,
}

/// What the button of a card does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    /// Brings the app that runs this kind of agent to the front.
    ShowAgent(AgentKind),
    StartFocus,
    SkipBreak,
}

impl Act {
    pub fn run(self) {
        match self {
            Act::ShowAgent(kind) => {
                agents::show_app(kind);
            }
            Act::StartFocus => app().focus.start(),
            Act::SkipBreak => app().focus.skip_break(),
        }
    }
}

impl Card {
    pub fn new(title: impl Into<String>, detail: impl Into<String>) -> Card {
        Card {
            title: title.into(),
            detail: detail.into(),
            button: None,
        }
    }

    pub fn button(self, label: &'static str, act: Act) -> Card {
        Card {
            button: Some((label, act)),
            ..self
        }
    }

    fn button_w(&self) -> f64 {
        self.button
            .map_or(0.0, |(label, _)| BUTTON.width(label) + 28.0)
    }

    pub fn width(&self) -> f64 {
        let text = TITLE.width(&self.title).max(DETAIL.width(&self.detail));
        let gap = if self.button.is_some() { 14.0 } else { 0.0 };
        (TEXT_X + text + gap + self.button_w() + PAD).clamp(MIN_W, MAX_W)
    }

    /// Where the button is on a card with this frame.
    pub fn button_rect(&self, frame: NSRect) -> Option<NSRect> {
        self.button?;
        let w = self.button_w();
        Some(rect(
            frame.origin.x + frame.size.width - PAD - w,
            frame.origin.y + (CARD_H - BUTTON_H) / 2.0 - 2.0,
            w,
            BUTTON_H,
        ))
    }

    pub fn draw(&self, icon: &str, tint: Rgba, frame: NSRect) {
        let (x, middle) = (frame.origin.x, frame.origin.y + CARD_H / 2.0 - 2.0);
        let faint = Rgba(tint.0, tint.1, tint.2, 0.2);
        let circle = rect(x + PAD, middle - 15.0, 30.0, 30.0);
        fill_circle(NSPoint::new(x + PAD + 15.0, middle), 15.0, faint);
        draw_symbol(icon, 13.0, tint, circle);

        let button = self.button_rect(frame);
        let right = button.map_or(frame.origin.x + frame.size.width - PAD, |r| {
            r.origin.x - 10.0
        });
        let text_w = right - x - TEXT_X;
        TITLE.draw(&self.title, rect(x + TEXT_X, middle - 17.0, text_w, 17.0));
        DETAIL.draw(&self.detail, rect(x + TEXT_X, middle + 1.0, text_w, 16.0));

        if let (Some(r), Some((label, _))) = (button, self.button) {
            fill_rrect(r, BUTTON_H / 2.0, faint);
            let label_rect = rect(r.origin.x, r.origin.y + 5.5, r.size.width, 16.0);
            Text {
                color: tint,
                ..BUTTON.center()
            }
            .draw(label, label_rect);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_button_on_the_card() {
        let long = "a very long name of a project ".repeat(8);
        for title in ["Break is over", long.as_str()] {
            let card = Card::new(title, "Session 2 of 4 is next").button("Start", Act::StartFocus);
            let frame = rect(100.0, 38.0, card.width(), CARD_H);
            assert!((MIN_W..=MAX_W).contains(&card.width()));
            let button = card.button_rect(frame).unwrap();
            assert!(button.origin.x > frame.origin.x + TEXT_X);
            let right = button.origin.x + button.size.width;
            assert!((right - (frame.origin.x + frame.size.width - PAD)).abs() < 0.01);
        }
        assert_eq!(
            Card::new("a", "b").button_rect(rect(0.0, 0.0, 300.0, CARD_H)),
            None
        );
    }
}

//! The gate a destructive command passes through first (FR-040).
//!
//! Cancel is selected when the gate opens, deliberately. The owner reached a
//! destructive command by pressing Return on it, and Return repeats when a
//! key is held. If the gate confirmed on Return it would be possible to shut
//! down a machine without ever reading the prompt. Confirming therefore takes
//! a deliberate move first, which a repeated keystroke cannot produce.

use crate::search::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Cancel,
    Confirm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Still waiting. The gate stays up.
    Pending,
    Cancelled,
    Confirmed,
}

pub struct Confirmation {
    prompt: String,
    choice: Choice,
}

impl Confirmation {
    /// Opens a gate for a named action, with cancel selected.
    #[must_use]
    pub fn new(prompt: impl Into<String>) -> Self {
        Self {
            prompt: prompt.into(),
            choice: Choice::Cancel,
        }
    }

    #[must_use]
    pub fn prompt(&self) -> &str {
        &self.prompt
    }

    #[must_use]
    pub const fn choice(&self) -> Choice {
        self.choice
    }

    /// Applies one keystroke.
    ///
    /// Dismiss always cancels, from either selection: an owner reaching for
    /// escape wants out, not a re-reading of which option is highlighted.
    pub fn handle(&mut self, command: Command) -> Outcome {
        match command {
            Command::OpenActions => Outcome::Pending,
            Command::MoveUp | Command::MoveDown => {
                self.choice = match self.choice {
                    Choice::Cancel => Choice::Confirm,
                    Choice::Confirm => Choice::Cancel,
                };
                Outcome::Pending
            }
            // A gate asks one question; copying an answer that is not on
            // screen is not one of its two answers.
            Command::Dismiss
            | Command::CopyAnswer
            | Command::ReplaceSelection
            | Command::ToggleFavorite => Outcome::Cancelled,
            Command::Activate => match self.choice {
                Choice::Cancel => Outcome::Cancelled,
                Choice::Confirm => Outcome::Confirmed,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_gate_has_cancel_selected() {
        assert_eq!(Confirmation::new("Shut Down?").choice(), Choice::Cancel);
    }

    #[test]
    fn a_repeated_return_cannot_confirm() {
        // The Return that opened the gate is not counted here; this is the
        // key repeating afterwards. It must land on cancel every time.
        let mut gate = Confirmation::new("Shut Down?");
        for _ in 0..5 {
            assert_eq!(gate.handle(Command::Activate), Outcome::Cancelled);
        }
    }

    #[test]
    fn confirming_takes_a_deliberate_move_first() {
        let mut gate = Confirmation::new("Empty Trash?");
        assert_eq!(gate.handle(Command::MoveDown), Outcome::Pending);
        assert_eq!(gate.choice(), Choice::Confirm);
        assert_eq!(gate.handle(Command::Activate), Outcome::Confirmed);
    }

    #[test]
    fn escape_cancels_even_with_confirm_selected() {
        let mut gate = Confirmation::new("Restart?");
        assert_eq!(gate.handle(Command::MoveDown), Outcome::Pending);
        assert_eq!(gate.choice(), Choice::Confirm);
        assert_eq!(gate.handle(Command::Dismiss), Outcome::Cancelled);
    }

    #[test]
    fn moving_twice_returns_to_cancel() {
        let mut gate = Confirmation::new("Quit All Applications?");
        gate.handle(Command::MoveDown);
        gate.handle(Command::MoveUp);
        assert_eq!(gate.choice(), Choice::Cancel);
        assert_eq!(gate.handle(Command::Activate), Outcome::Cancelled);
    }

    #[test]
    fn the_prompt_is_kept_for_display() {
        assert_eq!(Confirmation::new("Empty Trash?").prompt(), "Empty Trash?");
    }
}

//! Keyboard selection in a result's action menu (FR-006).

use crate::search::Command;

pub struct ActionMenu<T> {
    entries: Vec<(String, T)>,
    selected: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome<T> {
    Pending,
    Cancelled,
    Choose(T),
}

impl<T: Copy> ActionMenu<T> {
    #[must_use]
    pub fn new(entries: Vec<(String, T)>) -> Option<Self> {
        (!entries.is_empty()).then_some(Self {
            entries,
            selected: 0,
        })
    }

    /// A long declaration still fits the panel: show the page containing the selection.
    pub(crate) fn page(&self) -> (&[(String, T)], usize) {
        let size = crate::results::VISIBLE_ROWS;
        let slot = self.selected % size;
        let start = self.selected - slot;
        (
            &self.entries[start..self.entries.len().min(start + size)],
            slot,
        )
    }

    pub fn handle(&mut self, command: Command) -> Outcome<T> {
        let len = self.entries.len();
        match command {
            Command::MoveDown => self.selected = (self.selected + 1) % len,
            Command::MoveUp => self.selected = self.selected.checked_sub(1).unwrap_or(len - 1),
            Command::Activate => return Outcome::Choose(self.entries[self.selected].1),
            Command::Dismiss => return Outcome::Cancelled,
            Command::OpenActions
            | Command::ToggleFavorite
            | Command::CopyAnswer
            | Command::ReplaceSelection => {}
        }
        Outcome::Pending
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_actions_do_not_open_a_menu() {
        assert!(ActionMenu::<usize>::new(Vec::new()).is_none());
    }

    #[test]
    fn wrapping_reaches_and_paints_actions_beyond_the_first_page() {
        let last = crate::results::VISIBLE_ROWS + 1;
        let mut menu = ActionMenu::new((0..=last).map(|i| (i.to_string(), i)).collect()).unwrap();
        menu.handle(Command::MoveUp);
        let (page, slot) = menu.page();
        assert_eq!(page[slot].1, last);
        assert_eq!(menu.handle(Command::Activate), Outcome::Choose(last));
        menu.handle(Command::MoveDown);
        assert_eq!(menu.handle(Command::Activate), Outcome::Choose(0));
    }

    #[test]
    fn escape_cancels_after_moving_off_the_primary() {
        let mut menu = ActionMenu::new(vec![("Open".into(), 0), ("Pin".into(), 1)]).unwrap();
        menu.handle(Command::MoveDown);
        assert_eq!(menu.handle(Command::Dismiss), Outcome::Cancelled);
    }
}

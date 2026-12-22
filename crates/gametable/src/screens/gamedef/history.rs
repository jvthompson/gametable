//! Undo and redo for the game definition editor.
//!
//! The history keeps whole-game snapshots. The editor calls [`UndoHistory::commit`] every frame
//! that the user is not in the middle of an edit (no focused text field, no held mouse button), so
//! typing a title or dragging a slider is one step, not one per keystroke or frame.
//!
//! Only the data in `gamedef.json` is covered. Actions that change files on disk (rotating an
//! image, shrinking or converting card art, importing images) cannot be undone, and ask first.

/// The most steps kept; the oldest are dropped past this.
const MAXIMUM_STEPS: usize = 100;

/// One saved state, with a short description of the change that left it.
#[derive(Debug, Clone)]
struct Step<State> {
    state: State,
    /// What changed when moving away from `state` (for the Undo tooltip), e.g. "Delete tag".
    description: String,
}

#[derive(Debug, Clone)]
pub struct UndoHistory<State> {
    /// The state the editor was in at the last commit.
    committed: State,
    /// Older states, oldest first.
    undo_steps: Vec<Step<State>>,
    /// States undone, most recently undone last.
    redo_steps: Vec<Step<State>>,
}

impl<State: Clone + PartialEq> UndoHistory<State> {
    pub fn new(initial: State) -> UndoHistory<State> {
        UndoHistory { committed: initial, undo_steps: Vec::new(), redo_steps: Vec::new() }
    }

    /// Forgets every step and starts again from `state` (a different game was loaded, or a
    /// change that cannot be undone was applied).
    pub fn reset(&mut self, state: State) {
        self.committed = state;
        self.undo_steps.clear();
        self.redo_steps.clear();
    }

    /// Records `current` as a new step when it differs from the last commit. Returns whether it
    /// did. A new edit discards anything that could have been redone.
    pub fn commit(&mut self, current: &State, description: &str) -> bool {
        if *current == self.committed {
            return false;
        }
        let previous = std::mem::replace(&mut self.committed, current.clone());
        self.undo_steps.push(Step { state: previous, description: description.to_string() });
        if self.undo_steps.len() > MAXIMUM_STEPS {
            self.undo_steps.remove(0);
        }
        self.redo_steps.clear();
        true
    }

    /// The state at the last commit.
    pub fn committed(&self) -> &State {
        &self.committed
    }

    /// Whether `current` has edits not yet recorded as a step.
    pub fn has_uncommitted_changes(&self, current: &State) -> bool {
        *current != self.committed
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_steps.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_steps.is_empty()
    }

    /// What Undo would take back, for its tooltip.
    pub fn undo_description(&self) -> Option<&str> {
        self.undo_steps.last().map(|step| step.description.as_str())
    }

    /// What Redo would bring back, for its tooltip.
    pub fn redo_description(&self) -> Option<&str> {
        self.redo_steps.last().map(|step| step.description.as_str())
    }

    /// Steps back: returns the state to show. Any edit not yet committed is committed first, so
    /// Undo takes it back rather than losing it.
    pub fn undo(&mut self, current: &State) -> Option<State> {
        self.commit(current, "Edit");
        let step = self.undo_steps.pop()?;
        let undone = std::mem::replace(&mut self.committed, step.state.clone());
        self.redo_steps.push(Step { state: undone, description: step.description });
        Some(step.state)
    }

    /// Steps forward again after an Undo.
    pub fn redo(&mut self) -> Option<State> {
        let step = self.redo_steps.pop()?;
        let redone = std::mem::replace(&mut self.committed, step.state.clone());
        self.undo_steps.push(Step { state: redone, description: step.description });
        Some(step.state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchanged_state_adds_no_step() {
        let mut history = UndoHistory::new(1);
        assert!(!history.commit(&1, "Edit"));
        assert!(!history.can_undo());
    }

    #[test]
    fn undo_and_redo_walk_the_steps() {
        let mut history = UndoHistory::new(1);
        history.commit(&2, "Add");
        history.commit(&3, "Delete");
        assert_eq!(history.undo_description(), Some("Delete"));
        assert_eq!(history.undo(&3), Some(2));
        assert_eq!(history.undo(&2), Some(1));
        assert_eq!(history.undo(&1), None);
        assert_eq!(history.redo_description(), Some("Add"));
        assert_eq!(history.redo(), Some(2));
        assert_eq!(history.redo(), Some(3));
        assert_eq!(history.redo(), None);
    }

    #[test]
    fn a_new_edit_clears_redo() {
        let mut history = UndoHistory::new(1);
        history.commit(&2, "Add");
        history.undo(&2);
        assert!(history.can_redo());
        history.commit(&5, "Other");
        assert!(!history.can_redo());
        assert_eq!(history.undo(&5), Some(1));
    }

    #[test]
    fn undo_takes_back_an_uncommitted_edit() {
        let mut history = UndoHistory::new(1);
        // The current state is 7 and was never committed: Undo returns to 1, and Redo restores 7.
        assert_eq!(history.undo(&7), Some(1));
        assert_eq!(history.redo(), Some(7));
    }

    #[test]
    fn the_oldest_steps_are_dropped() {
        let mut history = UndoHistory::new(0);
        for value in 1..=(MAXIMUM_STEPS as i32 + 20) {
            history.commit(&value, "Edit");
        }
        let mut current = MAXIMUM_STEPS as i32 + 20;
        let mut steps = 0;
        while let Some(previous) = history.undo(&current) {
            current = previous;
            steps += 1;
        }
        assert_eq!(steps, MAXIMUM_STEPS);
        assert_eq!(current, 20);
    }

    #[test]
    fn reset_forgets_everything() {
        let mut history = UndoHistory::new(1);
        history.commit(&2, "Add");
        history.reset(9);
        assert!(!history.can_undo() && !history.can_redo());
        assert!(!history.has_uncommitted_changes(&9));
    }

    #[test]
    fn an_undo_step_of_a_game_shares_every_card_the_edit_did_not_touch() {
        use gametable_core::models::{CardDefinition, GameDefinition};
        use std::sync::Arc;

        let cards: Vec<CardDefinition> =
            (0..200).map(|index| CardDefinition::new(format!("c{index}"), format!("Card {index}"))).collect();
        let mut game = GameDefinition::new("g", "Game").with_cards(cards);
        let mut history = UndoHistory::new(game.clone());
        game.cards_mut()[7].card_title = "Edited".to_string();
        assert!(history.commit(&game, "Edit title"));

        let before_the_edit = history.undo(&game).expect("one step to undo");
        let shared = game
            .cards()
            .shared()
            .iter()
            .zip(before_the_edit.cards().shared())
            .filter(|(now, before)| Arc::ptr_eq(now, before))
            .count();
        assert_eq!(shared, 199, "only the edited card was copied for the step");
        assert_eq!(before_the_edit.cards()[7].card_title, "Card 7");
    }
}

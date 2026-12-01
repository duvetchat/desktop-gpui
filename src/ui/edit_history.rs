//! lib/edit-history.ts: a message's edit box's own undo history (InlineMessageEditor), as the message box keeps one:
//! what the box held after each change, the newest last. Typing joins the step before when that was typing too, less
//! than TYPING_JOINS_MS before; a change of the box's own (a formatting key, a suggestion picked) is always a step of
//! its own, which typing after it doesn't join.

/// What the edit box held at one step of its undo history: its raw text, and what was selected in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditStep {
    pub raw: String,
    pub start: usize,
    pub end: usize,
}

/// Typing within this many ms of the typing before it is one step to undo, as the message box's is (ChatInput.svelte).
pub const TYPING_JOINS_MS: u128 = 400;

#[derive(Clone, Debug)]
pub struct EditHistory {
    steps: Vec<EditStep>,
    at: usize,
    /// When the newest step's typing came, while it is typing that more typing joins.
    typed_at: Option<u128>,
}

impl EditHistory {
    pub fn new(first: EditStep) -> Self {
        EditHistory { steps: vec![first], at: 0, typed_at: None }
    }

    /// Typing (or anything else the box takes as typed: a paste, a deletion, a line break): the text it left and the
    /// caret.
    pub fn typed(&mut self, step: EditStep, now: u128) {
        // The same text, as a key that changed nothing leaves it: only where the caret is.
        if self.steps[self.at].raw == step.raw {
            self.steps[self.at] = step;
            return;
        }
        if self.at == self.steps.len() - 1 && self.typed_at.is_some_and(|t| now.saturating_sub(t) < TYPING_JOINS_MS) {
            self.steps[self.at] = step;
        } else {
            self.push(step);
        }
        self.typed_at = Some(now);
    }

    /// A change the box made itself, a step of its own: `before` is the box as it was right before it, what was selected
    /// included, which undoing it gives back.
    pub fn changed(&mut self, before: EditStep, after: EditStep) {
        self.steps[self.at] = before;
        self.push(after);
        self.typed_at = None;
    }

    /// The step before, to put back; none at the history's start.
    pub fn undo(&mut self) -> Option<EditStep> {
        if self.at == 0 {
            return None;
        }
        self.at -= 1;
        self.typed_at = None;
        Some(self.steps[self.at].clone())
    }

    /// The step an undo left, to put back again; none when nothing was undone since the last change.
    pub fn redo(&mut self) -> Option<EditStep> {
        if self.at + 1 >= self.steps.len() {
            return None;
        }
        self.at += 1;
        self.typed_at = None;
        Some(self.steps[self.at].clone())
    }

    /// Whether the newest change was typing: after one of the box's own, an undo or a redo, the edit box closes its
    /// suggestions rather than looking at the caret again (InlineMessageEditor's applyFormat, applySuggestion, travel).
    pub fn typing(&self) -> bool {
        self.typed_at.is_some()
    }

    // A new step: what an undo left beyond the current one is gone, as in any editor.
    fn push(&mut self, step: EditStep) {
        self.steps.truncate(self.at + 1);
        self.steps.push(step);
        self.at = self.steps.len() - 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(raw: &str, start: usize, end: usize) -> EditStep {
        EditStep { raw: raw.into(), start, end }
    }

    /// A caret at the text's end.
    fn end(raw: &str) -> EditStep {
        at(raw, raw.len(), raw.len())
    }

    // edit-history.test.ts (#731): in a message's edit box, Ctrl+Z after a formatting key left the marks, and went to the
    // web view's history, which is the page's. The box keeps a history of its own, as the message box does.
    #[test]
    fn takes_a_formatting_key_back_in_place_with_the_selection_it_was_made_over_and_puts_it_back() {
        let mut edits = EditHistory::new(end("Ship it today"));
        // "today" selected, then Ctrl+B.
        edits.changed(at("Ship it today", 8, 13), at("Ship it **today**", 10, 15));
        assert_eq!(edits.undo(), Some(at("Ship it today", 8, 13)));
        assert_eq!(edits.redo(), Some(at("Ship it **today**", 10, 15)));
        assert_eq!(edits.redo(), None);
    }

    #[test]
    fn goes_back_through_typing_which_joins_the_typing_just_before_it() {
        let mut edits = EditHistory::new(end("hi"));
        edits.typed(end("hi t"), 1000);
        edits.typed(end("hi th"), 1000 + TYPING_JOINS_MS - 1);
        edits.typed(end("hi the"), 2000 + TYPING_JOINS_MS);
        assert_eq!(edits.undo(), Some(end("hi th")));
        assert_eq!(edits.undo(), Some(end("hi")));
        assert_eq!(edits.undo(), None);
    }

    #[test]
    fn keeps_a_formatting_key_a_step_of_its_own_apart_from_the_typing_before_and_after_it() {
        let mut edits = EditHistory::new(end(""));
        edits.typed(end("a b"), 1000);
        edits.changed(at("a b", 2, 3), at("a **b**", 4, 5));
        // Typing right after the key doesn't join it.
        edits.typed(end("a **b**!"), 1001);
        assert!(edits.typing());
        assert_eq!(edits.undo(), Some(at("a **b**", 4, 5)));
        assert_eq!(edits.undo(), Some(at("a b", 2, 3)));
        assert_eq!(edits.undo(), Some(end("")));
    }

    #[test]
    fn drops_what_was_undone_once_something_new_is_done() {
        let mut edits = EditHistory::new(end("x"));
        edits.changed(at("x", 0, 1), at("**x**", 2, 3));
        assert_eq!(edits.undo(), Some(at("x", 0, 1)));
        edits.typed(end("xy"), 5000);
        assert_eq!(edits.redo(), None);
        assert_eq!(edits.undo(), Some(at("x", 0, 1)));
    }

    #[test]
    fn takes_a_key_that_changes_no_text_as_where_the_caret_is_not_as_a_step() {
        let mut edits = EditHistory::new(end("abc"));
        edits.typed(at("abc", 1, 1), 1000);
        edits.typed(end("abcd"), 5000);
        assert_eq!(edits.undo(), Some(at("abc", 1, 1)));
        assert_eq!(edits.undo(), None);
    }

    #[test]
    fn an_undo_or_a_redo_makes_the_next_typing_a_step_of_its_own() {
        let mut edits = EditHistory::new(end(""));
        edits.typed(end("a"), 1000);
        assert_eq!(edits.undo(), Some(end("")));
        assert!(!edits.typing());
        assert_eq!(edits.redo(), Some(end("a")));
        edits.typed(end("ab"), 1001);
        assert_eq!(edits.undo(), Some(end("a")));
    }
}

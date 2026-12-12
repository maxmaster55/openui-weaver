//! The prompt's one-line text field: text, caret, selection and undo. Pure,
//! so every editing key is unit-tested. Positions are char indices, so
//! Arabic and other multi-byte text edits by character, never by byte.

/// Where a caret motion goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    Home,
    End,
}

/// One editing command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    /// Typed or pasted text; replaces the selection.
    Insert(String),
    /// Backspace; `word` (Ctrl) deletes back to the start of the word.
    Backspace { word: bool },
    /// Delete; `word` (Ctrl) deletes to the end of the word.
    Delete { word: bool },
    /// Move the caret; `select` (Shift) extends the selection.
    Move { to: Motion, select: bool },
    SelectAll,
    Undo,
}

/// The caret glyph drawn in the field.
pub const CARET: char = '▏';
/// Marks where a selection starts (the caret marks the other end).
pub const SELECTION_MARK: char = '▕';
const UNDO_DEPTH: usize = 100;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextInput {
    chars: Vec<char>,
    caret: usize,
    /// The other end of the selection, when there is one.
    anchor: Option<usize>,
    undo: Vec<(Vec<char>, usize)>,
}

impl TextInput {
    pub fn new(text: &str) -> TextInput {
        let chars: Vec<char> = text.chars().collect();
        TextInput { caret: chars.len(), chars, anchor: None, undo: Vec::new() }
    }

    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    /// The selected range, start < end.
    fn range(&self) -> Option<(usize, usize)> {
        let a = self.anchor?;
        (a != self.caret).then(|| (a.min(self.caret), a.max(self.caret)))
    }

    pub fn selected(&self) -> Option<String> {
        self.range().map(|(s, e)| self.chars[s..e].iter().collect())
    }

    /// The text as drawn: the caret at its place, the selection's far end
    /// marked. Empty stays empty so the placeholder shows.
    pub fn display(&self) -> String {
        if self.chars.is_empty() {
            return String::new();
        }
        let mut out = String::new();
        for i in 0..=self.chars.len() {
            if self.range().is_some() && self.anchor == Some(i) {
                out.push(SELECTION_MARK);
            }
            if i == self.caret {
                out.push(CARET);
            }
            if let Some(c) = self.chars.get(i) {
                out.push(*c);
            }
        }
        out
    }

    fn snapshot(&mut self) {
        if self.undo.last().map(|(c, _)| c) != Some(&self.chars) {
            self.undo.push((self.chars.clone(), self.caret));
            if self.undo.len() > UNDO_DEPTH {
                self.undo.remove(0);
            }
        }
    }

    /// Remove the selection; true if there was one.
    fn delete_selection(&mut self) -> bool {
        match self.range() {
            Some((s, e)) => {
                self.chars.drain(s..e);
                self.caret = s;
                self.anchor = None;
                true
            }
            None => false,
        }
    }

    /// Cut: the selected text, removed.
    pub fn cut(&mut self) -> Option<String> {
        let text = self.selected()?;
        self.snapshot();
        self.delete_selection();
        Some(text)
    }

    fn word_left(&self, from: usize) -> usize {
        let mut i = from;
        while i > 0 && !is_word(self.chars[i - 1]) {
            i -= 1;
        }
        while i > 0 && is_word(self.chars[i - 1]) {
            i -= 1;
        }
        i
    }

    fn word_right(&self, from: usize) -> usize {
        let n = self.chars.len();
        let mut i = from;
        while i < n && !is_word(self.chars[i]) {
            i += 1;
        }
        while i < n && is_word(self.chars[i]) {
            i += 1;
        }
        i
    }

    fn target(&self, to: Motion) -> usize {
        match to {
            Motion::Left => self.caret.saturating_sub(1),
            Motion::Right => (self.caret + 1).min(self.chars.len()),
            Motion::WordLeft => self.word_left(self.caret),
            Motion::WordRight => self.word_right(self.caret),
            Motion::Home => 0,
            Motion::End => self.chars.len(),
        }
    }

    pub fn apply(&mut self, edit: Edit) {
        match edit {
            Edit::Insert(text) => {
                // One line: newlines and tabs from a paste become spaces.
                let text: Vec<char> = text
                    .chars()
                    .map(|c| if c == '\n' || c == '\t' || c == '\r' { ' ' } else { c })
                    .filter(|c| !c.is_control())
                    .collect();
                if text.is_empty() {
                    return;
                }
                // A run of typed characters undoes as one: snapshot at word starts.
                if text.len() > 1 || self.range().is_some() || text[0] == ' ' || self.undo.is_empty() {
                    self.snapshot();
                }
                self.delete_selection();
                let n = text.len();
                self.chars.splice(self.caret..self.caret, text);
                self.caret += n;
            }
            Edit::Backspace { word } => {
                self.snapshot();
                if self.delete_selection() {
                    return;
                }
                let from = if word { self.word_left(self.caret) } else { self.caret.saturating_sub(1) };
                self.chars.drain(from..self.caret);
                self.caret = from;
            }
            Edit::Delete { word } => {
                self.snapshot();
                if self.delete_selection() {
                    return;
                }
                let to = if word { self.word_right(self.caret) } else { (self.caret + 1).min(self.chars.len()) };
                self.chars.drain(self.caret..to);
            }
            Edit::Move { to, select } => {
                let target = match (to, self.range(), select) {
                    // Without Shift, Left/Right first collapse a selection to its edge.
                    (Motion::Left, Some((s, _)), false) => s,
                    (Motion::Right, Some((_, e)), false) => e,
                    _ => self.target(to),
                };
                if select {
                    self.anchor.get_or_insert(self.caret);
                } else {
                    self.anchor = None;
                }
                self.caret = target;
            }
            Edit::SelectAll => {
                self.anchor = Some(0);
                self.caret = self.chars.len();
            }
            Edit::Undo => {
                if let Some((chars, caret)) = self.undo.pop() {
                    self.chars = chars;
                    self.caret = caret.min(self.chars.len());
                    self.anchor = None;
                }
            }
        }
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(s: &str) -> TextInput {
        let mut t = TextInput::default();
        for c in s.chars() {
            t.apply(Edit::Insert(c.to_string()));
        }
        t
    }

    fn mv(to: Motion, select: bool) -> Edit {
        Edit::Move { to, select }
    }

    #[test]
    fn typing_and_backspace_work_by_character_in_arabic() {
        let mut t = typed("مرحبا");
        assert_eq!(t.text(), "مرحبا");
        t.apply(Edit::Backspace { word: false });
        assert_eq!(t.text(), "مرحب");
        assert_eq!(t.caret(), 4);
    }

    #[test]
    fn ctrl_backspace_and_ctrl_delete_remove_words() {
        let mut t = typed("hello big world");
        t.apply(Edit::Backspace { word: true });
        assert_eq!(t.text(), "hello big ");
        t.apply(mv(Motion::Home, false));
        t.apply(Edit::Delete { word: true });
        assert_eq!(t.text(), " big ");
    }

    #[test]
    fn home_end_and_insert_in_the_middle() {
        let mut t = typed("ac");
        t.apply(mv(Motion::Left, false));
        t.apply(Edit::Insert("b".into()));
        assert_eq!(t.text(), "abc");
        t.apply(mv(Motion::Home, false));
        t.apply(Edit::Insert("<".into()));
        t.apply(mv(Motion::End, false));
        t.apply(Edit::Insert(">".into()));
        assert_eq!(t.text(), "<abc>");
    }

    #[test]
    fn shift_arrows_select_and_typing_replaces_the_selection() {
        let mut t = typed("hello world");
        t.apply(mv(Motion::WordLeft, true));
        assert_eq!(t.selected().as_deref(), Some("world"));
        assert_eq!(t.display(), "hello ▏world▕");
        t.apply(Edit::Insert("there".into()));
        assert_eq!(t.text(), "hello there");
        t.apply(Edit::SelectAll);
        assert_eq!(t.cut().as_deref(), Some("hello there"));
        assert!(t.is_empty());
    }

    #[test]
    fn left_without_shift_collapses_the_selection() {
        let mut t = typed("abcd");
        t.apply(mv(Motion::Left, true));
        t.apply(mv(Motion::Left, true));
        t.apply(mv(Motion::Right, false));
        assert_eq!((t.caret(), t.selected()), (4, None));
    }

    #[test]
    fn paste_flattens_newlines_and_undo_restores() {
        let mut t = typed("ask ");
        t.apply(Edit::Insert("two\nlines".into()));
        assert_eq!(t.text(), "ask two lines");
        t.apply(Edit::Undo);
        assert_eq!(t.text(), "ask ");
        t.apply(Edit::SelectAll);
        t.apply(Edit::Delete { word: false });
        assert!(t.is_empty());
        t.apply(Edit::Undo);
        assert_eq!(t.text(), "ask ");
    }

    #[test]
    fn display_puts_the_caret_where_it_is() {
        let mut t = typed("ab");
        assert_eq!(t.display(), "ab▏");
        t.apply(mv(Motion::Left, false));
        assert_eq!(t.display(), "a▏b");
        assert_eq!(TextInput::default().display(), "");
    }
}

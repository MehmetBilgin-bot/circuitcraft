//! Snapshot-based undo/redo history. Each entry records the label of the
//! operation that produced the following state.

#[derive(Debug, Clone)]
pub struct History<T: Clone> {
    undo: Vec<(String, T)>,
    redo: Vec<(String, T)>,
    limit: usize,
}

impl<T: Clone> History<T> {
    pub fn new(limit: usize) -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            limit: limit.max(1),
        }
    }

    /// Records `before` as the state preceding operation `label`.
    pub fn record(&mut self, label: &str, before: T) {
        self.undo.push((label.to_owned(), before));
        if self.undo.len() > self.limit {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Returns the state to restore and pushes `current` onto the redo stack.
    pub fn undo(&mut self, current: T) -> Option<(String, T)> {
        let (label, prev) = self.undo.pop()?;
        self.redo.push((label.clone(), current));
        Some((label, prev))
    }

    pub fn redo(&mut self, current: T) -> Option<(String, T)> {
        let (label, next) = self.redo.pop()?;
        self.undo.push((label.clone(), current));
        Some((label, next))
    }

    pub fn undo_labels(&self) -> Vec<&str> {
        self.undo.iter().map(|(l, _)| l.as_str()).collect()
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_redo_cycle() {
        let mut h = History::new(2);
        h.record("a", 0);
        h.record("b", 1);
        h.record("c", 2);
        assert_eq!(h.undo_labels(), vec!["b", "c"]);
        assert_eq!(h.undo(3), Some(("c".into(), 2)));
        assert_eq!(h.redo(2), Some(("c".into(), 3)));
        assert!(h.redo(3).is_none());
    }
}

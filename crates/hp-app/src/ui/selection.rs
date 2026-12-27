//! The chosen rows and the row under the keyboard (07 §3.6). Rows are known by their ids, so
//! a change of the list does not choose others.

use std::collections::HashSet;
use std::hash::Hash;

/// `I` is the id of a row.
#[derive(Debug)]
pub struct Selection<I> {
    chosen: HashSet<I>,
    cursor: Option<I>,
    /// Where a range starts.
    anchor: Option<I>,
}

/// Where a key takes the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Up(usize),
    Down(usize),
    First,
    Last,
}

impl Step {
    pub fn of(key: &str) -> Option<Self> {
        const PAGE: usize = 10;
        Some(match key {
            "up" => Self::Up(1),
            "down" => Self::Down(1),
            "pageup" => Self::Up(PAGE),
            "pagedown" => Self::Down(PAGE),
            "home" => Self::First,
            "end" => Self::Last,
            _ => return None,
        })
    }

    /// The row this step leads to from the row `from`, if there are any rows.
    pub fn from(self, from: Option<usize>, count: usize) -> Option<usize> {
        let last = count.checked_sub(1)?;
        Some(match (self, from) {
            (Self::First, _) | (Self::Down(_), None) => 0,
            (Self::Last, _) | (Self::Up(_), None) => last,
            (Self::Up(by), Some(from)) => from.saturating_sub(by),
            (Self::Down(by), Some(from)) => (from + by).min(last),
        })
    }
}

impl<I> Default for Selection<I> {
    fn default() -> Self {
        Self {
            chosen: HashSet::new(),
            cursor: None,
            anchor: None,
        }
    }
}

impl<I: Copy + Eq + Hash> Selection<I> {
    pub fn contains(&self, id: I) -> bool {
        self.chosen.contains(&id)
    }

    pub fn is_empty(&self) -> bool {
        self.chosen.is_empty()
    }

    pub fn len(&self) -> usize {
        self.chosen.len()
    }

    /// The chosen rows, in no order.
    pub fn iter(&self) -> impl Iterator<Item = I> + '_ {
        self.chosen.iter().copied()
    }

    pub fn cursor(&self) -> Option<I> {
        self.cursor
    }

    /// What a command is about: the chosen rows or, without any, the one under the cursor. In
    /// the order of the list.
    pub fn targets(&self, rows: &[I]) -> Vec<I> {
        if self.chosen.is_empty() {
            return self.cursor.into_iter().collect();
        }
        rows.iter()
            .copied()
            .filter(|id| self.chosen.contains(id))
            .collect()
    }

    pub fn put_cursor(&mut self, id: I) {
        self.cursor = Some(id);
        self.anchor = Some(id);
    }

    pub fn toggle(&mut self, id: I) {
        if !self.chosen.remove(&id) {
            self.chosen.insert(id);
        }
        self.put_cursor(id);
    }

    /// Chooses everything from the anchor to `id`.
    pub fn extend_to(&mut self, id: I, rows: &[I]) {
        let place = |id| rows.iter().position(|&other| other == id);
        let start = self.anchor.and_then(place);
        if let (Some(from), Some(to)) = (start, place(id)) {
            let range = &rows[from.min(to)..=from.max(to)];
            self.chosen.extend(range.iter().copied());
            self.cursor = Some(id);
        } else {
            self.chosen.insert(id);
            self.put_cursor(id);
        }
    }

    /// Answers with the place of the cursor after the step.
    pub fn step(&mut self, step: Step, extend: bool, rows: &[I]) -> Option<usize> {
        let from = self
            .cursor
            .and_then(|id| rows.iter().position(|&other| other == id));
        let to = step.from(from, rows.len())?;
        if extend {
            if let Some(from) = from
                && self.anchor.is_none()
            {
                self.anchor = Some(rows[from]);
            }
            self.extend_to(rows[to], rows);
        } else {
            self.put_cursor(rows[to]);
        }
        Some(to)
    }

    pub fn choose_all(&mut self, rows: &[I]) {
        self.chosen = rows.iter().copied().collect();
    }

    pub fn clear(&mut self) {
        self.chosen.clear();
    }

    /// Lets go of the rows that are no longer shown: a command never touches what the person
    /// does not see.
    pub fn keep_only(&mut self, rows: &[I]) {
        let shown: HashSet<I> = rows.iter().copied().collect();
        self.chosen.retain(|id| shown.contains(id));
        self.cursor = self.cursor.filter(|id| shown.contains(id));
        self.anchor = self.anchor.filter(|id| shown.contains(id));
    }
}

#[cfg(test)]
mod tests {
    use hp_domain::ProfileId;

    use super::*;

    fn rows(count: usize) -> Vec<ProfileId> {
        (0..count).map(|_| ProfileId::new()).collect()
    }

    #[test]
    fn a_range_grows_from_where_the_last_click_was() {
        let rows = rows(6);
        let mut selection = Selection::default();
        selection.toggle(rows[1]);
        selection.extend_to(rows[4], &rows);
        assert_eq!(selection.targets(&rows), rows[1..=4]);
        selection.toggle(rows[2]);
        assert_eq!(selection.targets(&rows), [rows[1], rows[3], rows[4]]);
        selection.extend_to(rows[0], &rows);
        assert_eq!(selection.targets(&rows), rows[0..=4]);
    }

    #[test]
    fn the_cursor_stops_at_the_ends_and_starts_at_the_nearest() {
        let rows = rows(3);
        let mut selection = Selection::default();
        assert_eq!(selection.step(Step::Down(1), false, &rows), Some(0));
        assert_eq!(selection.step(Step::Down(10), false, &rows), Some(2));
        assert_eq!(selection.step(Step::Down(1), false, &rows), Some(2));
        assert_eq!(selection.step(Step::First, false, &rows), Some(0));
        assert_eq!(selection.step(Step::Up(1), false, &rows), Some(0));
        assert_eq!(selection.targets(&rows), [rows[0]]);
        assert_eq!(selection.step(Step::Down(1), false, &[]), None);
    }

    #[test]
    fn shift_and_arrows_choose_on_the_way() {
        let rows = rows(4);
        let mut selection = Selection::default();
        selection.put_cursor(rows[1]);
        selection.step(Step::Down(1), true, &rows);
        selection.step(Step::Down(1), true, &rows);
        assert_eq!(selection.targets(&rows), rows[1..=3]);
    }

    #[test]
    fn what_is_not_shown_is_not_chosen() {
        let rows = rows(3);
        let mut selection = Selection::default();
        selection.choose_all(&rows);
        selection.put_cursor(rows[2]);
        selection.keep_only(&rows[..1]);
        assert_eq!(selection.targets(&rows), rows[..1]);
        assert_eq!(selection.cursor(), None);
    }
}

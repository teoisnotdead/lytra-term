//! Ordered list of tabs with one active tab.
//!
//! Generic over the tab content so the bookkeeping (which tab becomes active
//! after closing one, wrapping around, ...) is unit-tested without spawning
//! shells.

#[derive(Debug)]
pub struct Tabs<T> {
    items: Vec<T>,
    active: usize,
}

impl<T> Default for Tabs<T> {
    fn default() -> Self {
        Self { items: Vec::new(), active: 0 }
    }
}

impl<T> Tabs<T> {
    /// Adds a tab after the active one and activates it.
    pub fn open(&mut self, item: T) {
        let index = if self.items.is_empty() { 0 } else { self.active + 1 };
        self.items.insert(index, item);
        self.active = index;
    }

    /// Removes the tab at `index`. The tab to its left becomes active when
    /// the active tab is closed, like in browsers.
    pub fn close(&mut self, index: usize) -> Option<T> {
        if index >= self.items.len() {
            return None;
        }
        let item = self.items.remove(index);
        if index < self.active || (index == self.active && self.active > 0) {
            self.active -= 1;
        }
        Some(item)
    }

    pub fn select(&mut self, index: usize) -> bool {
        if index < self.items.len() && index != self.active {
            self.active = index;
            true
        } else {
            false
        }
    }

    pub fn select_next(&mut self) {
        if !self.items.is_empty() {
            self.active = (self.active + 1) % self.items.len();
        }
    }

    pub fn select_previous(&mut self) {
        if !self.items.is_empty() {
            self.active = (self.active + self.items.len() - 1) % self.items.len();
        }
    }

    pub fn active_index(&self) -> usize {
        self.active
    }

    pub fn active(&self) -> Option<&T> {
        self.items.get(self.active)
    }

    pub fn active_mut(&mut self) -> Option<&mut T> {
        self.items.get_mut(self.active)
    }

    pub fn get(&self, index: usize) -> Option<&T> {
        self.items.get(index)
    }

    pub fn get_mut(&mut self, index: usize) -> Option<&mut T> {
        self.items.get_mut(index)
    }

    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.items.iter()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.items.iter_mut()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tabs(n: usize) -> Tabs<usize> {
        let mut t = Tabs::default();
        for i in 0..n {
            t.open(i);
        }
        t
    }

    #[test]
    fn open_inserts_after_active_and_activates() {
        let mut t = tabs(3);
        t.select(0);
        t.open(9);
        assert_eq!(t.iter().copied().collect::<Vec<_>>(), vec![0, 9, 1, 2]);
        assert_eq!(t.active(), Some(&9));
    }

    #[test]
    fn closing_active_activates_left_neighbor() {
        let mut t = tabs(3);
        t.select(1);
        assert_eq!(t.close(1), Some(1));
        assert_eq!(t.active(), Some(&0));
    }

    #[test]
    fn closing_first_active_keeps_first_position() {
        let mut t = tabs(3);
        t.select(0);
        t.close(0);
        assert_eq!(t.active(), Some(&1));
    }

    #[test]
    fn closing_last_active_moves_left() {
        let mut t = tabs(3);
        t.close(2);
        assert_eq!(t.active(), Some(&1));
    }

    #[test]
    fn closing_tab_left_of_active_keeps_same_tab_active() {
        let mut t = tabs(3);
        t.select(2);
        t.close(0);
        assert_eq!(t.active(), Some(&2));
    }

    #[test]
    fn closing_tab_right_of_active_keeps_same_tab_active() {
        let mut t = tabs(3);
        t.select(0);
        t.close(2);
        assert_eq!(t.active(), Some(&0));
    }

    #[test]
    fn closing_only_tab_leaves_empty() {
        let mut t = tabs(1);
        t.close(0);
        assert!(t.is_empty());
        assert_eq!(t.active(), None);
    }

    #[test]
    fn next_and_previous_wrap() {
        let mut t = tabs(3);
        t.select_next();
        assert_eq!(t.active(), Some(&0));
        t.select_previous();
        assert_eq!(t.active(), Some(&2));
    }
}

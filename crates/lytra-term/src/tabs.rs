//! Ordered list of tabs with one active tab.
//!
//! Generic over the tab content so the bookkeeping (which tab becomes active
//! after closing one, wrapping around, ...) is unit-tested without spawning
//! shells.
//!
//! After them may go one more tab, the page: the settings, which hold no `T`.
//! While it is in view there is no active item, so what is meant for one goes
//! nowhere.

#[derive(Debug)]
pub struct Tabs<T> {
    items: Vec<T>,
    /// The item in view, or the last one that was while the page is.
    active: usize,
    /// Whether the page is in view; `None` when it is closed.
    page: Option<bool>,
}

impl<T> Default for Tabs<T> {
    fn default() -> Self {
        Self { items: Vec::new(), active: 0, page: None }
    }
}

impl<T> Tabs<T> {
    /// Adds a tab after the active one and activates it.
    pub fn open(&mut self, item: T) {
        let index = if self.items.is_empty() { 0 } else { self.active + 1 };
        self.items.insert(index, item);
        self.active = index;
        self.leave_page();
    }

    /// Opens the page, or goes back to it.
    pub fn open_page(&mut self) {
        self.page = Some(true);
    }

    /// Closes the page: the item it was opened from is in view again.
    pub fn close_page(&mut self) {
        self.page = None;
    }

    /// Puts the last item in view again, leaving the page open.
    pub fn leave_page(&mut self) {
        self.page = self.page.map(|_| self.items.is_empty());
    }

    pub fn page_in_view(&self) -> bool {
        self.page == Some(true)
    }

    /// Where the page is among the tabs, when it is open.
    pub fn page_index(&self) -> Option<usize> {
        self.page.map(|_| self.items.len())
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
        if self.items.is_empty() {
            self.leave_page();
        }
        Some(item)
    }

    pub fn select(&mut self, index: usize) -> bool {
        if index == self.active_index() || index >= self.count() {
            return false;
        }
        if self.page_index() == Some(index) {
            self.open_page();
        } else {
            self.active = index;
            self.leave_page();
        }
        true
    }

    pub fn select_next(&mut self) {
        if self.count() > 0 {
            self.select((self.active_index() + 1) % self.count());
        }
    }

    pub fn select_previous(&mut self) {
        if self.count() > 0 {
            self.select((self.active_index() + self.count() - 1) % self.count());
        }
    }

    /// The tab in view, the page included.
    pub fn active_index(&self) -> usize {
        if self.page_in_view() { self.items.len() } else { self.active }
    }

    /// The item in view: none while the page is.
    pub fn active(&self) -> Option<&T> {
        self.items.get(self.active_index())
    }

    pub fn active_mut(&mut self) -> Option<&mut T> {
        let index = self.active_index();
        self.items.get_mut(index)
    }

    /// The item in view, or the last one that was while the page is.
    pub fn last_active(&self) -> Option<&T> {
        self.items.get(self.active)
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

    /// How many tabs there are, the page included.
    pub fn count(&self) -> usize {
        self.items.len() + usize::from(self.page.is_some())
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
        assert_eq!(t.count(), 0);
        assert_eq!(t.active(), None);
    }

    #[test]
    fn the_page_goes_last_and_hides_the_items() {
        let mut t = tabs(3);
        t.select(1);
        assert!(!t.select(3), "no page yet");
        t.open_page();
        assert_eq!((t.page_index(), t.active_index(), t.count()), (Some(3), 3, 4));
        assert_eq!((t.active(), t.last_active()), (None, Some(&1)));
        t.select_next();
        assert_eq!(t.active(), Some(&0), "wraps");
        t.select_previous();
        assert!(t.page_in_view());
        t.select(1);
        assert_eq!(t.active(), Some(&1));
        t.select(3);
        t.open(9);
        assert_eq!(t.iter().copied().collect::<Vec<_>>(), vec![0, 1, 9, 2]);
        assert_eq!(t.active(), Some(&9), "a new tab takes the view");
        t.open_page();
        t.close_page();
        assert_eq!((t.active(), t.count()), (Some(&9), 4));
    }

    #[test]
    fn the_page_outlives_the_items() {
        let mut t = tabs(1);
        t.open_page();
        t.select(0);
        t.close(0);
        assert!(t.iter().next().is_none() && t.page_in_view(), "all that is left");
        assert_eq!((t.count(), t.active_index()), (1, 0));
        t.select_next();
        assert!(t.page_in_view());
        t.open(5);
        assert_eq!(t.active(), Some(&5));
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

use std::collections::HashSet;
use std::hash::Hash;

use gpui::{App, Modifiers};

const BULK_MINIMUM: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectGesture {
    Single,
    Toggle,
    Range,
}

impl SelectGesture {
    pub fn from_modifiers(modifiers: &Modifiers, cx: &App) -> Self {
        if modifiers.shift {
            SelectGesture::Range
        } else if modifiers.secondary(cx) {
            SelectGesture::Toggle
        } else {
            SelectGesture::Single
        }
    }
}

#[derive(Debug, Clone)]
pub struct MultiSelection<Id> {
    ids: Vec<Id>,
    anchor: Option<Id>,
}

impl<Id> Default for MultiSelection<Id> {
    fn default() -> Self {
        Self {
            ids: Vec::new(),
            anchor: None,
        }
    }
}

impl<Id: Copy + Eq + Hash> MultiSelection<Id> {
    pub fn select_only(&mut self, id: Id) {
        self.ids = vec![id];
        self.anchor = Some(id);
    }

    pub fn apply(&mut self, id: Id, gesture: SelectGesture, visible: &[Id]) {
        match gesture {
            SelectGesture::Single => self.select_only(id),
            SelectGesture::Toggle => {
                match self.ids.iter().position(|held| *held == id) {
                    Some(position) => {
                        self.ids.remove(position);
                    }
                    None => self.ids.push(id),
                }
                self.anchor = Some(id);
            }
            SelectGesture::Range => self.select_range(id, visible),
        }
    }

    fn select_range(&mut self, id: Id, visible: &[Id]) {
        let anchor_at = self
            .anchor
            .and_then(|anchor| visible.iter().position(|row| *row == anchor));
        let target_at = visible.iter().position(|row| *row == id);
        match (anchor_at, target_at) {
            (Some(from), Some(to)) => {
                let (start, end) = (from.min(to), from.max(to));
                self.ids = visible[start..=end].to_vec();
            }
            _ => self.select_only(id),
        }
    }

    pub fn retain_visible(&mut self, visible: &[Id]) {
        let shown: HashSet<Id> = visible.iter().copied().collect();
        self.ids.retain(|id| shown.contains(id));
        if self.anchor.is_some_and(|anchor| !shown.contains(&anchor)) {
            self.anchor = None;
        }
    }

    pub fn clear(&mut self) {
        self.ids.clear();
        self.anchor = None;
    }

    pub fn contains(&self, id: &Id) -> bool {
        self.ids.contains(id)
    }

    pub fn ids(&self) -> &[Id] {
        &self.ids
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn is_bulk(&self) -> bool {
        self.ids.len() >= BULK_MINIMUM
    }

    pub fn bulk_contains(&self, id: &Id) -> bool {
        self.is_bulk() && self.contains(id)
    }
}

#[cfg(test)]
mod tests {
    use gpui::App;
    use rstest::rstest;

    use super::*;
    use crate::test_support::in_test_app;

    const ROWS: [u32; 6] = [1, 2, 3, 4, 5, 6];

    fn marked_from(id: u32) -> MultiSelection<u32> {
        let mut marked = MultiSelection::default();
        marked.select_only(id);
        marked
    }

    fn bulk_of_first_two() -> MultiSelection<u32> {
        let mut marked = marked_from(1);
        marked.apply(2, SelectGesture::Toggle, &ROWS);
        marked
    }

    mod select_gesture {
        use super::*;

        #[rstest]
        #[case::none(|_: &App| Modifiers::none(), SelectGesture::Single)]
        #[case::shift(|_: &App| Modifiers::shift(), SelectGesture::Range)]
        #[case::secondary(|cx: &App| Modifiers::secondary_key(cx), SelectGesture::Toggle)]
        #[case::shift_with_secondary(
            |cx: &App| Modifiers { shift: true, ..Modifiers::secondary_key(cx) },
            SelectGesture::Range
        )]
        #[case::alt(|_: &App| Modifiers { alt: true, ..Modifiers::none() }, SelectGesture::Single)]
        fn follows_modifiers_with_shift_winning(
            #[case] modifiers: fn(&App) -> Modifiers,
            #[case] expected: SelectGesture,
        ) {
            in_test_app(move |cx| {
                let gesture = cx.update(|cx| SelectGesture::from_modifiers(&modifiers(cx), cx));

                assert_eq!(gesture, expected);
            });
        }
    }

    mod toggle {
        use super::*;

        #[test]
        fn adds_unmarked_row() {
            let mut marked = marked_from(1);

            marked.apply(3, SelectGesture::Toggle, &ROWS);

            assert_eq!(marked.ids(), [1, 3]);
        }

        #[test]
        fn removes_marked_row() {
            let mut marked = marked_from(1);
            marked.apply(3, SelectGesture::Toggle, &ROWS);

            marked.apply(1, SelectGesture::Toggle, &ROWS);

            assert_eq!(marked.ids(), [3]);
        }

        #[test]
        fn leaves_nothing_marked_when_only_row_toggled_off() {
            let mut marked = marked_from(2);

            marked.apply(2, SelectGesture::Toggle, &ROWS);

            assert!(marked.is_empty());
        }
    }

    mod range {
        use super::*;

        #[test]
        fn starts_at_row_toggled_last() {
            let mut marked = marked_from(1);
            marked.apply(3, SelectGesture::Toggle, &ROWS);

            marked.apply(5, SelectGesture::Range, &ROWS);

            assert_eq!(marked.ids(), [3, 4, 5]);
        }

        #[rstest]
        #[case::forward(2, 4, vec![2, 3, 4])]
        #[case::backward(4, 2, vec![2, 3, 4])]
        #[case::same_row(3, 3, vec![3])]
        #[case::whole_list(1, 6, ROWS.to_vec())]
        fn covers_anchor_to_target_in_either_direction(
            #[case] anchor: u32,
            #[case] target: u32,
            #[case] expected: Vec<u32>,
        ) {
            let mut marked = marked_from(anchor);

            marked.apply(target, SelectGesture::Range, &ROWS);

            assert_eq!(marked.ids(), expected);
        }

        #[test]
        fn spans_only_visible_rows_from_anchor_to_target() {
            let visible = [1, 3, 5, 6];
            let mut marked = marked_from(1);

            marked.apply(5, SelectGesture::Range, &visible);

            assert_eq!(marked.ids(), [1, 3, 5]);
        }

        #[test]
        fn replaces_marked_rows_instead_of_adding_to_them() {
            let mut marked = marked_from(6);
            marked.apply(2, SelectGesture::Toggle, &ROWS);

            marked.apply(3, SelectGesture::Range, &ROWS);

            assert_eq!(marked.ids(), [2, 3]);
        }

        #[test]
        fn repeated_ranges_measure_from_same_anchor() {
            let mut marked = marked_from(2);
            marked.apply(5, SelectGesture::Range, &ROWS);

            marked.apply(1, SelectGesture::Range, &ROWS);

            assert_eq!(marked.ids(), [1, 2]);
        }

        #[rstest]
        #[case::never_anchored(MultiSelection::default(), 4)]
        #[case::anchor_not_visible(marked_from(9), 4)]
        #[case::target_not_visible(marked_from(1), 9)]
        fn marks_only_target_without_usable_span(
            #[case] mut marked: MultiSelection<u32>,
            #[case] target: u32,
        ) {
            marked.apply(target, SelectGesture::Range, &ROWS);

            assert_eq!(marked.ids(), [target]);
        }
    }

    #[test]
    fn single_gesture_replaces_bulk_selection_with_clicked_row() {
        let mut marked = marked_from(1);
        marked.apply(4, SelectGesture::Range, &ROWS);

        marked.apply(6, SelectGesture::Single, &ROWS);

        assert_eq!(marked.ids(), [6]);
    }

    mod retain_visible {
        use super::*;

        #[test]
        fn drops_hidden_rows_keeping_order_of_rest() {
            let mut marked = marked_from(1);
            marked.apply(5, SelectGesture::Range, &ROWS);

            marked.retain_visible(&[5, 3, 1]);

            assert_eq!(marked.ids(), [1, 3, 5]);
        }

        #[test]
        fn forgets_hidden_anchor_so_next_range_starts_fresh() {
            let mut marked = marked_from(2);
            marked.apply(4, SelectGesture::Toggle, &ROWS);

            marked.retain_visible(&[1, 2, 3, 5, 6]);
            marked.apply(6, SelectGesture::Range, &ROWS);

            assert_eq!(marked.ids(), [6]);
        }

        #[test]
        fn keeps_visible_anchor() {
            let mut marked = marked_from(2);
            marked.apply(5, SelectGesture::Toggle, &ROWS);

            marked.retain_visible(&[2, 3, 4, 5]);
            marked.apply(3, SelectGesture::Range, &ROWS);

            assert_eq!(marked.ids(), [3, 4, 5]);
        }
    }

    #[test]
    fn clear_forgets_anchor_too() {
        let mut marked = marked_from(2);

        marked.clear();
        marked.apply(4, SelectGesture::Range, &ROWS);

        assert_eq!(marked.ids(), [4]);
    }

    mod bulk {
        use super::*;

        #[test]
        fn starts_at_two_marked_rows() {
            let mut marked = MultiSelection::default();
            let mut seen = vec![marked.is_bulk()];
            for id in [1, 2, 3] {
                marked.apply(id, SelectGesture::Toggle, &ROWS);
                seen.push(marked.is_bulk());
            }

            assert_eq!(seen, [false, false, true, true]);
        }

        #[rstest]
        #[case::single_selection_member(marked_from(1), 1, false)]
        #[case::bulk_member(bulk_of_first_two(), 1, true)]
        #[case::bulk_non_member(bulk_of_first_two(), 3, false)]
        fn contains_only_members_of_bulk_selection(
            #[case] marked: MultiSelection<u32>,
            #[case] id: u32,
            #[case] expected: bool,
        ) {
            assert_eq!(marked.bulk_contains(&id), expected);
        }
    }
}

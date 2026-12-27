use forge_types::{ActionId, TriggerInstanceId};

use crate::vocabulary::event_kinds;

pub const COMBO_FIELD: &str = "combo";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HotkeyEdge {
    Press,
    Release,
}

impl HotkeyEdge {
    pub(crate) fn kind_id(self) -> &'static str {
        match self {
            HotkeyEdge::Press => event_kinds::GLOBAL_PRESSED,
            HotkeyEdge::Release => event_kinds::GLOBAL_RELEASED,
        }
    }

    pub(crate) fn from_kind(kind_id: &str) -> Option<Self> {
        match kind_id {
            event_kinds::GLOBAL_PRESSED => Some(HotkeyEdge::Press),
            event_kinds::GLOBAL_RELEASED => Some(HotkeyEdge::Release),
            _ => None,
        }
    }

    pub fn opposite(self) -> Self {
        match self {
            HotkeyEdge::Press => HotkeyEdge::Release,
            HotkeyEdge::Release => HotkeyEdge::Press,
        }
    }
}

pub struct BindingHalf {
    pub instance_id: TriggerInstanceId,
    pub enabled: bool,
    pub action: Option<(ActionId, String)>,
}

pub struct BindingRow {
    pub key: TriggerInstanceId,
    pub combo: String,
    pub registered: bool,
    pub press: Option<BindingHalf>,
    pub release: Option<BindingHalf>,
}

impl BindingRow {
    pub fn half(&self, edge: HotkeyEdge) -> Option<&BindingHalf> {
        match edge {
            HotkeyEdge::Press => self.press.as_ref(),
            HotkeyEdge::Release => self.release.as_ref(),
        }
    }

    pub fn is_hold(&self) -> bool {
        self.press.is_some() && self.release.is_some()
    }

    pub fn is_release_edge(&self) -> bool {
        self.press.is_none() && self.release.is_some()
    }

    pub fn enabled(&self) -> bool {
        self.halves().all(|(_, half)| half.enabled)
    }

    pub fn halves(&self) -> impl Iterator<Item = (HotkeyEdge, &BindingHalf)> {
        [
            (HotkeyEdge::Press, self.press.as_ref()),
            (HotkeyEdge::Release, self.release.as_ref()),
        ]
        .into_iter()
        .filter_map(|(edge, half)| half.map(|half| (edge, half)))
    }

    pub fn primary_action(&self) -> Option<&(ActionId, String)> {
        self.press
            .as_ref()
            .or(self.release.as_ref())
            .and_then(|half| half.action.as_ref())
    }

    pub fn free_edge(&self) -> Option<HotkeyEdge> {
        match (self.press.is_some(), self.release.is_some()) {
            (true, false) => Some(HotkeyEdge::Release),
            (false, true) => Some(HotkeyEdge::Press),
            _ => None,
        }
    }
}

pub fn combo_keys(combo: &str) -> Vec<&str> {
    combo.split('+').filter(|part| !part.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn half(action: Option<&str>) -> BindingHalf {
        BindingHalf {
            instance_id: TriggerInstanceId::new(),
            enabled: true,
            action: action.map(|name| (ActionId::new(), name.to_owned())),
        }
    }

    fn row(press: Option<BindingHalf>, release: Option<BindingHalf>) -> BindingRow {
        let key = press
            .as_ref()
            .or(release.as_ref())
            .map(|half| half.instance_id)
            .expect("a row always carries at least one half");
        BindingRow {
            key,
            combo: "Ctrl+F1".to_owned(),
            registered: true,
            press,
            release,
        }
    }

    mod combo_keys {
        use super::*;

        #[rstest]
        #[case::three_tokens("Ctrl+Shift+F5", &["Ctrl", "Shift", "F5"])]
        #[case::single("A", &["A"])]
        #[case::trailing_plus("Ctrl+", &["Ctrl"])]
        #[case::empty("", &[])]
        fn splits_into_non_empty_caps(#[case] combo: &str, #[case] expected: &[&str]) {
            assert_eq!(combo_keys(combo), expected);
        }
    }

    mod binding_row {
        use super::*;

        #[rstest]
        #[case::press_only(row(Some(half(None)), None), (false, false, Some(HotkeyEdge::Release)))]
        #[case::release_only(row(None, Some(half(None))), (false, true, Some(HotkeyEdge::Press)))]
        #[case::both_halves(row(Some(half(None)), Some(half(None))), (true, false, None))]
        fn shape_sets_hold_release_edge_free_edge(
            #[case] row: BindingRow,
            #[case] expected: (bool, bool, Option<HotkeyEdge>),
        ) {
            assert_eq!(
                (row.is_hold(), row.is_release_edge(), row.free_edge()),
                expected
            );
        }

        #[rstest]
        #[case::hold_uses_press(
            row(Some(half(Some("Start"))), Some(half(Some("Stop")))),
            Some("Start")
        )]
        #[case::release_only_uses_release(row(None, Some(half(Some("Stop")))), Some("Stop"))]
        #[case::unlinked_press_not_backfilled(
            row(Some(half(None)), Some(half(Some("Stop")))),
            None
        )]
        fn primary_action_prefers_press_half(
            #[case] row: BindingRow,
            #[case] expected: Option<&str>,
        ) {
            assert_eq!(
                row.primary_action().map(|(_, name)| name.as_str()),
                expected
            );
        }
    }
}

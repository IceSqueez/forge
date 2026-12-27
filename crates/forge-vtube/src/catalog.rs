use std::sync::Arc;

use forge_platform_core::{CollectionRevisionSignal, CollectionRevisions};
use forge_types::RecoverRwLock;

use crate::client::VTubeClient;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VTubeChoice {
    pub(crate) value: String,
    pub(crate) label: String,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CatalogSignal(Arc<CollectionRevisionSignal>);

impl CatalogSignal {
    pub(crate) fn bump(&self) {
        self.0.bump();
    }

    pub(crate) fn revisions(&self) -> CollectionRevisions {
        self.0.subscribe()
    }
}

pub(crate) fn choice(value: &str, label: &str) -> Option<VTubeChoice> {
    (!value.is_empty()).then(|| VTubeChoice {
        value: value.to_owned(),
        label: if label.is_empty() { value } else { label }.to_owned(),
    })
}

impl VTubeClient {
    pub(crate) fn catalog_signal(&self) -> CatalogSignal {
        self.content.state.read_recover().signal.clone()
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    mod choice {
        use super::*;

        #[rstest]
        #[case::labelled("m-1", "Avatar", Some(("m-1", "Avatar")))]
        #[case::label_falls_back_to_value("h-1", "", Some(("h-1", "h-1")))]
        #[case::drops_row_without_value("", "Ghost", None)]
        fn builds_row(
            #[case] value: &str,
            #[case] label: &str,
            #[case] expected: Option<(&str, &str)>,
        ) {
            let expected = expected.map(|(value, label)| VTubeChoice {
                value: value.to_owned(),
                label: label.to_owned(),
            });

            assert_eq!(choice(value, label), expected);
        }
    }
}

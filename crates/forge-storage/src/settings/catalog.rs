use super::core_settings::CORE_SETTINGS;
use super::portability::SettingPortability;
use super::row::{RowClasses, SettingRow};
use super::spec::{SettingKey, SettingSpec};
use super::typed::is_valid_member;
use crate::StorageError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingSkip {
    Undeclared,
    NotPortable,
    Undecodable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsCatalog {
    specs: Vec<SettingSpec>,
}

impl SettingsCatalog {
    pub fn core() -> Self {
        Self {
            specs: CORE_SETTINGS.to_vec(),
        }
    }

    pub fn register(&mut self, specs: &[SettingSpec]) -> Result<(), StorageError> {
        for (position, spec) in specs.iter().enumerate() {
            let name = spec.key.name();
            let declared_here = specs[..position]
                .iter()
                .any(|earlier| earlier.key.name() == name);
            if declared_here || self.declares_name(name) {
                return Err(StorageError::DuplicateSettingSpec {
                    key: name.to_owned(),
                });
            }
        }
        self.specs.extend_from_slice(specs);
        Ok(())
    }

    #[cfg(feature = "test-support")]
    pub fn specs(&self) -> &[SettingSpec] {
        &self.specs
    }

    #[cfg(feature = "test-support")]
    pub fn spec_of(&self, stored_key: &str) -> Option<&SettingSpec> {
        self.find_spec(stored_key)
    }

    fn find_spec(&self, stored_key: &str) -> Option<&SettingSpec> {
        self.specs
            .iter()
            .find(|spec| matches!(spec.key, SettingKey::Exact(name) if name == stored_key))
            .or_else(|| {
                self.specs
                    .iter()
                    .filter(|spec| matches!(spec.key, SettingKey::Prefix(_)))
                    .filter(|spec| spec.key.matches(stored_key))
                    .max_by_key(|spec| spec.key.name().len())
            })
    }

    pub fn admit(&self, key: &str, value: &str) -> Result<SettingRow, SettingSkip> {
        let spec = self.find_spec(key).ok_or(SettingSkip::Undeclared)?;
        if let SettingKey::Prefix(prefix) = spec.key
            && !key.strip_prefix(prefix).is_some_and(is_valid_member)
        {
            return Err(SettingSkip::Undeclared);
        }
        if spec.portability != SettingPortability::Portable {
            return Err(SettingSkip::NotPortable);
        }
        if !spec.encoding.accepts(value) {
            return Err(SettingSkip::Undecodable);
        }
        Ok(SettingRow::new(
            key.to_owned(),
            value.to_owned(),
            RowClasses::from(spec),
        ))
    }

    fn declares_name(&self, name: &str) -> bool {
        self.specs.iter().any(|spec| spec.key.name() == name)
    }
}

#[cfg(test)]
mod tests {
    use super::super::core_settings::{THEME, TTS_ENGINE_PARAMS};
    use super::super::disclosure::SettingDisclosure;
    use super::super::spec::SettingEncoding::{Flag, Json, Text};
    use super::*;

    const EXTENSION_FLAG: SettingSpec = SettingSpec::exact(
        "extension.flag",
        Flag,
        SettingPortability::Portable,
        SettingDisclosure::Verbatim,
    );
    const EXTENSION_TEXT: SettingSpec = SettingSpec::exact(
        "extension.text",
        Text,
        SettingPortability::Portable,
        SettingDisclosure::Presence,
    );

    fn duplicate_key(result: Result<(), StorageError>) -> Option<String> {
        match result {
            Err(StorageError::DuplicateSettingSpec { key }) => Some(key),
            _ => None,
        }
    }

    mod register {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::exact_over_exact(SettingSpec::exact(
            THEME.name(),
            Text,
            SettingPortability::MachineLocal,
            SettingDisclosure::Withheld,
        ))]
        #[case::prefix_over_exact(SettingSpec::prefix(
            THEME.name(),
            Text,
            SettingPortability::Portable,
            SettingDisclosure::Verbatim,
        ))]
        #[case::exact_over_prefix(SettingSpec::exact(
            TTS_ENGINE_PARAMS.prefix(),
            Json,
            SettingPortability::Portable,
            SettingDisclosure::Verbatim,
        ))]
        fn rejects_name_declared_by_core(#[case] spec: SettingSpec) {
            let mut catalog = SettingsCatalog::core();

            let rejected = duplicate_key(catalog.register(&[spec]));

            assert_eq!(rejected.as_deref(), Some(spec.key.name()));
        }

        #[test]
        fn rejects_name_declared_by_earlier_registration() {
            let mut catalog = SettingsCatalog::core();
            catalog.register(&[EXTENSION_FLAG]).unwrap();

            let rejected = duplicate_key(catalog.register(&[EXTENSION_FLAG]));

            assert_eq!(rejected.as_deref(), Some("extension.flag"));
        }

        #[test]
        fn rejects_name_repeated_within_slice() {
            let mut catalog = SettingsCatalog::core();

            let rejected =
                duplicate_key(catalog.register(&[EXTENSION_TEXT, EXTENSION_FLAG, EXTENSION_FLAG]));

            assert_eq!(rejected.as_deref(), Some("extension.flag"));
        }

        #[test]
        fn declares_nothing_when_slice_is_rejected() {
            let mut catalog = SettingsCatalog::core();

            catalog
                .register(&[EXTENSION_TEXT, EXTENSION_FLAG, EXTENSION_FLAG])
                .unwrap_err();

            assert_eq!(catalog, SettingsCatalog::core());
        }
    }

    mod spec_of {
        use rstest::rstest;

        use super::*;

        fn layered_catalog() -> SettingsCatalog {
            let mut catalog = SettingsCatalog::core();
            catalog
                .register(&[
                    SettingSpec::prefix(
                        "ext.deep.",
                        Json,
                        SettingPortability::MachineLocal,
                        SettingDisclosure::Kind,
                    ),
                    SettingSpec::prefix(
                        "ext.",
                        Text,
                        SettingPortability::Portable,
                        SettingDisclosure::Verbatim,
                    ),
                    SettingSpec::exact(
                        "ext.deep.pinned",
                        Flag,
                        SettingPortability::Portable,
                        SettingDisclosure::Withheld,
                    ),
                ])
                .unwrap();
            catalog
        }

        #[rstest]
        #[case::exact("ext.deep.pinned", SettingKey::Exact("ext.deep.pinned"))]
        #[case::deep_prefix("ext.deep.other", SettingKey::Prefix("ext.deep."))]
        #[case::deep_prefix_itself("ext.deep.", SettingKey::Prefix("ext.deep."))]
        #[case::shallow_prefix("ext.deep", SettingKey::Prefix("ext."))]
        #[case::other_member("ext.other", SettingKey::Prefix("ext."))]
        fn resolves_most_specific_declaration(
            #[case] stored_key: &str,
            #[case] resolved: SettingKey,
        ) {
            assert_eq!(
                layered_catalog().spec_of(stored_key).map(|spec| spec.key),
                Some(resolved)
            );
        }

        #[rstest]
        #[case::prefix_without_separator("ext")]
        #[case::uppercase("EXT.other")]
        fn returns_none_for_undeclared_key(#[case] stored_key: &str) {
            assert_eq!(layered_catalog().spec_of(stored_key), None);
        }
    }

    mod admit {
        use rstest::rstest;

        use super::super::super::core_settings::AUDIO_OUTPUT_DEVICE_ID;
        use super::*;

        #[rstest]
        #[case::unknown_key("zz.undeclared", "tail", SettingSkip::Undeclared)]
        #[case::empty_prefix_member("tts.engine_params.", "{}", SettingSkip::Undeclared)]
        #[case::whitespace_in_prefix_member(
            "tts.engine_params.has space",
            "{}",
            SettingSkip::Undeclared
        )]
        #[case::machine_local_key(AUDIO_OUTPUT_DEVICE_ID.name(), "speakers", SettingSkip::NotPortable)]
        #[case::value_spec_cannot_decode("extension.flag", "maybe", SettingSkip::Undecodable)]
        fn refuses_with_reason(
            #[case] key: &str,
            #[case] value: &str,
            #[case] reason: SettingSkip,
        ) {
            let mut catalog = SettingsCatalog::core();
            catalog.register(&[EXTENSION_FLAG]).unwrap();

            assert_eq!(catalog.admit(key, value).map(|_| ()), Err(reason));
        }

        #[test]
        fn classifies_key_after_registration() {
            let mut catalog = SettingsCatalog::core();
            catalog.register(&[EXTENSION_TEXT]).unwrap();

            assert_eq!(
                catalog
                    .admit(EXTENSION_TEXT.key.name(), "nova")
                    .map(|row| row.classes()),
                Ok(RowClasses {
                    portability: SettingPortability::Portable,
                    disclosure: SettingDisclosure::Presence,
                })
            );
        }
    }
}

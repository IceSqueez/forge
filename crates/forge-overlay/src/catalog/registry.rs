use std::collections::BTreeMap;
use std::fmt;

use crate::catalog::descriptor::{OverlayConfig, OverlayKindDescriptor};
use crate::config::{effective_overlay_config, validate_overlay_config};
use crate::error::OverlayError;
#[cfg(feature = "test-support")]
use crate::metrics::StyleGuard;

#[derive(Default)]
pub struct OverlayKindRegistry {
    descriptors: BTreeMap<String, Box<dyn OverlayKindDescriptor>>,
}

impl fmt::Debug for OverlayKindRegistry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_set()
            .entries(self.descriptors.keys())
            .finish()
    }
}

impl OverlayKindRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(
        &mut self,
        descriptor: Box<dyn OverlayKindDescriptor>,
    ) -> Result<(), OverlayError> {
        let id = descriptor.id().to_owned();
        if self.descriptors.contains_key(&id) {
            return Err(OverlayError::DuplicateKind(id));
        }
        self.descriptors.insert(id, descriptor);
        Ok(())
    }

    pub fn get(&self, kind_id: &str) -> Option<&dyn OverlayKindDescriptor> {
        self.descriptors.get(kind_id).map(|b| b.as_ref())
    }

    pub fn all(&self) -> impl Iterator<Item = &dyn OverlayKindDescriptor> {
        self.descriptors.values().map(|b| b.as_ref())
    }

    #[cfg(feature = "test-support")]
    pub fn style_guards(&self) -> Vec<StyleGuard> {
        self.all()
            .filter_map(|descriptor| {
                let sizing = descriptor.sizing()?;
                Some(StyleGuard::of(
                    descriptor.id(),
                    descriptor.style_declarations(),
                    sizing,
                ))
            })
            .collect()
    }

    pub fn effective_config(
        &self,
        kind_id: &str,
        stored: &OverlayConfig,
    ) -> Result<OverlayConfig, OverlayError> {
        self.get(kind_id)
            .map(|d| effective_overlay_config(d, stored))
            .ok_or_else(|| OverlayError::UnknownKind(kind_id.to_owned()))
    }

    pub fn validate_stored(
        &self,
        kind_id: &str,
        stored: &OverlayConfig,
    ) -> Result<(), OverlayError> {
        let descriptor = self
            .get(kind_id)
            .ok_or_else(|| OverlayError::UnknownKind(kind_id.to_owned()))?;
        validate_overlay_config(descriptor, &effective_overlay_config(descriptor, stored))
    }
}

#[cfg(test)]
mod tests {
    use crate::catalog::descriptor::{DeliveryDisposition, SectionedField};
    use forge_types::{MessageCode, Variant};

    use super::*;
    use crate::config::POSITION;
    use crate::files::assets::PageAssets;
    use crate::kinds::chat;
    use crate::render::preview::{PreviewComposition, PreviewShape, compose};

    const STUB_KEY: &str = "stub.key";

    struct StubKind {
        id: &'static str,
        label: MessageCode,
    }

    impl OverlayKindDescriptor for StubKind {
        fn id(&self) -> &str {
            self.id
        }

        fn label(&self) -> MessageCode {
            self.label.clone()
        }

        fn summary(&self) -> MessageCode {
            self.label.clone()
        }

        fn icon_name(&self) -> &str {
            ""
        }

        fn delivery_disposition(&self) -> DeliveryDisposition {
            DeliveryDisposition::Transient
        }

        fn order_sensitive(&self) -> bool {
            false
        }

        fn config_schema_version(&self) -> u32 {
            1
        }

        fn default_config(&self) -> OverlayConfig {
            OverlayConfig::from([(STUB_KEY.to_owned(), Variant::Int(7))])
        }

        fn config_fields(&self) -> Vec<SectionedField> {
            Vec::new()
        }

        fn preview(
            &self,
            config: &OverlayConfig,
            _: forge_types::NamesLanguage,
        ) -> PreviewComposition {
            compose(PreviewShape::Strip, None, config)
        }
        fn page_assets(&self) -> PageAssets {
            PageAssets {
                markup: "",
                style: "",
                behavior: "",
            }
        }
    }

    const FIRST_LABEL: MessageCode = MessageCode::from_static("probe", "first");
    const SECOND_LABEL: MessageCode = MessageCode::from_static("probe", "second");

    fn stub(id: &'static str, label: MessageCode) -> Box<dyn OverlayKindDescriptor> {
        Box::new(StubKind { id, label })
    }

    fn builtin() -> OverlayKindRegistry {
        let mut registry = OverlayKindRegistry::new();
        crate::kinds::register_builtin_kinds(&mut registry).expect("builtin kinds register");
        registry
    }

    fn chat_config(entries: &[(&str, Variant)]) -> OverlayConfig {
        entries
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect()
    }

    fn text(value: &str) -> Variant {
        Variant::String(value.to_owned())
    }

    mod register {
        use super::*;

        #[test]
        fn rejects_duplicate_id() {
            let mut registry = OverlayKindRegistry::new();
            registry.register(stub("dup", FIRST_LABEL)).expect("first");

            let err = registry
                .register(stub("dup", SECOND_LABEL))
                .expect_err("a second descriptor claiming a taken id must be rejected");

            assert!(
                matches!(&err, OverlayError::DuplicateKind(id) if id == "dup"),
                "unexpected error: {err:?}"
            );
        }

        #[test]
        fn keeps_incumbent_when_duplicate_is_rejected() {
            let mut registry = OverlayKindRegistry::new();
            registry.register(stub("dup", FIRST_LABEL)).expect("first");
            registry
                .register(stub("dup", SECOND_LABEL))
                .expect_err("duplicate");

            assert_eq!(
                registry.get("dup").expect("still registered").label(),
                FIRST_LABEL
            );
        }
    }

    mod effective_config {
        use super::*;

        #[test]
        fn resolves_registered_kind() {
            let mut registry = OverlayKindRegistry::new();
            registry
                .register(stub("known", FIRST_LABEL))
                .expect("register");
            let stored = OverlayConfig::from([(STUB_KEY.to_owned(), Variant::Int(9))]);

            let effective = registry
                .effective_config("known", &stored)
                .expect("a registered kind resolves");

            assert_eq!(effective.get(STUB_KEY), Some(&Variant::Int(9)));
        }

        #[test]
        fn errors_when_kind_unregistered() {
            let registry = OverlayKindRegistry::new();

            let err = registry
                .effective_config("vendor.unshipped", &OverlayConfig::new())
                .expect_err("an unregistered kind must not silently return the stored config");

            assert!(
                matches!(&err, OverlayError::UnknownKind(id) if id == "vendor.unshipped"),
                "unexpected error: {err:?}"
            );
        }
    }

    mod validate_stored {
        use super::*;

        #[test]
        fn errors_when_kind_unregistered() {
            let err = builtin()
                .validate_stored("overlay.vendor_unshipped", &OverlayConfig::new())
                .expect_err("an unregistered look cannot be validated");

            assert!(
                matches!(&err, OverlayError::UnknownKind(id) if id == "overlay.vendor_unshipped"),
                "unexpected error: {err:?}"
            );
        }

        #[test]
        fn accepts_sparse_config() {
            assert!(
                builtin()
                    .validate_stored(chat::KIND_ID, &OverlayConfig::new())
                    .is_ok()
            );
        }

        #[test]
        fn rejects_invalid_stored_value() {
            let stored = chat_config(&[(POSITION, text("middle"))]);

            assert!(matches!(
                builtin().validate_stored(chat::KIND_ID, &stored),
                Err(OverlayError::UnknownChoice { key, .. }) if key == POSITION
            ));
        }

        #[test]
        fn accepts_legacy_hex_accent() {
            use crate::config::ACCENT;

            let stored = chat_config(&[(ACCENT, text("#102030"))]);

            assert!(builtin().validate_stored(chat::KIND_ID, &stored).is_ok());
        }

        #[test]
        fn judges_unknown_legacy_accent_as_split_color() {
            use crate::config::{ACCENT, ACCENT_SPLIT_KEYS};

            let stored = chat_config(&[(ACCENT, text("teal"))]);

            assert!(matches!(
                builtin().validate_stored(chat::KIND_ID, &stored),
                Err(OverlayError::UnknownChoice { key, value })
                    if ACCENT_SPLIT_KEYS.contains(&key.as_str()) && value == "teal"
            ));
        }
    }
}

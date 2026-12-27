pub mod alert;
pub mod blank;
pub mod card;
pub mod chat;
pub mod frame;
pub mod goal;
pub mod latest;
pub mod ticker;

use crate::catalog::registry::OverlayKindRegistry;
use crate::error::OverlayError;

pub fn register_builtin_kinds(reg: &mut OverlayKindRegistry) -> Result<(), OverlayError> {
    reg.register(Box::new(alert::AlertOverlayKind))?;
    reg.register(Box::new(blank::BlankOverlayKind))?;
    reg.register(Box::new(card::CardOverlayKind))?;
    reg.register(Box::new(chat::ChatOverlayKind))?;
    reg.register(Box::new(frame::FrameOverlayKind))?;
    reg.register(Box::new(goal::GoalOverlayKind))?;
    reg.register(Box::new(latest::LatestOverlayKind))?;
    reg.register(Box::new(ticker::TickerOverlayKind))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::catalog::descriptor::{OverlayConfig, OverlayKindDescriptor};
    use crate::config::{effective_overlay_config, validate_overlay_config};

    const BUILTIN_IDS: &[&str] = &[
        "overlay.alert",
        "overlay.blank",
        "overlay.card",
        "overlay.chat",
        "overlay.frame",
        "overlay.goal",
        "overlay.latest",
        "overlay.ticker",
    ];

    fn registry() -> OverlayKindRegistry {
        let mut reg = OverlayKindRegistry::new();
        register_builtin_kinds(&mut reg).expect("register the builtin kinds");
        reg
    }

    mod builtin {
        use super::*;

        #[test]
        fn registers_exactly_stored_kind_ids() {
            let registered: BTreeSet<String> =
                registry().all().map(|d| d.id().to_owned()).collect();
            let expected: BTreeSet<String> =
                BUILTIN_IDS.iter().map(|id| (*id).to_owned()).collect();

            assert_eq!(registered, expected);
        }

        #[test]
        fn default_config_passes_validation() {
            for descriptor in registry().all() {
                validate_overlay_config(descriptor, &descriptor.default_config()).unwrap_or_else(
                    |e| panic!("the {} default config is invalid: {e}", descriptor.id()),
                );
            }
        }

        fn declared_and_defaulted(
            descriptor: &dyn OverlayKindDescriptor,
        ) -> (BTreeSet<String>, BTreeSet<String>) {
            let declared = descriptor
                .config_fields()
                .iter()
                .map(|f| f.field.key().to_owned())
                .collect();
            let defaulted = descriptor.default_config().into_keys().collect();
            (declared, defaulted)
        }

        #[test]
        fn defaults_no_undeclared_key() {
            for descriptor in registry().all() {
                let (declared, defaulted) = declared_and_defaulted(descriptor);
                let undeclared: Vec<&String> = defaulted.difference(&declared).collect();

                assert!(
                    undeclared.is_empty(),
                    "{} defaults {undeclared:?}, which no form field offers",
                    descriptor.id()
                );
            }
        }

        #[test]
        fn defaults_every_declared_key() {
            for descriptor in registry().all() {
                let (declared, defaulted) = declared_and_defaulted(descriptor);
                let undefaulted: Vec<&String> = declared.difference(&defaulted).collect();

                assert!(
                    undefaulted.is_empty(),
                    "{} leaves {undefaulted:?} without a default",
                    descriptor.id()
                );
            }
        }

        #[test]
        fn visual_looks_preview_in_unique_shapes() {
            let reg = registry();
            let mut shapes = Vec::new();

            for descriptor in reg.all().filter(|descriptor| descriptor.has_visual_page()) {
                let shape = descriptor
                    .preview(
                        &effective_overlay_config(descriptor, &OverlayConfig::new()),
                        forge_types::NamesLanguage::En,
                    )
                    .shape;
                if let Some((other, _)) = shapes.iter().find(|(_, drawn)| *drawn == shape) {
                    panic!(
                        "{} previews as the same {shape:?} as {other}",
                        descriptor.id()
                    );
                }
                shapes.push((descriptor.id().to_owned(), shape));
            }
        }
    }
}

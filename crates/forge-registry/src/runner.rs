use crate::step_card::StepCardDetail;
use async_trait::async_trait;
use forge_types::{ArgStack, IntegrationId, SubActionConfig, SubActionTelemetry};

use crate::category::{StepExposure, SubActionCategory};
use crate::config_problem::ConfigProblem;
use crate::declared_config::{ConfigSpec, Interpolation};
use crate::error::RegistryError;
use crate::form::FormField;
use crate::references::ReferenceField;
use crate::refinement::FormRefinement;
use crate::run_context::RunContext;
use crate::scope_io::SubActionIo;

pub trait StepCatalogEntry {
    fn category(&self) -> SubActionCategory;
    fn exposure(&self) -> StepExposure {
        StepExposure::of_category(self.category())
    }
    fn label(&self) -> &str;
    fn summary(&self) -> &str;
    fn search_text(&self) -> &str;
    fn icon_name(&self) -> &str;
    fn card_detail(&self, _config: &SubActionConfig) -> Option<StepCardDetail> {
        None
    }
}

#[async_trait]
pub trait SubActionRunner: StepCatalogEntry + Send + Sync {
    fn id(&self) -> &str;
    fn config_spec(&self) -> Option<ConfigSpec> {
        None
    }
    fn check_config(
        &self,
        _config: &SubActionConfig,
        _interpolation: Interpolation<'_>,
    ) -> Result<(), ConfigProblem> {
        Ok(())
    }
    fn default_config(&self) -> SubActionConfig {
        self.config_spec()
            .map(|spec| spec.default_config())
            .unwrap_or_default()
    }
    fn config_fields(&self) -> Vec<FormField> {
        self.config_spec()
            .map(|spec| spec.form_fields())
            .unwrap_or_default()
    }
    fn config_refinement(&self) -> Option<FormRefinement> {
        None
    }
    fn declared_references(&self) -> Vec<ReferenceField> {
        Vec::new()
    }
    fn validate_config(&self, config: &SubActionConfig) -> Result<(), RegistryError> {
        validate_declared_config(self, config, Interpolation::Deferred)
            .map_err(RegistryError::InvalidConfig)
    }
    fn checks_config_while_editing(&self) -> bool {
        self.config_spec().is_some()
    }
    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>);
    fn scope_io(&self) -> SubActionIo {
        SubActionIo::default()
    }
    fn targeted_integration(
        &self,
        _config: &SubActionConfig,
        _arg_stack: &ArgStack,
    ) -> Option<IntegrationId> {
        None
    }
}

pub fn validate_declared_config<R: SubActionRunner + ?Sized>(
    runner: &R,
    config: &SubActionConfig,
    interpolation: Interpolation<'_>,
) -> Result<(), ConfigProblem> {
    let Some(spec) = runner.config_spec() else {
        return Ok(());
    };
    spec.validate(config, interpolation)?;
    runner.check_config(config, interpolation)
}

#[cfg(test)]
mod tests {
    use forge_types::Variant;
    use rstest::rstest;

    use super::*;
    use crate::config_problem::{ConfigReason, ValueBounds};
    use crate::declared_fields::{IntegerEditor, IntegerField};

    const LIMIT: IntegerField = IntegerField {
        key: "limit",
        label: "Limit",
        editor: IntegerEditor::Number,
        default: 3,
        bounds: ValueBounds {
            min: Some(1),
            max: Some(5),
        },
    };

    struct DeclaringRunner {
        spec: Option<ConfigSpec>,
    }

    const DECLARING: DeclaringRunner = DeclaringRunner {
        spec: Some(ConfigSpec::new(&[&LIMIT])),
    };
    const UNDECLARED: DeclaringRunner = DeclaringRunner { spec: None };

    fn cross_check_problem() -> ConfigProblem {
        ConfigProblem::whole(crate::config_messages::invalid_id())
    }

    impl StepCatalogEntry for DeclaringRunner {
        fn category(&self) -> SubActionCategory {
            SubActionCategory::Util
        }
        fn label(&self) -> &str {
            "Declaring"
        }
        fn summary(&self) -> &str {
            ""
        }
        fn search_text(&self) -> &str {
            ""
        }
        fn icon_name(&self) -> &str {
            "bolt"
        }
    }

    #[async_trait]
    impl SubActionRunner for DeclaringRunner {
        fn id(&self) -> &str {
            "test.declaring"
        }
        fn config_spec(&self) -> Option<ConfigSpec> {
            self.spec
        }
        fn check_config(
            &self,
            config: &SubActionConfig,
            _interpolation: Interpolation<'_>,
        ) -> Result<(), ConfigProblem> {
            match config.get("limit") {
                Some(Variant::Int(4)) => Err(cross_check_problem()),
                _ => Ok(()),
            }
        }
        async fn execute(
            &self,
            _config: &SubActionConfig,
            _ctx: &RunContext<'_>,
        ) -> (SubActionTelemetry, Option<ArgStack>) {
            unreachable!("config checks never execute the step")
        }
    }

    fn limit(value: Variant) -> SubActionConfig {
        SubActionConfig::from([("limit".to_owned(), value)])
    }

    mod validate_declared_config {
        use super::*;

        #[rstest]
        #[case::field_within_bounds(Variant::Int(3), Ok(()))]
        #[case::cross_check_refusal(Variant::Int(4), Err(cross_check_problem()))]
        #[case::field_out_of_bounds(
            Variant::Int(9),
            Err(ConfigProblem::field("limit", ConfigReason::OutOfRange(LIMIT.bounds)))
        )]
        fn runs_cross_check_only_after_every_field_passes(
            #[case] value: Variant,
            #[case] expected: Result<(), ConfigProblem>,
        ) {
            assert_eq!(
                validate_declared_config(&DECLARING, &limit(value), Interpolation::Deferred),
                expected
            );
        }

        #[test]
        fn accepts_any_config_when_runner_declares_no_spec() {
            assert_eq!(
                validate_declared_config(
                    &UNDECLARED,
                    &limit(Variant::Int(4)),
                    Interpolation::Deferred
                ),
                Ok(())
            );
        }
    }

    mod validate_config {
        use super::*;

        #[test]
        fn wraps_declared_problem_as_invalid_config() {
            let refused = DECLARING.validate_config(&limit(Variant::Int(0)));

            assert!(
                matches!(
                    &refused,
                    Err(RegistryError::InvalidConfig(problem))
                        if *problem == ConfigProblem::field("limit", ConfigReason::OutOfRange(LIMIT.bounds))
                ),
                "{refused:?}"
            );
        }

        #[test]
        fn defers_template_value() {
            assert!(
                DECLARING
                    .validate_config(&limit(Variant::String("%anything%".to_owned())))
                    .is_ok()
            );
        }
    }

    mod declared_spec {
        use super::*;

        #[rstest]
        #[case::declared(&DECLARING, limit(Variant::Int(3)))]
        #[case::undeclared(&UNDECLARED, SubActionConfig::new())]
        fn default_config_holds_declared_field_defaults(
            #[case] runner: &DeclaringRunner,
            #[case] expected: SubActionConfig,
        ) {
            assert_eq!(runner.default_config(), expected);
        }

        #[rstest]
        #[case::declared(&DECLARING, 1)]
        #[case::undeclared(&UNDECLARED, 0)]
        fn config_fields_list_declared_fields(
            #[case] runner: &DeclaringRunner,
            #[case] expected: usize,
        ) {
            assert_eq!(runner.config_fields().len(), expected);
        }

        #[rstest]
        #[case::declared(&DECLARING, true)]
        #[case::undeclared(&UNDECLARED, false)]
        fn checks_config_while_editing_only_with_declared_spec(
            #[case] runner: &DeclaringRunner,
            #[case] expected: bool,
        ) {
            assert_eq!(runner.checks_config_while_editing(), expected);
        }
    }
}

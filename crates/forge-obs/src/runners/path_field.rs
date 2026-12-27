use forge_registry::{ConfigProblem, ConfigReason, PickedTextField, TypedField};
use forge_types::{ArgStack, SubActionConfig, Variant};

use crate::vocabulary::messages;

const HOME_PREFIX: char = '~';
const PARENT_SEGMENT: &str = "..";
const VARIABLE_DELIMITER: char = '%';

fn template_of<'a>(field: &PickedTextField, config: &'a SubActionConfig) -> &'a str {
    match config.get(field.key) {
        Some(Variant::String(text)) => text,
        _ => field.default,
    }
}

fn has_parent_segment(path: &str) -> bool {
    path.split(['/', '\\'])
        .any(|segment| segment == PARENT_SEGMENT)
}

fn is_rooted(path: &str) -> bool {
    path.starts_with(['/', '\\']) || path.as_bytes().get(1) == Some(&b':')
}

fn refuse(field: &PickedTextField, message: forge_types::MessageRef) -> ConfigProblem {
    ConfigProblem::field(field.key, ConfigReason::Coded(message))
}

pub(crate) fn check_template(
    field: &PickedTextField,
    config: &SubActionConfig,
) -> Result<(), ConfigProblem> {
    if template_of(field, config)
        .trim_start()
        .starts_with(HOME_PREFIX)
    {
        return Err(refuse(field, messages::path_home_relative()));
    }
    Ok(())
}

pub(crate) fn read_path(
    field: &PickedTextField,
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<String, ConfigProblem> {
    check_template(field, config)?;
    let resolved = field.read(config, args)?;
    let template = template_of(field, config);
    if resolved != template {
        let escapes_by_parent = has_parent_segment(&resolved) && !has_parent_segment(template);
        let escapes_by_root = template.starts_with(VARIABLE_DELIMITER) && is_rooted(&resolved);
        if escapes_by_parent || escapes_by_root {
            return Err(refuse(field, messages::path_escapes_template()));
        }
    }
    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use forge_registry::TextPicker;
    use rstest::rstest;

    use super::*;

    const PATH: PickedTextField = PickedTextField {
        key: "path",
        label: "Path",
        picker: TextPicker::File,
        default: "",
        required: false,
    };

    fn config_with(template: &str) -> SubActionConfig {
        let mut config = SubActionConfig::new();
        config.insert(PATH.key.to_owned(), Variant::String(template.to_owned()));
        config
    }

    fn resolve(template: &str, value: &str) -> Result<String, ConfigProblem> {
        let args = ArgStack::new().set("v".to_owned(), Variant::String(value.to_owned()));
        read_path(&PATH, &config_with(template), &args)
    }

    fn refusal_name(problem: &ConfigProblem) -> &str {
        assert_eq!(problem.field.as_deref(), Some(PATH.key));
        let ConfigReason::Coded(message) = &problem.reason else {
            panic!("expected a coded refusal");
        };
        message.code().name()
    }

    mod check_template {
        use super::*;

        #[rstest]
        #[case::tilde_slash("~/clips")]
        #[case::padded("  ~/clips")]
        #[case::bare_tilde("~")]
        fn refuses_home_relative_template(#[case] template: &str) {
            let problem = check_template(&PATH, &config_with(template)).unwrap_err();
            assert_eq!(refusal_name(&problem), "path_home_relative");
        }

        #[test]
        fn accepts_inner_tilde() {
            assert!(check_template(&PATH, &config_with("/mnt/~clips")).is_ok());
        }
    }

    mod read_path {
        use super::*;

        #[test]
        fn refuses_home_relative_template_before_resolving() {
            let problem = resolve("~/%v%", "clips").unwrap_err();

            assert_eq!(refusal_name(&problem), "path_home_relative");
        }

        #[rstest]
        #[case::parent_segment("/clips/%v%", "../secrets")]
        #[case::nested_parent_segments("/clips/%v%", "a/../../secrets")]
        #[case::windows_parent_segment(r"C:\clips\%v%", r"..\secrets")]
        #[case::bare_parent("/clips/%v%", "..")]
        fn refuses_parent_segment_from_variable(#[case] template: &str, #[case] value: &str) {
            let problem = resolve(template, value).unwrap_err();
            assert_eq!(refusal_name(&problem), "path_escapes_template");
        }

        #[rstest]
        #[case::unix_root("/etc")]
        #[case::unc_share(r"\\server\share")]
        #[case::windows_drive(r"C:\Windows")]
        #[case::windows_drive_forward_slash("C:/Windows")]
        fn refuses_root_from_leading_variable(#[case] value: &str) {
            let problem = resolve("%v%/clips", value).unwrap_err();
            assert_eq!(refusal_name(&problem), "path_escapes_template");
        }

        #[rstest]
        #[case::plain_name("/clips/%v%", "stream-01", "/clips/stream-01")]
        #[case::inner_dots("/clips/%v%", "a..b", "/clips/a..b")]
        #[case::leading_slash("/clips/%v%", "/nested", "/clips//nested")]
        #[case::relative_template("%v%/clips", "relative", "relative/clips")]
        fn resolves_contained_path(
            #[case] template: &str,
            #[case] value: &str,
            #[case] expected: &str,
        ) {
            assert_eq!(resolve(template, value).unwrap(), expected);
        }

        #[rstest]
        #[case::literal_parent("/clips/../archive", "ignored", "/clips/../archive")]
        #[case::leading_parent("../clips/%v%", "stream", "../clips/stream")]
        #[case::leading_parent_with_variable_parent("../clips/%v%", "../more", "../clips/../more")]
        fn keeps_authored_parent_segment(
            #[case] template: &str,
            #[case] value: &str,
            #[case] expected: &str,
        ) {
            assert_eq!(resolve(template, value).unwrap(), expected);
        }
    }
}

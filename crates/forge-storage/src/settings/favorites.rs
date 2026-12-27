pub fn rename_favorite_ids(
    stored: &str,
    current_of: &dyn Fn(&str) -> Option<String>,
) -> Option<String> {
    let mut ids: Vec<String> = serde_json::from_str(stored).ok()?;
    let mut renamed = false;
    for id in &mut ids {
        if let Some(current) = current_of(id) {
            *id = current;
            renamed = true;
        }
    }
    if !renamed {
        return None;
    }
    serde_json::to_string(&ids).ok()
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn current_of(id: &str) -> Option<String> {
        (id == "obs.scenes.switch_current").then(|| "obs.scene.switch_current".to_owned())
    }

    mod rename_favorite_ids {
        use super::*;

        #[rstest]
        #[case::middle_of_list(
            r#"["core.logic.wait","obs.scenes.switch_current","core.log.write"]"#,
            r#"["core.logic.wait","obs.scene.switch_current","core.log.write"]"#
        )]
        #[case::padded_list(
            r#"[ "obs.scenes.switch_current" ]"#,
            r#"["obs.scene.switch_current"]"#
        )]
        fn rewrites_retired_id(#[case] stored: &str, #[case] expected: &str) {
            assert_eq!(
                rename_favorite_ids(stored, &current_of).as_deref(),
                Some(expected)
            );
        }

        #[rstest]
        #[case::current_ids(r#"["core.logic.wait","obs.scene.switch_current"]"#)]
        #[case::empty_list("[]")]
        #[case::empty_string("")]
        #[case::not_json("not json")]
        #[case::object(r#"{"obs.scenes.switch_current":true}"#)]
        #[case::non_string_member(r#"["obs.scenes.switch_current",7]"#)]
        fn returns_none_when_no_rewrite_needed(#[case] stored: &str) {
            assert_eq!(rename_favorite_ids(stored, &current_of), None);
        }
    }
}

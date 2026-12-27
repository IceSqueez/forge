use forge_storage::Language;

const EN_FTL: &str = include_str!("../locales/en/actions.ftl");
const UK_FTL: &str = include_str!("../locales/uk/actions.ftl");

pub const fn locale_fragment(lang: Language) -> &'static str {
    match lang {
        Language::En => EN_FTL,
        Language::Uk => UK_FTL,
    }
}

#[cfg(test)]
mod tests {
    mod step_count_copy {
        use forge_components::{TrArgs, tr_lookup};
        use forge_storage::Language;
        use rstest::rstest;

        use crate::test_support::install_language;

        #[derive(Clone, Copy)]
        enum Counter {
            TreeRow,
            StepList,
            Picker,
        }

        impl Counter {
            fn key(self) -> &'static str {
                match self {
                    Self::TreeRow => "action_editor_sub_count",
                    Self::StepList => "action_editor_sub_actions_count",
                    Self::Picker => "action_editor_picker_sub_count",
                }
            }

            fn lead(self) -> &'static str {
                match self {
                    Self::Picker => "· ",
                    Self::TreeRow | Self::StepList => "",
                }
            }

            fn shown(self, count: i64) -> String {
                let args = TrArgs::new().set("count", count);
                tr_lookup(self.key(), Some(&args))
                    .replace(forge_ui_base::test_support::FORMAT_ISOLATES, "")
            }
        }

        #[rstest]
        #[case::en_zero(Language::En, 0, "0 steps")]
        #[case::en_one(Language::En, 1, "1 step")]
        #[case::en_two(Language::En, 2, "2 steps")]
        #[case::en_twenty_one(Language::En, 21, "21 steps")]
        #[case::uk_zero(Language::Uk, 0, "0 кроків")]
        #[case::uk_one(Language::Uk, 1, "1 крок")]
        #[case::uk_few(Language::Uk, 2, "2 кроки")]
        #[case::uk_many(Language::Uk, 5, "5 кроків")]
        #[case::uk_teen(Language::Uk, 11, "11 кроків")]
        #[case::uk_twenty_one(Language::Uk, 21, "21 крок")]
        fn picks_plural_form(
            #[case] lang: Language,
            #[case] count: i64,
            #[case] expected: &str,
            #[values(Counter::TreeRow, Counter::StepList, Counter::Picker)] counter: Counter,
        ) {
            install_language(lang);

            assert_eq!(
                counter.shown(count),
                format!("{}{expected}", counter.lead())
            );
        }
    }
}

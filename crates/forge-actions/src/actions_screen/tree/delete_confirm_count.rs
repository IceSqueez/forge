use super::*;

impl ActionTree {
    pub(super) fn load_delete_scheduled_count(&mut self, id: ActionId, cx: &mut Context<Self>) {
        self.delete_scheduled_count = None;
        let Some(repo) = self.scheduled_runs.as_ref().map(Arc::clone) else {
            return;
        };
        forge_ui_base::run_async(
            &self.deps.rt_handle,
            async move { repo.count_pending_for_action(id).await },
            move |this, result, cx| {
                if let Ok(count) = result {
                    this.delete_scheduled_count = Some((id, count));
                    cx.notify();
                }
            },
            cx,
        );
    }

    pub(super) fn delete_scheduled_note(&self, id: ActionId) -> Option<String> {
        match self.delete_scheduled_count {
            Some((counted, count)) if counted == id && count > 0 => Some(tr!(
                "actions_delete_scheduled_runs",
                count = i64::try_from(count).unwrap_or(i64::MAX)
            )),
            Some((counted, _)) if counted == id => None,
            _ if self.scheduled_runs.is_some() => {
                Some(tr!("actions_delete_scheduled_runs_unknown"))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use forge_storage::Language;

    use crate::test_support::install_language;

    fn scheduled_runs_sentence(language: Language, count: i64) -> String {
        install_language(language);
        forge_components::tr!("actions_delete_scheduled_runs", count = count)
            .replace(crate::test_support::FORMAT_ISOLATES, "")
    }

    #[rstest::rstest]
    #[case::uk_one(Language::Uk, 1, "Також буде скасовано 1 її запланований запуск.")]
    #[case::uk_few(Language::Uk, 2, "Також буде скасовано 2 її заплановані запуски.")]
    #[case::uk_many(Language::Uk, 5, "Також буде скасовано 5 її запланованих запусків.")]
    #[case::en_one(Language::En, 1, "Its 1 pending scheduled run will be cancelled too.")]
    #[case::en_other(Language::En, 2, "Its 2 pending scheduled runs will be cancelled too.")]
    fn scheduled_runs_sentence_picks_plural_form(
        #[case] language: Language,
        #[case] count: i64,
        #[case] expected: &str,
    ) {
        assert_eq!(scheduled_runs_sentence(language, count), expected);
    }
}

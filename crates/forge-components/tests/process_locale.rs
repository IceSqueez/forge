#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]

use forge_types::RecoverMutex;
use rstest::rstest;
use std::sync::mpsc;
use std::sync::{Mutex, MutexGuard};

use forge_components::{
    CatalogLanguage, ClockStyle, DateFormatChoice, DisplayFormats, FirstWeekday,
    active_display_formats, fmt_number, install_display_formats, install_process_display_formats,
    install_process_language, install_thread_language, resolve_in_language, tr, tr_find_warned,
};

static PROCESS_STATE: Mutex<()> = Mutex::new(());

const KIT_KEY: &str = "widget_save_saving";

type Localized = (String, String);

fn serialized() -> MutexGuard<'static, ()> {
    PROCESS_STATE.lock_recover()
}

fn localized() -> Localized {
    (tr!(KIT_KEY), fmt_number(1234.5, 1))
}

fn expected(language: CatalogLanguage) -> Localized {
    let (text, number) = match language {
        CatalogLanguage::En => ("Saving...", "1,234.5"),
        CatalogLanguage::Uk => ("Збереження...", "1 234,5"),
    };
    (text.to_owned(), number.to_owned())
}

fn on_std_thread<T: Send + 'static>(body: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::spawn(body).join().unwrap()
}

fn on_tokio_worker<T: Send + 'static>(body: impl FnOnce() -> T + Send + 'static) -> T {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .build()
        .unwrap();
    runtime
        .block_on(runtime.spawn(async move { body() }))
        .unwrap()
}

fn tokio_runner<T: Send + 'static>(body: fn() -> T) -> T {
    on_tokio_worker(body)
}

fn std_runner<T: Send + 'static>(body: fn() -> T) -> T {
    on_std_thread(body)
}

fn formats(date_format: DateFormatChoice, clock: ClockStyle) -> DisplayFormats {
    DisplayFormats {
        date_format,
        clock,
        first_day: FirstWeekday::Monday,
    }
}

mod process_language {
    use super::*;

    #[rstest]
    #[case::en_tokio_worker(CatalogLanguage::En, tokio_runner::<Localized>)]
    #[case::en_std_thread(CatalogLanguage::En, std_runner::<Localized>)]
    #[case::uk_tokio_worker(CatalogLanguage::Uk, tokio_runner::<Localized>)]
    #[case::uk_std_thread(CatalogLanguage::Uk, std_runner::<Localized>)]
    fn resolves_text_with_numbers_on_other_thread(
        #[case] language: CatalogLanguage,
        #[case] run: fn(fn() -> Localized) -> Localized,
    ) {
        let _guard = serialized();
        install_process_language(language, &[]);

        assert_eq!(run(localized), expected(language));
    }

    #[test]
    fn switch_reaches_thread_already_running() {
        let _guard = serialized();
        let (ask, asked) = mpsc::channel::<()>();
        let (answer, answers) = mpsc::channel::<Localized>();
        let worker = std::thread::spawn(move || {
            while asked.recv().is_ok() {
                answer.send(localized()).unwrap();
            }
        });

        let mut seen = Vec::new();
        for language in [CatalogLanguage::Uk, CatalogLanguage::En] {
            install_process_language(language, &[]);
            ask.send(()).unwrap();
            seen.push(answers.recv().unwrap());
        }
        drop(ask);
        worker.join().unwrap();

        assert_eq!(
            seen,
            vec![expected(CatalogLanguage::Uk), expected(CatalogLanguage::En)]
        );
    }

    #[test]
    fn app_source_wins_over_kit_catalog_on_duplicate_message_id() {
        let _guard = serialized();
        install_process_language(CatalogLanguage::En, &["widget_save_saving = Busy\n"]);

        assert_eq!(on_tokio_worker(|| tr!(KIT_KEY)), "Busy");
    }
}

#[test]
fn thread_override_applies_only_to_thread_that_installed_it() {
    let _guard = serialized();
    install_process_language(CatalogLanguage::Uk, &[]);

    let overridden = on_std_thread(|| {
        install_thread_language(CatalogLanguage::En, &[]);
        localized()
    });
    let other = on_tokio_worker(localized);

    assert_eq!(
        (overridden, other),
        (expected(CatalogLanguage::En), expected(CatalogLanguage::Uk))
    );
}

#[test]
fn resolve_in_language_changes_neither_thread_nor_process_language() {
    let _guard = serialized();
    install_process_language(CatalogLanguage::En, &[]);

    let overridden = on_std_thread(|| {
        install_thread_language(CatalogLanguage::Uk, &[]);
        let one_off = resolve_in_language(CatalogLanguage::En, &[], KIT_KEY);
        (one_off, localized())
    });
    let process = on_std_thread(|| {
        let one_off = resolve_in_language(CatalogLanguage::Uk, &[], KIT_KEY);
        (one_off, localized())
    });

    assert_eq!(
        (overridden, process),
        (
            ("Saving...".to_owned(), expected(CatalogLanguage::Uk)),
            ("Збереження...".to_owned(), expected(CatalogLanguage::En)),
        )
    );
}

mod process_display_formats {
    use super::*;

    #[rstest]
    #[case::tokio_worker(tokio_runner::<DisplayFormats>)]
    #[case::std_thread(std_runner::<DisplayFormats>)]
    fn reach_other_thread(#[case] run: fn(fn() -> DisplayFormats) -> DisplayFormats) {
        let _guard = serialized();
        let installed = formats(DateFormatChoice::YearMonthDay, ClockStyle::TwelveHour);
        install_process_display_formats(installed);

        assert_eq!(run(active_display_formats), installed);
    }

    #[test]
    fn reinstall_reaches_thread_already_running() {
        let _guard = serialized();
        let first = formats(
            DateFormatChoice::DayMonthYearDot,
            ClockStyle::TwentyFourHour,
        );
        let second = formats(DateFormatChoice::MonthDayYearSlash, ClockStyle::TwelveHour);
        let (ask, asked) = mpsc::channel::<()>();
        let (answer, answers) = mpsc::channel::<DisplayFormats>();
        let worker = std::thread::spawn(move || {
            while asked.recv().is_ok() {
                answer.send(active_display_formats()).unwrap();
            }
        });

        let mut seen = Vec::new();
        for installed in [first, second] {
            install_process_display_formats(installed);
            ask.send(()).unwrap();
            seen.push(answers.recv().unwrap());
        }
        drop(ask);
        worker.join().unwrap();

        assert_eq!(seen, vec![first, second]);
    }

    #[test]
    fn thread_override_shadows_only_thread_that_installed_it() {
        let _guard = serialized();
        let process = formats(
            DateFormatChoice::DayMonthYearSlash,
            ClockStyle::TwentyFourHour,
        );
        let thread = formats(DateFormatChoice::NamedMonth, ClockStyle::TwelveHour);
        install_process_display_formats(process);

        let overridden = on_std_thread(move || {
            install_display_formats(thread);
            active_display_formats()
        });
        let other = on_tokio_worker(active_display_formats);

        assert_eq!((overridden, other), (thread, process));
    }
}

mod duplicate_message_ids {
    use super::*;

    #[rstest]
    #[case::across_app_fragments(
        CatalogLanguage::En,
        &["same_id = A\nonly_a = A\n", "same_id = B\nonly_b = B\n"],
        "same_id"
    )]
    #[case::inside_one_fragment(CatalogLanguage::Uk, &["twice = A\ntwice = B\n"], "twice")]
    #[case::app_against_kit_catalog(CatalogLanguage::En, &["widget_save_saving = Mine\n"], KIT_KEY)]
    fn reports_each_collision(
        #[case] language: CatalogLanguage,
        #[case] sources: &[&str],
        #[case] id: &str,
    ) {
        assert_eq!(
            forge_components::duplicate_message_ids(language, sources),
            vec![id.to_owned()]
        );
    }

    #[test]
    fn is_empty_when_every_id_unique() {
        let ids = forge_components::duplicate_message_ids(
            CatalogLanguage::En,
            &["unique_one = A\n", "unique_two = B\n"],
        );

        assert!(ids.is_empty());
    }
}

#[rstest]
#[case::present_key(KIT_KEY, Some("Saving..."))]
#[case::missing_key("absent_for_find_warned", None)]
fn tr_find_warned_returns_text_of_present_key_only(#[case] key: &str, #[case] text: Option<&str>) {
    let _guard = serialized();
    install_process_language(CatalogLanguage::En, &[]);

    assert_eq!(tr_find_warned(key, None).as_deref(), text);
}

#[cfg(debug_assertions)]
mod missing_key_warnings {
    use std::sync::Arc;

    use super::*;

    const KEY_NOT_FOUND: &str = "tr!: key not found in active bundle";

    type Warning = (Option<String>, Option<String>);

    #[derive(Default)]
    struct WarnFields {
        key: Option<String>,
        message: Option<String>,
    }

    impl tracing::field::Visit for WarnFields {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            if field.name() == "message" {
                self.message = Some(format!("{value:?}"));
            }
        }

        fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
            if field.name() == "key" {
                self.key = Some(value.to_owned());
            }
        }
    }

    struct WarnCapture(Arc<Mutex<Vec<Warning>>>);

    impl tracing::Subscriber for WarnCapture {
        fn register_callsite(
            &self,
            _: &'static tracing::Metadata<'static>,
        ) -> tracing::subscriber::Interest {
            tracing::subscriber::Interest::sometimes()
        }

        fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
            *metadata.level() == tracing::Level::WARN
        }

        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }

        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}

        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}

        fn event(&self, event: &tracing::Event<'_>) {
            let mut fields = WarnFields::default();
            event.record(&mut fields);
            self.0.lock_recover().push((fields.key, fields.message));
        }

        fn enter(&self, _: &tracing::span::Id) {}

        fn exit(&self, _: &tracing::span::Id) {}
    }

    fn warnings_on_a_new_thread(body: impl FnOnce() + Send + 'static) -> Vec<Warning> {
        on_std_thread(move || {
            let lines = Arc::new(Mutex::new(Vec::new()));
            let capture = WarnCapture(Arc::clone(&lines));
            tracing::subscriber::with_default(capture, || {
                tracing::callsite::rebuild_interest_cache();
                body();
            });
            lines.lock_recover().clone()
        })
    }

    fn miss(key: &'static str) {
        assert_eq!(tr!(key), key);
    }

    fn not_found(key: &str) -> Warning {
        (Some(key.to_owned()), Some(KEY_NOT_FOUND.to_owned()))
    }

    #[test]
    fn process_missing_key_warns_once_across_all_threads() {
        let _guard = serialized();
        install_process_language(CatalogLanguage::En, &[]);

        let first = warnings_on_a_new_thread(|| {
            miss("absent_across_threads");
            miss("absent_across_threads");
        });
        let second = warnings_on_a_new_thread(|| miss("absent_across_threads"));

        assert_eq!(
            (first, second),
            (vec![not_found("absent_across_threads")], vec![])
        );
    }

    #[test]
    fn process_language_install_lets_warned_key_warn_again() {
        let _guard = serialized();
        install_process_language(CatalogLanguage::En, &[]);
        let before = warnings_on_a_new_thread(|| miss("absent_across_installs"));

        install_process_language(CatalogLanguage::Uk, &[]);
        let after = warnings_on_a_new_thread(|| miss("absent_across_installs"));

        assert_eq!(
            (before, after),
            (
                vec![not_found("absent_across_installs")],
                vec![not_found("absent_across_installs")],
            )
        );
    }

    #[test]
    fn thread_override_dedupes_missing_keys_apart_from_process() {
        let _guard = serialized();
        install_process_language(CatalogLanguage::En, &[]);

        let process = warnings_on_a_new_thread(|| miss("absent_per_scope"));
        let overridden = warnings_on_a_new_thread(|| {
            install_thread_language(CatalogLanguage::Uk, &[]);
            miss("absent_per_scope");
            miss("absent_per_scope");
        });

        assert_eq!(
            (process, overridden),
            (
                vec![not_found("absent_per_scope")],
                vec![not_found("absent_per_scope")],
            )
        );
    }

    #[test]
    fn thread_override_reinstall_resets_missing_key_dedupe() {
        let _guard = serialized();
        install_process_language(CatalogLanguage::En, &[]);

        let overridden = warnings_on_a_new_thread(|| {
            install_thread_language(CatalogLanguage::Uk, &[]);
            miss("absent_across_reinstall");
            install_thread_language(CatalogLanguage::Uk, &[]);
            miss("absent_across_reinstall");
        });

        assert_eq!(
            overridden,
            vec![
                not_found("absent_across_reinstall"),
                not_found("absent_across_reinstall")
            ]
        );
    }

    #[test]
    fn tr_find_warned_warns_once_per_missing_key_returning_none() {
        let _guard = serialized();
        install_process_language(CatalogLanguage::En, &[]);

        let (found, warnings) = on_std_thread(|| {
            let lines = Arc::new(Mutex::new(Vec::new()));
            let capture = WarnCapture(Arc::clone(&lines));
            let found = tracing::subscriber::with_default(capture, || {
                tracing::callsite::rebuild_interest_cache();
                vec![
                    tr_find_warned("absent_find_warned_once", None),
                    tr_find_warned("absent_find_warned_once", None),
                ]
            });
            let warnings = lines.lock_recover().clone();
            (found, warnings)
        });

        assert_eq!(
            (found, warnings),
            (vec![None, None], vec![not_found("absent_find_warned_once")])
        );
    }
}

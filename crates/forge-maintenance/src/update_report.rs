use forge_components::STICKY_TOAST;
use std::path::PathBuf;
use std::sync::Arc;

use forge_components::{Icon, ToastAction, ToastKind, tr};
use forge_storage::SettingDisclosure::Verbatim;
use forge_storage::SettingPortability::MachineLocal;
use forge_storage::{DataProvider, OptionalText, Setting, write_setting};
use forge_update::{
    ApplyFailure, DatabaseRestore, GithubRepo, RollbackReason, UpdateError, UpdateReport,
    take_update_report, write_health_marker,
};
use gpui::{App, AsyncApp, Task};
use tokio::runtime::Handle;

use crate::update_check::{CURRENT_VERSION, REPO_URL};
use forge_components::PushToast;
use forge_ui_base::{detached, open_path};

#[derive(Debug, Clone, PartialEq, Eq)]
enum ReportOffer {
    Nothing,
    Download { version: String },
}

#[derive(Debug)]
struct ReportNotice {
    kind: ToastKind,
    message: String,
    offer: ReportOffer,
}

fn report_notice(report: &UpdateReport) -> ReportNotice {
    match report {
        UpdateReport::Updated { version, .. } => ReportNotice {
            kind: ToastKind::Info,
            message: tr!("update_report_updated", version = version.as_str()),
            offer: ReportOffer::Nothing,
        },
        UpdateReport::RolledBack {
            failed_version,
            restored_version,
            reason,
            database,
            installer_still_lists_failed,
        } => {
            let key = match database {
                DatabaseRestore::Unchanged => "update_report_rolled_back",
                DatabaseRestore::Restored => "update_report_rolled_back_data_restored",
                DatabaseRestore::Failed { .. } => "update_report_rolled_back_data_failed",
            };
            let rolled_back = tr!(
                key,
                failed = failed_version.as_str(),
                restored = restored_version.as_str(),
                reason = rollback_reason(reason),
            );
            let message = if *installer_still_lists_failed {
                let listed = tr!(
                    "update_report_installer_still_lists",
                    failed = failed_version.as_str()
                );
                format!("{rolled_back} {listed}")
            } else {
                rolled_back
            };
            ReportNotice {
                kind: ToastKind::Warn,
                message,
                offer: ReportOffer::Download {
                    version: failed_version.clone(),
                },
            }
        }
        UpdateReport::RollbackFailed {
            failed_version,
            reason,
            ..
        } => ReportNotice {
            kind: ToastKind::Error,
            message: tr!(
                "update_report_rollback_failed",
                failed = failed_version.as_str(),
                reason = rollback_reason(reason),
            ),
            offer: ReportOffer::Download {
                version: failed_version.clone(),
            },
        },
        UpdateReport::NotApplied { version, reason } => ReportNotice {
            kind: ToastKind::Warn,
            message: tr!(
                "update_report_not_applied",
                version = version.as_str(),
                reason = apply_failure(reason),
            ),
            offer: ReportOffer::Nothing,
        },
    }
}

fn rolled_back_version(report: &UpdateReport) -> Option<&str> {
    match report {
        UpdateReport::RolledBack { failed_version, .. }
        | UpdateReport::RollbackFailed { failed_version, .. } => Some(failed_version),
        UpdateReport::Updated { .. } | UpdateReport::NotApplied { .. } => None,
    }
}

pub const ROLLED_BACK_VERSION: Setting<OptionalText> = Setting::new(
    "updates.rolled_back_version",
    OptionalText,
    MachineLocal,
    Verbatim,
);

fn remember_rolled_back(version: String, backend: Arc<dyn DataProvider>, rt_handle: &Handle) {
    detached(rt_handle, "remember the rolled back version", async move {
        let repo = backend.settings_repo();
        write_setting(repo.as_ref(), &ROLLED_BACK_VERSION, &Some(version)).await
    });
}

fn rollback_reason(reason: &RollbackReason) -> String {
    match reason {
        RollbackReason::Crashed { .. } => tr!("update_reason_crashed"),
        RollbackReason::NoHealthSignal => tr!("update_reason_no_health_signal"),
        RollbackReason::LaunchFailed { .. } => tr!("update_reason_launch_failed"),
    }
}

fn apply_failure(reason: &ApplyFailure) -> String {
    match reason {
        ApplyFailure::ParentStillRunning => tr!("update_reason_parent_still_running"),
        ApplyFailure::InstallerFailed { .. } => tr!("update_reason_installer_failed"),
        ApplyFailure::InstallerTimedOut => tr!("update_reason_installer_timed_out"),
        ApplyFailure::MalformedPayload => tr!("update_reason_malformed_payload"),
        ApplyFailure::FileOperation { .. } => tr!("update_reason_file_operation"),
        ApplyFailure::Interrupted => tr!("update_reason_interrupted"),
    }
}

struct BootUpdateState {
    report: Result<Option<UpdateReport>, UpdateError>,
    health: Result<bool, UpdateError>,
}

fn settle_boot_update(data_dir: PathBuf) -> BootUpdateState {
    let report = take_update_report(&data_dir, CURRENT_VERSION);
    let health = write_health_marker(&data_dir, CURRENT_VERSION);
    BootUpdateState { report, health }
}

pub fn start_update_report(
    cx: &mut AsyncApp,
    backend: Arc<dyn DataProvider>,
    rt_handle: Handle,
) -> Task<Option<String>> {
    let data_dir = forge_ui_base::app_paths().data_dir();
    let settle = cx
        .background_executor()
        .spawn(async move { settle_boot_update(data_dir) });
    cx.spawn(async move |cx| {
        let state = settle.await;
        match state.health {
            Ok(true) => tracing::info!("update health marker written"),
            Ok(false) => {}
            Err(error) => tracing::warn!(error = %error, "update health marker not written"),
        }
        match state.report {
            Ok(Some(report)) => {
                tracing::info!(?report, "update outcome reported");
                let rolled_back = rolled_back_version(&report).map(str::to_owned);
                if let Some(version) = rolled_back.clone() {
                    remember_rolled_back(version, backend, &rt_handle);
                }
                cx.update(|cx| raise_report_toast(&report, rt_handle, cx));
                rolled_back
            }
            Ok(None) => None,
            Err(error) => {
                tracing::warn!(error = %error, "update outcome could not be read");
                None
            }
        }
    })
}

fn raise_report_toast(report: &UpdateReport, rt_handle: Handle, cx: &mut App) {
    let notice = report_notice(report);
    match notice.offer {
        ReportOffer::Nothing => cx.push_toast_full(
            notice.kind,
            notice.message,
            (notice.kind == ToastKind::Info).then_some(Icon::Sparkles),
            None,
            STICKY_TOAST,
        ),
        ReportOffer::Download { version } => cx.push_toast_full(
            notice.kind,
            notice.message,
            None,
            Some(download_action(&version, rt_handle)),
            STICKY_TOAST,
        ),
    }
}

fn download_action(version: &str, rt_handle: Handle) -> ToastAction {
    let page = GithubRepo::parse(REPO_URL).and_then(|repo| repo.release_page_url(version));
    ToastAction::new(
        tr!("update_toast_open_action"),
        move |_window, _app: &mut App| {
            if let Some(page) = page.clone() {
                detached(&rt_handle, "open the release page", open_path(page));
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use rstest::rstest;

    use forge_components::ToastKind;
    use forge_storage::Language;
    use forge_update::{ApplyFailure, DatabaseRestore, RollbackReason, UpdateReport};

    use super::{ReportOffer, report_notice, rolled_back_version};
    use crate::test_support::install_language;

    const FAILED: &str = "0.7.1";
    const RESTORED: &str = "0.7.0";

    fn rollback_reasons() -> [RollbackReason; 3] {
        [
            RollbackReason::Crashed { exit_code: Some(9) },
            RollbackReason::NoHealthSignal,
            RollbackReason::LaunchFailed {
                detail: "exec format error".to_owned(),
            },
        ]
    }

    fn database_outcomes() -> [DatabaseRestore; 3] {
        [
            DatabaseRestore::Unchanged,
            DatabaseRestore::Restored,
            DatabaseRestore::Failed {
                detail: "disk full".to_owned(),
            },
        ]
    }

    fn apply_failures() -> [ApplyFailure; 6] {
        [
            ApplyFailure::ParentStillRunning,
            ApplyFailure::InstallerFailed { exit_code: Some(1) },
            ApplyFailure::InstallerTimedOut,
            ApplyFailure::MalformedPayload,
            ApplyFailure::FileOperation {
                detail: "access denied".to_owned(),
            },
            ApplyFailure::Interrupted,
        ]
    }

    fn updated() -> UpdateReport {
        UpdateReport::Updated {
            previous_version: RESTORED.to_owned(),
            version: FAILED.to_owned(),
        }
    }

    fn rolled_back(reason: RollbackReason, database: DatabaseRestore) -> UpdateReport {
        UpdateReport::RolledBack {
            failed_version: FAILED.to_owned(),
            restored_version: RESTORED.to_owned(),
            reason,
            database,
            installer_still_lists_failed: false,
        }
    }

    fn rollback_failed(reason: RollbackReason) -> UpdateReport {
        UpdateReport::RollbackFailed {
            failed_version: FAILED.to_owned(),
            reason,
            detail: "rename failed".to_owned(),
        }
    }

    fn not_applied(reason: ApplyFailure) -> UpdateReport {
        UpdateReport::NotApplied {
            version: FAILED.to_owned(),
            reason,
        }
    }

    fn every_rolled_back() -> Vec<UpdateReport> {
        rollback_reasons()
            .into_iter()
            .flat_map(|reason| {
                database_outcomes()
                    .into_iter()
                    .map(move |database| rolled_back(reason.clone(), database))
            })
            .collect()
    }

    fn every_rollback_failed() -> Vec<UpdateReport> {
        rollback_reasons()
            .into_iter()
            .map(rollback_failed)
            .collect()
    }

    fn every_not_applied() -> Vec<UpdateReport> {
        apply_failures().into_iter().map(not_applied).collect()
    }

    fn every_report() -> Vec<UpdateReport> {
        let mut reports = vec![updated()];
        reports.extend(every_rolled_back());
        reports.extend(every_rollback_failed());
        reports.extend(every_not_applied());
        reports
    }

    fn versions_named_by(report: &UpdateReport) -> Vec<&str> {
        match report {
            UpdateReport::Updated { .. } | UpdateReport::NotApplied { .. } => vec![FAILED],
            UpdateReport::RolledBack { .. } => vec![FAILED, RESTORED],
            UpdateReport::RollbackFailed { .. } => vec![FAILED],
        }
    }

    fn distinct_messages(reports: &[UpdateReport]) -> usize {
        reports
            .iter()
            .map(|report| report_notice(report).message)
            .collect::<BTreeSet<_>>()
            .len()
    }

    fn flagged_by_installer(report: UpdateReport) -> UpdateReport {
        let UpdateReport::RolledBack {
            failed_version,
            restored_version,
            reason,
            database,
            ..
        } = report
        else {
            panic!("not a rollback: {report:?}");
        };
        UpdateReport::RolledBack {
            failed_version,
            restored_version,
            reason,
            database,
            installer_still_lists_failed: true,
        }
    }

    mod report_notice {
        use super::*;

        #[rstest]
        #[case::updated(vec![updated()], ToastKind::Info)]
        #[case::rolled_back(every_rolled_back(), ToastKind::Warn)]
        #[case::not_applied(every_not_applied(), ToastKind::Warn)]
        #[case::rollback_failed(every_rollback_failed(), ToastKind::Error)]
        fn severity_follows_outcome(
            #[case] reports: Vec<UpdateReport>,
            #[case] expected: ToastKind,
        ) {
            for report in reports {
                assert_eq!(report_notice(&report).kind, expected, "for {report:?}");
            }
        }

        #[rstest]
        #[case::updated(vec![updated()], false)]
        #[case::not_applied(every_not_applied(), false)]
        #[case::rolled_back(every_rolled_back(), true)]
        #[case::rollback_failed(every_rollback_failed(), true)]
        fn offers_download_only_for_failed_new_version(
            #[case] reports: Vec<UpdateReport>,
            #[case] offers_download: bool,
        ) {
            let expected = if offers_download {
                ReportOffer::Download {
                    version: FAILED.to_owned(),
                }
            } else {
                ReportOffer::Nothing
            };
            for report in reports {
                assert_eq!(report_notice(&report).offer, expected, "for {report:?}");
            }
        }

        #[rstest]
        #[case::en(Language::En)]
        #[case::uk(Language::Uk)]
        fn message_leaves_no_unresolved_text(#[case] lang: Language) {
            install_language(lang);
            for report in every_report() {
                let message = report_notice(&report).message;
                for leak in ["{$", "update_report_", "update_reason_"] {
                    assert!(!message.contains(leak), "{report:?}: {message:?}");
                }
            }
        }

        #[rstest]
        #[case::en(Language::En)]
        #[case::uk(Language::Uk)]
        fn message_names_its_versions(#[case] lang: Language) {
            install_language(lang);
            for report in every_report() {
                let message = report_notice(&report).message;
                for version in versions_named_by(&report) {
                    assert!(
                        message.contains(version),
                        "{report:?} omits {version}: {message:?}"
                    );
                }
            }
        }

        #[rstest]
        #[case::en(Language::En)]
        #[case::uk(Language::Uk)]
        fn rollback_message_distinguishes_database_outcomes(#[case] lang: Language) {
            install_language(lang);
            for reason in rollback_reasons() {
                let reports: Vec<UpdateReport> = database_outcomes()
                    .into_iter()
                    .map(|database| rolled_back(reason.clone(), database))
                    .collect();
                assert_eq!(distinct_messages(&reports), reports.len(), "{reason:?}");
            }
        }

        #[rstest]
        #[case::en(Language::En, "under Installed apps until the next update")]
        #[case::uk(Language::Uk, "у встановлених програмах до наступного оновлення")]
        fn unflagged_rollback_omits_installer_listing_warning(
            #[case] lang: Language,
            #[case] phrase: &str,
        ) {
            install_language(lang);
            for report in every_rolled_back() {
                let plain = report_notice(&report).message;
                assert!(!plain.contains(phrase), "{plain:?}");
            }
        }

        #[rstest]
        #[case::en(Language::En, "under Installed apps until the next update")]
        #[case::uk(Language::Uk, "у встановлених програмах до наступного оновлення")]
        fn flagged_rollback_appends_installer_listing_warning(
            #[case] lang: Language,
            #[case] phrase: &str,
        ) {
            install_language(lang);
            for report in every_rolled_back() {
                let plain = report_notice(&report).message;
                let warned = report_notice(&flagged_by_installer(report)).message;
                assert!(
                    warned.starts_with(&plain)
                        && warned.contains(phrase)
                        && warned.contains(FAILED),
                    "{warned:?}"
                );
            }
        }

        #[rstest]
        #[case::rolled_back_en(Language::En, rolled_back_unchanged())]
        #[case::rolled_back_uk(Language::Uk, rolled_back_unchanged())]
        #[case::rollback_failed_en(Language::En, every_rollback_failed())]
        #[case::rollback_failed_uk(Language::Uk, every_rollback_failed())]
        #[case::not_applied_en(Language::En, every_not_applied())]
        #[case::not_applied_uk(Language::Uk, every_not_applied())]
        fn failure_reasons_read_differently(
            #[case] lang: Language,
            #[case] reports: Vec<UpdateReport>,
        ) {
            install_language(lang);

            assert_eq!(distinct_messages(&reports), reports.len());
        }
    }

    fn rolled_back_unchanged() -> Vec<UpdateReport> {
        rollback_reasons()
            .into_iter()
            .map(|reason| rolled_back(reason, DatabaseRestore::Unchanged))
            .collect()
    }

    mod rolled_back_version {
        use super::*;

        #[rstest]
        #[case::updated(vec![updated()], None)]
        #[case::not_applied(every_not_applied(), None)]
        #[case::rolled_back(every_rolled_back(), Some(FAILED))]
        #[case::rollback_failed(every_rollback_failed(), Some(FAILED))]
        fn names_failed_version_only_when_new_version_undone(
            #[case] reports: Vec<UpdateReport>,
            #[case] expected: Option<&str>,
        ) {
            for report in reports {
                assert_eq!(rolled_back_version(&report), expected, "for {report:?}");
            }
        }
    }
}

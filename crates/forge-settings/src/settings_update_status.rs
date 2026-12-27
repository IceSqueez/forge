use forge_components::{ActivePresentation, DateShape, fmt_display};
use forge_components::{Density, FONT_XS, ForgePalette, Spacing, progress_bar, spacing, tr};
use forge_update::DownloadProgress;
use gpui::{AnyElement, App, IntoElement, Rgba, div, prelude::*};
use time::OffsetDateTime;

use forge_maintenance::download_readout;
use forge_maintenance::{CheckResult, UpdatePlan};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum UpdateCheckStatus {
    Idle,
    Checking,
    UpToDate { checked_at: OffsetDateTime },
    Found { version: String, downloading: bool },
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StatusTone {
    Muted,
    Success,
    Accent,
    Warning,
}

impl UpdateCheckStatus {
    pub(crate) fn from_result(result: CheckResult) -> Self {
        match result {
            CheckResult::NothingNew { checked_at } => UpdateCheckStatus::UpToDate { checked_at },
            CheckResult::Found { version, plan } => UpdateCheckStatus::Found {
                version,
                downloading: plan == UpdatePlan::Download,
            },
            CheckResult::Failed => UpdateCheckStatus::Failed,
        }
    }

    pub(crate) fn is_checking(&self) -> bool {
        matches!(self, UpdateCheckStatus::Checking)
    }

    pub(crate) fn offers_release_page(&self) -> bool {
        matches!(self, UpdateCheckStatus::Failed)
    }

    fn tone(&self) -> StatusTone {
        match self {
            UpdateCheckStatus::Idle | UpdateCheckStatus::Checking => StatusTone::Muted,
            UpdateCheckStatus::UpToDate { .. } => StatusTone::Success,
            UpdateCheckStatus::Found { .. } => StatusTone::Accent,
            UpdateCheckStatus::Failed => StatusTone::Warning,
        }
    }

    fn label(&self) -> Option<String> {
        match self {
            UpdateCheckStatus::Idle => None,
            UpdateCheckStatus::Checking => Some(tr!("settings_version_checking")),
            UpdateCheckStatus::UpToDate { checked_at } => Some(tr!(
                "settings_version_up_to_date",
                time = fmt_display(DateShape::Time, *checked_at)
            )),
            UpdateCheckStatus::Found {
                version,
                downloading: true,
            } => Some(tr!(
                "settings_version_update_downloading",
                version = version.clone()
            )),
            UpdateCheckStatus::Found {
                version,
                downloading: false,
            } => Some(tr!(
                "settings_version_update_found",
                version = version.clone()
            )),
            UpdateCheckStatus::Failed => Some(tr!("settings_version_check_failed")),
        }
    }
}

fn tone_color(tone: StatusTone, palette: &ForgePalette) -> Rgba {
    match tone {
        StatusTone::Muted => palette.text_muted,
        StatusTone::Success => palette.success,
        StatusTone::Accent => palette.brand,
        StatusTone::Warning => palette.warning,
    }
}

fn status_line(
    status: &UpdateCheckStatus,
    palette: &ForgePalette,
    cx: &App,
) -> Option<impl IntoElement> {
    let label = status.label()?;
    Some(
        div()
            .font_family(cx.body_family())
            .text_size(FONT_XS)
            .text_color(tone_color(status.tone(), palette))
            .child(label),
    )
}

fn download_line(
    version: &str,
    progress: DownloadProgress,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> AnyElement {
    let readout = download_readout(progress);
    div()
        .flex()
        .flex_col()
        .gap(spacing(Spacing::Xxs, density))
        .child(
            div()
                .font_family(cx.body_family())
                .text_size(FONT_XS)
                .text_color(tone_color(StatusTone::Accent, palette))
                .child(tr!(
                    "settings_version_update_progress",
                    version = version,
                    amount = readout.amount
                )),
        )
        .children(
            readout
                .fraction
                .map(|fraction| progress_bar(fraction, palette.brand, palette)),
        )
        .into_any_element()
}

pub(crate) fn update_status(
    status: &UpdateCheckStatus,
    running_download: Option<(&str, DownloadProgress)>,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> Option<AnyElement> {
    match running_download {
        Some((version, progress)) => Some(download_line(version, progress, palette, density, cx)),
        None => status_line(status, palette, cx).map(IntoElement::into_any_element),
    }
}

#[cfg(test)]
mod tests {
    use forge_components::{DateShape, fmt_display};
    use forge_storage::Language;
    use time::{OffsetDateTime, Time};

    use super::UpdateCheckStatus;
    use crate::test_support::install_language;
    use forge_maintenance::{CheckResult, UpdatePlan};

    fn at(hour: u8, minute: u8, second: u8) -> OffsetDateTime {
        OffsetDateTime::UNIX_EPOCH
            .replace_time(Time::from_hms(hour, minute, second).expect("valid time"))
    }

    mod from_result {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::download(UpdatePlan::Download, true)]
        #[case::offer(UpdatePlan::Offer, false)]
        fn downloads_only_download_plan(#[case] plan: UpdatePlan, #[case] downloading: bool) {
            let found = CheckResult::Found {
                version: "0.9.0".to_owned(),
                plan,
            };

            assert_eq!(
                UpdateCheckStatus::from_result(found),
                UpdateCheckStatus::Found {
                    version: "0.9.0".to_owned(),
                    downloading,
                }
            );
        }
    }

    mod label {
        use super::*;

        #[test]
        fn up_to_date_carries_check_time() {
            install_language(Language::En);
            let checked_at = at(22, 30, 0);

            let label = UpdateCheckStatus::UpToDate { checked_at }
                .label()
                .expect("an up-to-date status has a label");

            assert!(
                label.contains(&fmt_display(DateShape::Time, checked_at)),
                "{label:?}"
            );
        }
    }
}

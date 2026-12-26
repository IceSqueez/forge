use std::sync::Arc;
use std::time::Duration;

use crate::update_report::ROLLED_BACK_VERSION;
use forge_storage::{DataProvider, read_setting};
use forge_update::{
    GithubRepo, InstallKind, ManualReason, Platform, PublishedRelease, TrustedKeys, UpdateClient,
    UpdateClientConfig, UpdateError, UpdateOffer, Version, detect_install, fetch_latest_release,
    fetch_release_offer, is_newer, parse_version,
};
use gpui::{AsyncApp, Entity, Task};
use time::OffsetDateTime;
use tokio::runtime::Handle;

use crate::update_flow::{DownloadOrigin, InstallTarget, UpdateCandidate, UpdateFlow};

pub(crate) const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPO_URL: &str = env!("CARGO_PKG_REPOSITORY");

const BOOT_SETTLE_DELAY: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdatePlan {
    Download,
    Offer,
}

fn plan_update(
    current: &str,
    latest: &str,
    installable: bool,
    rolled_back: Option<&str>,
    reported_this_launch: Option<&str>,
) -> Option<UpdatePlan> {
    let current = parse_version(current)?;
    let latest = parse_version(latest)?;
    if !is_newer(&current, &latest) {
        return None;
    }
    let covers_latest = |version: Option<&str>| {
        version
            .and_then(parse_version)
            .is_some_and(|seen| seen >= latest)
    };
    if covers_latest(reported_this_launch) {
        return None;
    }
    Some(if installable && !covers_latest(rolled_back) {
        UpdatePlan::Download
    } else {
        UpdatePlan::Offer
    })
}

fn display_version(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed.strip_prefix('v').unwrap_or(trimmed).to_owned()
}

#[derive(Debug)]
enum FoundUpdate {
    Signed(UpdateOffer),
    Unsigned(PublishedRelease),
}

impl FoundUpdate {
    fn version(&self) -> String {
        match self {
            FoundUpdate::Signed(offer) => offer.version.to_string(),
            FoundUpdate::Unsigned(release) => display_version(&release.tag),
        }
    }
}

fn update_candidate(
    found: FoundUpdate,
    install: &InstallKind,
    platform: Option<Platform>,
) -> UpdateCandidate {
    match found {
        FoundUpdate::Unsigned(release) => UpdateCandidate {
            version: display_version(&release.tag),
            release_page: release.page_url,
            install: None,
        },
        FoundUpdate::Signed(offer) => {
            let install = match (install, platform) {
                (InstallKind::Updatable(install), Some(platform)) => offer
                    .artifact_for(platform, install.artifact_kind())
                    .map(|artifact| InstallTarget {
                        install: install.clone(),
                        artifact: artifact.clone(),
                    }),
                _ => None,
            };
            UpdateCandidate {
                version: offer.version.to_string(),
                release_page: offer.release_page,
                install,
            }
        }
    }
}

#[derive(Debug)]
enum CheckOutcome {
    Found(FoundUpdate),
    UpToDate,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckResult {
    NothingNew { checked_at: OffsetDateTime },
    Found { version: String, plan: UpdatePlan },
    Failed,
}

struct Probe {
    rolled_back: Option<String>,
    rollback_unknown: bool,
    outcome: CheckOutcome,
    install: InstallKind,
    checked_at: OffsetDateTime,
}

pub fn start_update_check(
    cx: &mut AsyncApp,
    backend: Arc<dyn DataProvider>,
    rt_handle: Handle,
    boot_report: Task<Option<String>>,
    flow: Entity<UpdateFlow>,
) {
    cx.spawn(async move |cx| {
        let reported = boot_report.await;
        cx.background_executor().timer(BOOT_SETTLE_DELAY).await;
        run_update_check(
            cx,
            backend,
            &rt_handle,
            reported,
            &flow,
            DownloadOrigin::Automatic,
        )
        .await;
    })
    .detach();
}

pub async fn run_update_check(
    cx: &mut AsyncApp,
    backend: Arc<dyn DataProvider>,
    rt_handle: &Handle,
    reported_this_launch: Option<String>,
    flow: &Entity<UpdateFlow>,
    origin: DownloadOrigin,
) -> CheckResult {
    let reply = forge_ui_base::on_runtime(rt_handle, async move { probe(backend).await });
    let Ok(probe) = reply.await else {
        return CheckResult::Failed;
    };
    let found = match probe.outcome {
        CheckOutcome::Found(found) => found,
        CheckOutcome::UpToDate => {
            return CheckResult::NothingNew {
                checked_at: probe.checked_at,
            };
        }
        CheckOutcome::Failed => return CheckResult::Failed,
    };

    let version = found.version();
    let mut candidate = update_candidate(found, &probe.install, Platform::running());
    let Some(plan) = plan_update(
        CURRENT_VERSION,
        &version,
        candidate.install.is_some() && !probe.rollback_unknown,
        probe.rolled_back.as_deref(),
        reported_this_launch.as_deref(),
    ) else {
        return CheckResult::NothingNew {
            checked_at: probe.checked_at,
        };
    };

    match plan {
        UpdatePlan::Download => {
            flow.update(cx, |flow, cx| match origin {
                DownloadOrigin::Automatic => flow.download(candidate, cx),
                DownloadOrigin::Requested => flow.download_on_request(candidate, cx),
            });
        }
        UpdatePlan::Offer => {
            candidate.install = None;
            flow.update(cx, |flow, cx| flow.offer(candidate, cx));
        }
    }
    CheckResult::Found { version, plan }
}

async fn probe(backend: Arc<dyn DataProvider>) -> Probe {
    let repo = backend.settings_repo();
    let stored_rollback = read_setting(repo.as_ref(), &ROLLED_BACK_VERSION).await;
    let rollback_unknown = stored_rollback.is_err();
    if let Err(error) = &stored_rollback {
        tracing::warn!(error = %error, "rolled back version unreadable; offering the update");
    }
    let rolled_back = stored_rollback.ok().flatten();
    let outcome = find_update().await;
    let install = tokio::task::spawn_blocking(detect_install)
        .await
        .unwrap_or(InstallKind::ManualOnly(ManualReason::UnknownExecutable));
    Probe {
        rolled_back,
        rollback_unknown,
        outcome,
        install,
        checked_at: OffsetDateTime::now_utc(),
    }
}

async fn find_update() -> CheckOutcome {
    let Some(repo) = GithubRepo::parse(REPO_URL) else {
        return CheckOutcome::Failed;
    };
    let client = match UpdateClient::new(UpdateClientConfig::github()) {
        Ok(client) => client,
        Err(error) => {
            tracing::debug!(error = %error, "update check could not start");
            return CheckOutcome::Failed;
        }
    };
    let Some(running) = parse_version(CURRENT_VERSION) else {
        return CheckOutcome::Failed;
    };
    let release = match fetch_latest_release(&client, &repo).await {
        Ok(Some(release)) => release,
        Ok(None) => return CheckOutcome::UpToDate,
        Err(error) => {
            tracing::debug!(error = %error, "latest release lookup failed");
            return CheckOutcome::Failed;
        }
    };
    let Some(latest) = parse_version(&release.tag) else {
        tracing::debug!(tag = %release.tag, "latest release tag is not a version");
        return CheckOutcome::Failed;
    };
    if !is_newer(&running, &latest) {
        return CheckOutcome::UpToDate;
    }
    match signed_offer(&client, &repo, &release, &latest).await {
        Some(offer) => CheckOutcome::Found(FoundUpdate::Signed(offer)),
        None => CheckOutcome::Found(FoundUpdate::Unsigned(release)),
    }
}

async fn signed_offer(
    client: &UpdateClient,
    repo: &GithubRepo,
    release: &PublishedRelease,
    latest: &Version,
) -> Option<UpdateOffer> {
    let keys = match TrustedKeys::production() {
        Ok(keys) => keys,
        Err(error) => {
            tracing::warn!(error = %error, "signed update check could not start");
            return None;
        }
    };
    let source = repo.release_manifest_source(&release.tag);
    match fetch_release_offer(client, &source, &keys, latest).await {
        Ok(offer) => Some(offer),
        Err(UpdateError::Network(_) | UpdateError::RateLimited | UpdateError::Status(_)) => {
            tracing::debug!("signed update manifest unreachable; offering the release page");
            None
        }
        Err(error) => {
            tracing::warn!(error = %error, "signed update manifest rejected; offering the release page");
            None
        }
    }
}

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use forge_components::{PushToast, ToastAction, ToastKind, tr};
use forge_transfer::{BUNDLE_EXTENSION, PackExportRequest, write_pack};
use forge_types::ActionId;
use gpui::{Context, Entity, Subscription, Window, div, prelude::*};

use crate::maintenance_failure::transfer_failure;
use crate::pack_export_modal::{PackDraft, PackExportModal, PackExportModalEvent};
use crate::pack_services::PackServices;
use forge_ui_base::DialogFilter;
use forge_ui_base::RepoFailure;

const PACK_TOAST_DURATION: Duration = Duration::from_secs(10);
const FALLBACK_FILE_STEM: &str = "pack";

struct EditingStep {
    modal: Entity<PackExportModal>,
    _sub: Subscription,
}

enum PackExportStep {
    Idle,
    Editing(EditingStep),
    ChoosingFile,
    Writing,
}

pub(crate) struct PackExportFlow {
    services: PackServices,
    step: PackExportStep,
}

fn pack_file_name(pack_name: &str) -> String {
    let mut stem = String::new();
    let mut pending_dash = false;
    for ch in pack_name.chars() {
        if ch.is_alphanumeric() {
            if pending_dash && !stem.is_empty() {
                stem.push('-');
            }
            stem.push(ch);
            pending_dash = false;
        } else {
            pending_dash = true;
        }
    }
    if stem.is_empty() {
        stem.push_str(FALLBACK_FILE_STEM);
    }
    format!("{stem}.{BUNDLE_EXTENSION}")
}

impl PackExportFlow {
    pub(crate) fn new(services: PackServices) -> Self {
        Self {
            services,
            step: PackExportStep::Idle,
        }
    }

    pub(crate) fn is_busy(&self) -> bool {
        !matches!(self.step, PackExportStep::Idle)
    }

    pub(crate) fn start(&mut self, preselected: Vec<ActionId>, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        let services = self.services.clone();
        let modal = cx.new(|cx| PackExportModal::new(services, preselected, cx));
        let sub = cx.subscribe(&modal, |this, modal, event: &PackExportModalEvent, cx| {
            match event {
                PackExportModalEvent::Confirmed => {
                    let draft = modal.update(cx, |modal, cx| modal.take_draft(cx));
                    if let Some(draft) = draft {
                        this.choose_file(draft, cx);
                    }
                }
                PackExportModalEvent::Cancelled => this.step = PackExportStep::Idle,
            }
            cx.notify();
        });
        self.step = PackExportStep::Editing(EditingStep { modal, _sub: sub });
        cx.notify();
    }

    fn choose_file(&mut self, draft: PackDraft, cx: &mut Context<Self>) {
        self.step = PackExportStep::ChoosingFile;
        let filter = DialogFilter {
            name: tr!("pack_export_dialog_filter"),
            extensions: vec![BUNDLE_EXTENSION],
        };
        let default_name = pack_file_name(&draft.metadata.name);
        forge_ui_base::run_async(
            &self.services.rt_handle,
            forge_ui_base::save_file(Some(filter), Some(default_name)),
            move |this, result, cx| this.file_chosen(result, draft, cx),
            cx,
        );
        cx.notify();
    }

    fn file_chosen(&mut self, chosen: Option<PathBuf>, draft: PackDraft, cx: &mut Context<Self>) {
        match chosen {
            Some(destination) => self.write(destination, draft, cx),
            None => self.step = PackExportStep::Idle,
        }
        cx.notify();
    }

    fn write(&mut self, destination: PathBuf, draft: PackDraft, cx: &mut Context<Self>) {
        self.step = PackExportStep::Writing;
        cx.push_toast(ToastKind::Info, tr!("pack_export_writing"));
        let provider = Arc::clone(&self.services.backend);
        let overlays = self.services.overlays.clone();
        forge_ui_base::run_async(
            &self.services.rt_handle,
            async move {
                let overlay_root = overlays.root().await;
                write_pack(PackExportRequest {
                    provider,
                    inventory: draft.inventory,
                    selection: draft.selection,
                    metadata: draft.metadata,
                    overlay_root,
                    destination,
                })
                .await
                .map_err(|error| {
                    tracing::warn!(%error, "pack export failed");
                    transfer_failure(error)
                })
            },
            |this, result, cx| this.written(result, cx),
            cx,
        );
    }

    fn written(&mut self, result: Result<PathBuf, RepoFailure>, cx: &mut Context<Self>) {
        self.step = PackExportStep::Idle;
        report(result, cx);
        cx.notify();
    }
}

fn report(result: Result<PathBuf, RepoFailure>, cx: &mut Context<PackExportFlow>) {
    match result {
        Ok(path) => {
            tracing::info!(path = %path.display(), "pack exported");
            let shown = path.display().to_string();
            cx.push_toast_full(
                ToastKind::Success,
                tr!("pack_export_done", path = shown.as_str()),
                None,
                Some(ToastAction::new(
                    tr!("common_reveal_in_folder"),
                    move |_window, app| app.reveal_path(&path),
                )),
                PACK_TOAST_DURATION,
            );
        }
        Err(message) => {
            tracing::warn!(error = %message, "pack export failed");
            cx.push_toast(
                ToastKind::Error,
                tr!("pack_export_failed", error = message.text()),
            );
        }
    }
}

impl Render for PackExportFlow {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        match &self.step {
            PackExportStep::Editing(step) => div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(step.modal.clone())
                .into_any_element(),
            PackExportStep::Idle | PackExportStep::ChoosingFile | PackExportStep::Writing => {
                div().into_any_element()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use forge_components::{ToastKind, Toasts};
    use forge_storage::Language;
    use forge_transfer::{BUNDLE_EXTENSION, PackMetadata, PackSelection, load_pack_inventory};
    use gpui::{AppContext, Entity, TestAppContext};

    use super::{PackExportFlow, PackExportStep, pack_file_name};
    use crate::pack_export_modal::{PackDraft, PackExportModalEvent};
    use crate::test_support::install_language;
    use crate::test_support::pack_flow::pack_world;
    use crate::test_support::{install_presentation, runtime};

    struct Rig {
        rt: tokio::runtime::Runtime,
        world: crate::test_support::pack_flow::PackWorld,
        flow: Entity<PackExportFlow>,
    }

    fn rig(cx: &mut TestAppContext) -> Rig {
        install_language(Language::En);
        install_presentation(cx);
        cx.update(|cx| cx.set_global(Toasts::new()));
        let rt = runtime();
        let world = pack_world(&rt);
        let stopped = runtime();
        let detached = world.with_runtime(&stopped);
        drop(stopped);
        let flow = cx.new(|_| PackExportFlow::new(detached));
        Rig { rt, world, flow }
    }

    fn draft(rig: &Rig) -> PackDraft {
        PackDraft {
            inventory: rig
                .rt
                .block_on(load_pack_inventory(rig.world.provider().as_ref()))
                .unwrap(),
            selection: PackSelection::default(),
            metadata: PackMetadata {
                name: "Alerts pack".to_owned(),
                author: String::new(),
                description: String::new(),
            },
        }
    }

    fn step(cx: &mut TestAppContext, rig: &Rig) -> &'static str {
        rig.flow.read_with(cx, |flow, _| match &flow.step {
            PackExportStep::Idle => "idle",
            PackExportStep::Editing(_) => "editing",
            PackExportStep::ChoosingFile => "choosing-file",
            PackExportStep::Writing => "writing",
        })
    }

    mod pack_file_name {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::spaces("Alerts pack", "Alerts-pack")]
        #[case::punctuation("  Stream -- Alerts!  ", "Stream-Alerts")]
        #[case::path_traversal("../../etc/passwd", "etc-passwd")]
        #[case::cyrillic("Сповіщення 2", "Сповіщення-2")]
        #[case::only_symbols_fallback("!!!", "pack")]
        #[case::empty_fallback("", "pack")]
        fn sanitizes_pack_name(#[case] pack_name: &str, #[case] stem: &str) {
            assert_eq!(
                pack_file_name(pack_name),
                format!("{stem}.{BUNDLE_EXTENSION}")
            );
        }
    }

    mod modal {
        use super::*;

        #[gpui::test]
        fn cancel_returns_to_idle(cx: &mut TestAppContext) {
            let rig = rig(cx);
            rig.flow.update(cx, |flow, cx| flow.start(Vec::new(), cx));
            let modal = rig.flow.read_with(cx, |flow, _| match &flow.step {
                PackExportStep::Editing(editing) => editing.modal.clone(),
                _ => panic!("the export modal did not open"),
            });

            modal.update(cx, |_, cx| cx.emit(PackExportModalEvent::Cancelled));
            cx.run_until_parked();

            assert_eq!(step(cx, &rig), "idle");
        }
    }

    mod save_dialog {
        use super::*;

        #[gpui::test]
        fn dismissed_returns_to_idle_silently(cx: &mut TestAppContext) {
            let rig = rig(cx);
            let draft = draft(&rig);

            rig.flow.update(cx, |flow, cx| {
                flow.step = PackExportStep::ChoosingFile;
                flow.file_chosen(None, draft, cx);
            });
            let toasts: Vec<ToastKind> = cx.update(|cx| {
                cx.global::<Toasts>()
                    .items()
                    .iter()
                    .map(|toast| toast.kind)
                    .collect()
            });

            assert_eq!((step(cx, &rig), toasts), ("idle", Vec::new()));
        }
    }
}

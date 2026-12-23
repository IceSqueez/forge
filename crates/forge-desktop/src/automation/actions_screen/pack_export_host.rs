use super::*;
use crate::ui_base::transfer_port::{TransferPort, TransferRequest};

pub(super) struct PackExportHost {
    pub(super) port: TransferPort,
    _observe: Subscription,
}

impl ScreenActionsView {
    #[must_use]
    pub(crate) fn with_pack_export(
        mut self,
        port: Option<TransferPort>,
        cx: &mut Context<Self>,
    ) -> Self {
        let Some(port) = port else {
            return self;
        };
        let observe = cx.observe(port.status(), |this, _, cx| {
            this.sync_step_drag_lock(cx);
            cx.notify();
        });
        self.modals.pack_export = Some(PackExportHost {
            port,
            _observe: observe,
        });
        self
    }

    pub(super) fn export_pack(&mut self, id: ActionId, cx: &mut Context<Self>) {
        if self.modals.pack_export.is_some() {
            cx.emit(TransferRequest::PackOf(vec![id]));
        }
        cx.notify();
    }
}

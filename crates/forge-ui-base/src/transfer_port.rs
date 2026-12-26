use forge_types::ActionId;
use gpui::{AnyView, Context, Entity, Subscription};

pub enum TransferRequest {
    Import,
    FullBackup,
    Pack,
    PackOf(Vec<ActionId>),
    Setup,
}

pub struct TransferStatus {
    busy: bool,
    pack_export_busy: bool,
    _watches: Vec<Subscription>,
}

impl TransferStatus {
    pub fn new(busy: bool, pack_export_busy: bool, watches: Vec<Subscription>) -> Self {
        Self {
            busy,
            pack_export_busy,
            _watches: watches,
        }
    }

    pub fn busy(&self) -> bool {
        self.busy
    }

    pub fn pack_export_busy(&self) -> bool {
        self.pack_export_busy
    }

    pub fn settle(&mut self, busy: bool, pack_export_busy: bool, cx: &mut Context<Self>) {
        if (self.busy, self.pack_export_busy) == (busy, pack_export_busy) {
            return;
        }
        self.busy = busy;
        self.pack_export_busy = pack_export_busy;
        cx.notify();
    }
}

#[derive(Clone)]
pub struct TransferPort {
    status: Entity<TransferStatus>,
    layers: Vec<AnyView>,
    pack_export_layer: AnyView,
}

impl TransferPort {
    pub fn new(
        status: Entity<TransferStatus>,
        layers: Vec<AnyView>,
        pack_export_layer: AnyView,
    ) -> Self {
        Self {
            status,
            layers,
            pack_export_layer,
        }
    }

    pub fn status(&self) -> &Entity<TransferStatus> {
        &self.status
    }

    pub fn layers(&self) -> &[AnyView] {
        &self.layers
    }

    pub fn pack_export_layer(&self) -> AnyView {
        self.pack_export_layer.clone()
    }
}

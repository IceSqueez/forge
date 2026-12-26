use std::sync::Arc;

use forge_components::{
    ConfirmTone, ForgePalette, PushToast, ToastKind, confirm_modal, overlay, tr,
};
use forge_server::ServerHandle;
use forge_storage::{CredentialId, CredentialsRepo, SERVER_BEARER_CREDENTIAL_ID};
use forge_types::Secret;
use gpui::{AnyElement, App, ClickEvent, Context, prelude::*};

use forge_ui_base::RepoFailure;

pub async fn current_bearer_token(
    server: Option<ServerHandle>,
    credentials: Arc<dyn CredentialsRepo>,
) -> Result<Option<Secret>, RepoFailure> {
    match server {
        Some(handle) => Ok(Some(handle.bearer_token().await)),
        None => credentials
            .load(&CredentialId::new(SERVER_BEARER_CREDENTIAL_ID))
            .await
            .map(|stored| stored.map(Secret::new))
            .map_err(RepoFailure::from),
    }
}

pub fn token_load_failed(reason: &str, cx: &mut App) {
    tracing::warn!(error = %reason, "failed to read the server bearer token");
    cx.push_toast(ToastKind::Error, tr!("server_token_load_failed"));
}

pub fn token_regenerate_failed(reason: &str, cx: &mut App) {
    tracing::warn!(error = %reason, "failed to regenerate the server bearer token");
    cx.push_toast(ToastKind::Error, tr!("server_token_regenerate_failed"));
}

pub fn regenerate_confirm<V: 'static>(
    palette: &ForgePalette,
    cancel: fn(&mut V, &mut Context<V>),
    confirm: fn(&mut V, &mut Context<V>),
    cx: &mut Context<V>,
) -> AnyElement {
    let card = confirm_modal(
        tr!("server_token_regen_title"),
        tr!("server_token_regen_message"),
        ConfirmTone::Destructive,
        palette,
    )
    .esc_hint(tr!("widget_confirm_esc_to_cancel"))
    .on_cancel(
        "server-token-regen-cancel",
        tr!("common_cancel"),
        cx.listener(move |this, _: &ClickEvent, _, cx| cancel(this, cx)),
    )
    .on_confirm(
        "server-token-regen-confirm",
        tr!("server_btn_regenerate"),
        cx.listener(move |this, _: &ClickEvent, _, cx| confirm(this, cx)),
    );
    let view = cx.entity();
    overlay(card, palette)
        .on_dismiss("server-token-regen-scrim", move |_window, cx| {
            view.update(cx, cancel);
        })
        .into_any_element()
}

use forge_storage::OverlayId;
use forge_types::Secret;
use gpui::{Context, Subscription};

use super::OverlaysView;
use std::net::SocketAddr;

use forge_server::{overlay_origin, overlay_page_url, resolve_routable_host};

struct ServedEndpoint {
    bind_address: SocketAddr,
    routable_host: Option<String>,
}

#[derive(Default)]
pub(super) struct ServerStatus {
    pub(super) running: bool,
    pub(super) bind_address: Option<SocketAddr>,
    routable_host: Option<String>,
    token: Option<Secret>,
    token_watch: Option<Subscription>,
}

impl ServerStatus {
    pub(super) fn new(running: bool) -> Self {
        Self {
            running,
            ..Self::default()
        }
    }

    fn overlay_url(&self, id: &OverlayId) -> Option<String> {
        self.page_url(self.token.as_ref()?.expose(), id)
    }

    fn displayed_overlay_url(&self, id: &OverlayId) -> Option<String> {
        self.page_url(
            &forge_server_console::displayed_link_token(self.token.as_ref()?.expose()),
            id,
        )
    }

    fn page_url(&self, token: &str, id: &OverlayId) -> Option<String> {
        if !self.running {
            return None;
        }
        let origin = overlay_origin(self.bind_address?, self.routable_host.as_deref());
        Some(overlay_page_url(&origin, token, id.as_str()))
    }

    fn apply(&mut self, running: bool, endpoint: Option<ServedEndpoint>) -> bool {
        let mut changed = self.running != running;
        self.running = running;
        if let Some(endpoint) = endpoint
            && (self.bind_address != Some(endpoint.bind_address)
                || self.routable_host != endpoint.routable_host)
        {
            self.bind_address = Some(endpoint.bind_address);
            self.routable_host = endpoint.routable_host;
            changed = true;
        }
        changed
    }
}

impl OverlaysView {
    pub(super) fn overlay_url(&self, id: &OverlayId) -> Option<String> {
        self.served.overlay_url(id)
    }

    pub(super) fn displayed_overlay_url(&self, id: &OverlayId) -> Option<String> {
        self.served.displayed_overlay_url(id)
    }

    pub(super) fn displayed_served_path(&self, id: &OverlayId, file: &str) -> String {
        let token = forge_server_console::displayed_link_token(
            self.served.token.as_ref().map_or("", Secret::expose),
        );
        format!("{}{file}", overlay_page_url("", &token, id.as_str()))
    }

    fn follow_overlay_token(&mut self, cx: &mut Context<Self>) {
        self.served.token = forge_server_console::current_link_token(cx);
        self.served.token_watch = Some(forge_server_console::follow_link_token(
            self.handles.server.as_ref(),
            &self.handles.rt_handle,
            |this: &mut Self, token| this.served.token = token,
            cx,
        ));
    }

    pub(super) fn start_server_bridge(&mut self, cx: &mut Context<Self>) {
        self.follow_overlay_token(cx);
        let Some(handle) = self.handles.server.clone() else {
            return;
        };
        let rt_handle = self.handles.rt_handle.clone();
        let mut run_state = handle.run_state();
        cx.spawn(async move |this, cx| {
            loop {
                let running = run_state.latest();
                let probe = handle.clone();
                let reply = forge_ui_base::on_runtime(&rt_handle, async move {
                    let bind_address = probe.bind_addr().await;
                    let routable_host = resolve_routable_host(bind_address);
                    ServedEndpoint {
                        bind_address,
                        routable_host,
                    }
                });
                let endpoint = reply.await.ok();
                if this
                    .update(cx, |this, cx| {
                        this.apply_server_state(running, endpoint, cx)
                    })
                    .is_err()
                    || run_state.changed().await.is_none()
                {
                    break;
                }
            }
        })
        .detach();
    }

    fn apply_server_state(
        &mut self,
        running: bool,
        endpoint: Option<ServedEndpoint>,
        cx: &mut Context<Self>,
    ) {
        if self.served.apply(running, endpoint) {
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "fgo_AbCdEfGhIjKlMnOpQrStUvWxYz0123456789-_abcde";

    fn serving(token: Option<&str>) -> ServerStatus {
        ServerStatus {
            running: true,
            bind_address: Some(SocketAddr::from(([127, 0, 0, 1], 9515))),
            token: token.map(forge_types::Secret::new),
            ..ServerStatus::default()
        }
    }

    #[test]
    fn the_copied_overlay_url_carries_the_full_token_ahead_of_the_identity() {
        let url = serving(Some(TOKEN)).overlay_url(&OverlayId::new("alerts"));

        assert_eq!(
            url.as_deref(),
            Some(format!("http://127.0.0.1:9515/overlays/{TOKEN}/alerts/").as_str())
        );
    }

    #[test]
    fn the_displayed_overlay_url_never_shows_the_full_token() {
        let shown = serving(Some(TOKEN))
            .displayed_overlay_url(&OverlayId::new("alerts"))
            .expect("a running server offers a URL");

        assert!(!shown.contains(TOKEN), "shown {shown}");
        assert!(shown.ends_with("/alerts/"), "shown {shown}");
    }

    #[test]
    fn no_overlay_url_is_offered_before_the_token_is_known() {
        let status = serving(None);
        let id = OverlayId::new("alerts");

        assert_eq!(status.overlay_url(&id), None);
        assert_eq!(status.displayed_overlay_url(&id), None);
    }
}

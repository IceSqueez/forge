use super::IntegrationDetail;
use crate::account_roles::{AccountRolesLaunch, AccountRolesView, PrimarySignInRequested};
use forge_integration_presence::chat_platform_of;
use gpui::{Context, prelude::*};

impl IntegrationDetail {
    pub(super) fn attach_account_roles(&mut self, cx: &mut Context<Self>) {
        let id = self.ports.status.id().clone();
        let Some(port) = self.services.pre_connection.account_roles(&id) else {
            return;
        };
        let launch = AccountRolesLaunch {
            port,
            platform: chat_platform_of(&id),
            display_name: self.shown.display_name.clone(),
            rt_handle: self.services.rt_handle.clone(),
        };
        let view = cx.new(|cx| AccountRolesView::new(launch, cx));
        self.sign_in._account_roles_subs = vec![
            cx.subscribe(&view, |this, _, _: &PrimarySignInRequested, cx| {
                this.reauthorize(cx)
            }),
            cx.observe(&view, |_, _, cx| cx.notify()),
        ];
        self.sign_in.account_roles = Some(view);
    }
}

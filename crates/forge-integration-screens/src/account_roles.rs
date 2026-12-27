mod view;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use forge_components::tr;
use forge_platform_core::{
    AccountRoleDeclaration, AccountRoleFailure, AccountRoleId, AccountRoleOutcome,
    AccountRoleSignIn, AccountRoleState, AccountRolesSnapshot, AccountRolesWatch,
    IntegrationAccountRoles, RevisionWait,
};
use forge_types::{PlatformId, UserText};
use forge_ui_base::resolve_user_text;
use gpui::{Context, Entity, EventEmitter, Subscription, Task, prelude::*};

use crate::connect_flow::{
    ConnectFlow, ConnectFlowEvent, ConnectFlowLaunch, ConnectSignIn, SignInTarget,
};

pub(crate) struct PrimarySignInRequested;

pub(crate) struct AccountRolesLaunch {
    pub(crate) port: Arc<dyn IntegrationAccountRoles>,
    pub(crate) platform: Option<PlatformId>,
    pub(crate) display_name: String,
    pub(crate) rt_handle: tokio::runtime::Handle,
}

struct RoleSignIn {
    flow: Entity<ConnectFlow>,
    _subs: [Subscription; 2],
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RoleTask {
    SignOut,
    Operation(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RoleProblem {
    operation: Option<String>,
    text: String,
    primary_sign_in: bool,
}

#[derive(Default)]
struct RoleProgress {
    sign_in: Option<RoleSignIn>,
    busy: Option<RoleTask>,
    problem: Option<RoleProblem>,
}

pub(crate) struct AccountRolesView {
    port: Arc<dyn IntegrationAccountRoles>,
    roles: Vec<AccountRoleDeclaration>,
    sign_in_offered: BTreeSet<AccountRoleId>,
    snapshot: AccountRolesSnapshot,
    platform: Option<PlatformId>,
    display_name: String,
    rt_handle: tokio::runtime::Handle,
    progress: BTreeMap<AccountRoleId, RoleProgress>,
    _status_bridge: Task<()>,
}

impl EventEmitter<PrimarySignInRequested> for AccountRolesView {}

impl AccountRolesView {
    pub(crate) fn new(launch: AccountRolesLaunch, cx: &mut Context<Self>) -> Self {
        let AccountRolesLaunch {
            port,
            platform,
            display_name,
            rt_handle,
        } = launch;
        let roles = port.roles();
        let sign_in_offered = roles
            .iter()
            .filter(|role| platform.is_some() && port.sign_in(&role.id).is_some())
            .map(|role| role.id.clone())
            .collect();
        let watch = port.watch();
        let snapshot = watch.current();
        Self {
            port,
            roles,
            sign_in_offered,
            snapshot,
            platform,
            display_name,
            rt_handle,
            progress: BTreeMap::new(),
            _status_bridge: Self::follow_status(watch, cx),
        }
    }

    fn follow_status(mut watch: AccountRolesWatch, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            while watch.changed().await == RevisionWait::Changed {
                let snapshot = watch.current();
                if this
                    .update(cx, |this, cx| this.apply_snapshot(snapshot, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
    }

    fn apply_snapshot(&mut self, snapshot: AccountRolesSnapshot, cx: &mut Context<Self>) {
        for (id, progress) in &mut self.progress {
            let status = snapshot.roles.get(id);
            if status
                .is_some_and(|status| matches!(status.state, AccountRoleState::Connected { .. }))
            {
                progress.sign_in = None;
            }
            let remediation_pending = |operation: &str| {
                status.is_some_and(|status| {
                    status
                        .remediations
                        .iter()
                        .any(|remediation| remediation.operation == operation)
                })
            };
            if progress
                .problem
                .as_ref()
                .and_then(|problem| problem.operation.as_deref())
                .is_some_and(|operation| !remediation_pending(operation))
            {
                progress.problem = None;
            }
        }
        self.snapshot = snapshot;
        cx.notify();
    }

    pub(crate) fn has_activity(&self) -> bool {
        let any_account = self
            .snapshot
            .roles
            .values()
            .any(|status| status.state != AccountRoleState::Absent);
        let any_progress = self
            .progress
            .values()
            .any(|progress| progress.sign_in.is_some() || progress.busy.is_some());
        any_account || any_progress
    }

    fn progress_mut(&mut self, role: &AccountRoleId) -> &mut RoleProgress {
        self.progress.entry(role.clone()).or_default()
    }

    fn start_sign_in(&mut self, role: &AccountRoleId, cx: &mut Context<Self>) {
        let Some(platform) = self.platform else {
            return;
        };
        let Some(declaration) = self.roles.iter().find(|declared| declared.id == *role) else {
            return;
        };
        let sign_in = match self.port.sign_in(role) {
            Some(AccountRoleSignIn::DeviceCode(port)) => ConnectSignIn::DeviceCode(Some(port)),
            Some(AccountRoleSignIn::Loopback(port)) => ConnectSignIn::LocalCallback(Some(port)),
            None => return,
        };
        let launch = ConnectFlowLaunch {
            platform,
            display_name: self.display_name.clone(),
            rt_handle: self.rt_handle.clone(),
            target: SignInTarget::AccountRole {
                refused: text(&declaration.texts.refused_account),
            },
            sign_in,
        };
        let flow = cx.new(|cx| ConnectFlow::new(launch, cx));
        let event_role = role.clone();
        let subs = [
            cx.subscribe(&flow, move |this, _, event: &ConnectFlowEvent, cx| {
                this.on_sign_in_event(&event_role, event, cx)
            }),
            cx.observe(&flow, |_, _, cx| cx.notify()),
        ];
        let progress = self.progress_mut(role);
        progress.problem = None;
        progress.sign_in = Some(RoleSignIn { flow, _subs: subs });
        cx.notify();
    }

    fn on_sign_in_event(
        &mut self,
        role: &AccountRoleId,
        event: &ConnectFlowEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            ConnectFlowEvent::AccountRoleSignedIn | ConnectFlowEvent::Leave => {
                self.progress_mut(role).sign_in = None;
                cx.notify();
            }
            ConnectFlowEvent::Connected(_) => {}
        }
    }

    fn sign_out(&mut self, role: &AccountRoleId, cx: &mut Context<Self>) {
        let port = Arc::clone(&self.port);
        let target = role.clone();
        self.run_task(
            role,
            RoleTask::SignOut,
            async move { port.sign_out(&target).await },
            cx,
        );
    }

    fn run_operation(&mut self, role: &AccountRoleId, operation: &str, cx: &mut Context<Self>) {
        let port = Arc::clone(&self.port);
        let target = role.clone();
        let key = operation.to_owned();
        self.run_task(
            role,
            RoleTask::Operation(operation.to_owned()),
            async move { port.run_operation(&target, &key).await },
            cx,
        );
    }

    fn run_task(
        &mut self,
        role: &AccountRoleId,
        task: RoleTask,
        outcome: impl Future<Output = AccountRoleOutcome<()>> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let progress = self.progress_mut(role);
        if progress.busy.is_some() {
            return;
        }
        progress.busy = Some(task.clone());
        progress.problem = None;
        let role = role.clone();
        forge_ui_base::run_async(
            &self.rt_handle,
            outcome,
            move |this, result, cx| this.apply_task_outcome(&role, &task, result, cx),
            cx,
        );
        cx.notify();
    }

    fn apply_task_outcome(
        &mut self,
        role: &AccountRoleId,
        task: &RoleTask,
        result: AccountRoleOutcome<()>,
        cx: &mut Context<Self>,
    ) {
        let operation = match task {
            RoleTask::SignOut => None,
            RoleTask::Operation(operation) => Some(operation.clone()),
        };
        let progress = self.progress_mut(role);
        progress.busy = None;
        progress.problem = result
            .err()
            .map(|failure| role_problem(operation, &failure));
        cx.notify();
    }

    fn request_primary_sign_in(&mut self, cx: &mut Context<Self>) {
        cx.emit(PrimarySignInRequested);
    }
}

fn role_problem(operation: Option<String>, failure: &AccountRoleFailure) -> RoleProblem {
    let (text, primary_sign_in) = match failure {
        AccountRoleFailure::Failed(message) => (text(message), false),
        AccountRoleFailure::PrimarySignInRequired(message) => (text(message), true),
        AccountRoleFailure::Unsupported => (tr!("account_role_operation_unavailable"), false),
    };
    RoleProblem {
        operation,
        text,
        primary_sign_in,
    }
}

fn text(user_text: &UserText) -> String {
    resolve_user_text(user_text).primary
}

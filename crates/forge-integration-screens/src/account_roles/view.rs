use std::sync::Arc;

use forge_components::{
    ActivePresentation, BORDER_THIN, Density, FONT_XS, FONT_XXS, ForgePalette, Icon, Radius,
    Spacing, card_shell, design_rems, divider, error_row, ghost_button_with_icon, icon,
    primary_button, primary_button_with_icon, radius, scaled, secondary_button, spacing,
    status_dot, with_alpha,
};
use forge_platform_core::{
    AccountRoleDeclaration, AccountRoleId, AccountRoleOperation, AccountRoleRemediation,
    AccountRoleState, AccountRoleStatus, AccountSenderLine,
};
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, ElementId, Pixels, Rems, Render, Rgba, SharedString,
    Window, div, prelude::*, px,
};

use super::{AccountRolesView, RoleProblem, RoleProgress, RoleTask, text};
use crate::builtin_sections::{PanelIcon, panel_header_row};

const SECTION_ICON: &str = "user-check";
const ROW_PAD_X: Pixels = px(14.0);
const STATUS_DOT: Rems = design_rems(7.0);
const INLINE_GLYPH: Rems = design_rems(13.0);
const VALUE_LABEL_W: Rems = design_rems(110.0);
const NOTE_WASH: f32 = 0.08;

fn operation_element_id(role: &AccountRoleId, key: &str) -> ElementId {
    let role_scope = ElementId::NamedChild(
        Arc::new(ElementId::from("account-role-operation")),
        SharedString::from(role.to_string()),
    );
    ElementId::NamedChild(Arc::new(role_scope), SharedString::from(key.to_owned()))
}

static ABSENT_STATUS: AccountRoleStatus = AccountRoleStatus {
    state: AccountRoleState::Absent,
    remediations: Vec::new(),
};

struct RoleFrame<'a> {
    index: usize,
    role: &'a AccountRoleDeclaration,
    status: &'a AccountRoleStatus,
    progress: Option<&'a RoleProgress>,
}

impl RoleFrame<'_> {
    fn busy(&self) -> Option<&RoleTask> {
        self.progress.and_then(|progress| progress.busy.as_ref())
    }

    fn signing_in(&self) -> bool {
        self.progress
            .is_some_and(|progress| progress.sign_in.is_some())
    }
}

impl AccountRolesView {
    fn frame(&self, index: usize) -> Option<RoleFrame<'_>> {
        let role = self.roles.get(index)?;
        Some(RoleFrame {
            index,
            role,
            status: self.snapshot.roles.get(&role.id).unwrap_or(&ABSENT_STATUS),
            progress: self.progress.get(&role.id),
        })
    }

    fn header_status(frame: &RoleFrame<'_>) -> String {
        let texts = &frame.role.texts;
        if frame.signing_in() {
            return text(&texts.signing_in_status);
        }
        match &frame.status.state {
            AccountRoleState::Absent => text(&texts.absent_status),
            AccountRoleState::Connected { account } => account.clone(),
            AccountRoleState::ReauthRequired { .. } => text(&texts.reauth_status),
        }
    }

    fn role_card(
        &self,
        index: usize,
        sender: Option<&AccountSenderLine>,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let frame = self.frame(index)?;
        let header_status = Self::header_status(&frame);
        let title = text(&frame.role.texts.title);
        let body = self.role_body(&frame, palette, density, cx);
        let sender = sender.map(|sender| sender_row(sender, palette, density, cx));
        let mut card = card_shell(palette)
            .child(panel_header_row(
                PanelIcon::untinted(SECTION_ICON),
                &title,
                None,
                Some(&header_status),
                None,
                density,
                cx,
            ))
            .child(divider(palette))
            .child(body);
        if let Some(sender) = sender {
            card = card.child(divider(palette)).child(sender);
        }
        Some(card.into_any_element())
    }

    fn role_body(
        &self,
        frame: &RoleFrame<'_>,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> Div {
        let column = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Sm, density))
            .py(spacing(Spacing::Sm, density))
            .px(scaled(ROW_PAD_X, density));
        let texts = &frame.role.texts;
        let flow = frame
            .progress
            .and_then(|progress| progress.sign_in.as_ref())
            .map(|sign_in| sign_in.flow.clone());
        let column = match (flow, &frame.status.state) {
            (Some(flow), _) => column
                .child(muted_text(text(&texts.sign_in_advice), palette, cx))
                .child(flow),
            (None, AccountRoleState::Absent) => column
                .child(muted_text(text(&texts.intro), palette, cx))
                .children(self.sign_in_button(frame, palette, density, cx)),
            (None, AccountRoleState::Connected { account }) => column.child(self.account_row(
                frame,
                account,
                palette.success,
                palette,
                density,
                cx,
            )),
            (None, AccountRoleState::ReauthRequired { account, fallback }) => column
                .child(self.account_row(frame, account, palette.warning, palette, density, cx))
                .child(self.reauth_note(frame, fallback.as_ref().map(text), palette, density, cx)),
        };
        let remediations: Vec<AnyElement> = frame
            .status
            .remediations
            .iter()
            .filter_map(|remediation| {
                self.remediation_note(frame, remediation, palette, density, cx)
            })
            .collect();
        let problem = frame
            .progress
            .and_then(|progress| progress.problem.as_ref())
            .map(|problem| self.problem_row(frame, problem, palette, density, cx));
        column.children(remediations).children(problem)
    }

    fn sign_in_button(
        &self,
        frame: &RoleFrame<'_>,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let role = self.offered_sign_in(frame.role)?;
        Some(
            div()
                .flex()
                .child(
                    primary_button_with_icon(Icon::Plug, text(&frame.role.texts.sign_in), palette)
                        .density(density)
                        .on_click(
                            ("account-role-sign-in", frame.index),
                            cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.start_sign_in(&role, cx)
                            }),
                        ),
                )
                .into_any_element(),
        )
    }

    fn offered_sign_in(&self, role: &AccountRoleDeclaration) -> Option<AccountRoleId> {
        self.sign_in_offered
            .contains(&role.id)
            .then(|| role.id.clone())
    }

    fn account_row(
        &self,
        frame: &RoleFrame<'_>,
        account: &str,
        dot: Rgba,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let signing_out = frame.busy() == Some(&RoleTask::SignOut);
        let sign_out = &frame.role.texts.sign_out;
        let label = text(if signing_out {
            &sign_out.busy
        } else {
            &sign_out.idle
        });
        let role = frame.role.id.clone();
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xs, density))
            .child(status_dot(dot, STATUS_DOT))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .font_family(cx.mono_family())
                    .text_size(FONT_XS)
                    .text_color(palette.text_primary)
                    .child(account.to_owned()),
            )
            .child(
                ghost_button_with_icon(Icon::Logout, label, palette)
                    .ink(palette.danger)
                    .density(density)
                    .busy(signing_out)
                    .on_click(
                        ("account-role-sign-out", frame.index),
                        cx.listener(move |this, _: &ClickEvent, _, cx| this.sign_out(&role, cx)),
                    ),
            )
            .into_any_element()
    }

    fn reauth_note(
        &self,
        frame: &RoleFrame<'_>,
        fallback: Option<String>,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let texts = &frame.role.texts;
        let action = self.offered_sign_in(frame.role).map(|role| {
            primary_button(text(&texts.reauth_action), palette)
                .density(density)
                .on_click(
                    ("account-role-reauth", frame.index),
                    cx.listener(move |this, _: &ClickEvent, _, cx| this.start_sign_in(&role, cx)),
                )
        });
        note_box(palette.warning, palette, density)
            .child(icon(Icon::AlertTriangle, INLINE_GLYPH, palette.warning))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(palette.text_primary)
                    .flex()
                    .flex_col()
                    .gap(spacing(Spacing::Xxs, density))
                    .child(text(&texts.reauth_detail))
                    .children(
                        fallback.map(|fallback| div().text_color(palette.warning).child(fallback)),
                    ),
            )
            .children(action)
            .into_any_element()
    }

    fn remediation_note(
        &self,
        frame: &RoleFrame<'_>,
        remediation: &AccountRoleRemediation,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let operation = frame
            .role
            .operations
            .iter()
            .find(|operation| operation.key == remediation.operation)?;
        let button = self.operation_button(frame, operation, palette, density, cx);
        Some(
            note_box(palette.info, palette, density)
                .child(icon(Icon::Shield, INLINE_GLYPH, palette.info))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .font_family(cx.body_family())
                        .text_size(FONT_XS)
                        .text_color(palette.text_primary)
                        .child(text(&remediation.note)),
                )
                .child(button)
                .into_any_element(),
        )
    }

    fn operation_button(
        &self,
        frame: &RoleFrame<'_>,
        operation: &AccountRoleOperation,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let running = frame.busy() == Some(&RoleTask::Operation(operation.key.clone()));
        let label = text(if running {
            &operation.action.busy
        } else {
            &operation.action.idle
        });
        let role = frame.role.id.clone();
        let key = operation.key.clone();
        let id = operation_element_id(&role, &key);
        secondary_button(label, palette)
            .density(density)
            .busy(running)
            .on_click(
                id,
                cx.listener(move |this, _: &ClickEvent, _, cx| this.run_operation(&role, &key, cx)),
            )
            .into_any_element()
    }

    fn problem_row(
        &self,
        frame: &RoleFrame<'_>,
        problem: &RoleProblem,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !problem.primary_sign_in {
            return error_row(problem.text.clone(), palette, density, cx).into_any_element();
        }
        let label = text(&frame.role.texts.primary_sign_in);
        note_box(palette.danger, palette, density)
            .child(icon(Icon::AlertTriangle, INLINE_GLYPH, palette.danger))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(palette.text_primary)
                    .child(problem.text.clone()),
            )
            .child(primary_button(label, palette).density(density).on_click(
                "account-role-primary-sign-in",
                cx.listener(|this, _: &ClickEvent, _, cx| this.request_primary_sign_in(cx)),
            ))
            .into_any_element()
    }
}

impl Render for AccountRolesView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        let density = cx.density();
        let sender = self.snapshot.sender.clone();
        let last = self.roles.len().saturating_sub(1);
        let cards: Vec<AnyElement> = (0..self.roles.len())
            .filter_map(|index| {
                let sender = sender.as_ref().filter(|_| index == last);
                self.role_card(index, sender, &palette, density, cx)
            })
            .collect();
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Md, density))
            .children(cards)
    }
}

fn sender_row(
    sender: &AccountSenderLine,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> AnyElement {
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(spacing(Spacing::Sm, density))
        .py(spacing(Spacing::Xs, density))
        .px(scaled(ROW_PAD_X, density))
        .bg(palette.shell)
        .child(
            div()
                .w(VALUE_LABEL_W)
                .flex_none()
                .font_family(cx.mono_family())
                .text_size(FONT_XXS)
                .text_color(palette.text_muted)
                .child(text(&sender.label)),
        )
        .child(
            div()
                .flex_none()
                .font_family(cx.mono_family())
                .text_size(FONT_XS)
                .text_color(palette.text_primary)
                .child(sender.account.clone()),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .font_family(cx.body_family())
                .text_size(FONT_XXS)
                .text_color(palette.text_faint)
                .child(text(&sender.role)),
        )
        .into_any_element()
}

fn muted_text(content: String, palette: &ForgePalette, cx: &App) -> Div {
    div()
        .w_full()
        .font_family(cx.body_family())
        .text_size(FONT_XS)
        .text_color(palette.text_muted)
        .child(content)
}

fn note_box(accent: Rgba, palette: &ForgePalette, density: Density) -> Div {
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(spacing(Spacing::Xs, density))
        .py(spacing(Spacing::Xs, density))
        .px(spacing(Spacing::Sm, density))
        .rounded(radius(Radius::Sm))
        .border(BORDER_THIN)
        .border_color(accent)
        .bg(with_alpha(accent, NOTE_WASH))
        .text_color(palette.text_primary)
}

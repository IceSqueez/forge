use super::cards::{add_row_button, empty_placeholder_card};
use super::*;
use forge_components::{
    ActivePresentation, BORDER_THIN, Density, FONT_XS, FONT_XXS, ForgePalette, Icon, KeyActivated,
    PushToast, Radius, Spacing, icon, radius, row_card, spacing, status_dot, tr,
};
use forge_integration_presence::{category_inactive_badge, inactive_badge};
use forge_registry::TriggerKindDescriptor;
use forge_types::{TriggerInstance, TriggerInstanceId};
use forge_ui_base::RepoFailure;
use gpui::{
    AnyElement, App, ClickEvent, Context, ElementId, FontWeight, SharedString, Window, div,
};

fn trigger_unlink_btn(
    id: impl Into<ElementId>,
    palette: &ForgePalette,
    handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    density: Density,
) -> AnyElement {
    let solid = palette.danger;
    div()
        .id(id.into())
        .flex()
        .items_center()
        .justify_center()
        .p(spacing(Spacing::Xxs, density))
        .rounded(radius(Radius::Sm))
        .cursor_pointer()
        .hover(move |s| s.bg(solid))
        .key_activated(palette.text_primary)
        .on_click(handler)
        .child(icon(Icon::X, UNLINK_GLYPH, palette.text_faint))
        .into_any_element()
}

fn trigger_card_condition(
    instance: &TriggerInstance,
    descriptor: Option<&dyn TriggerKindDescriptor>,
) -> String {
    let mut condition = forge_form_kit::condition_display(descriptor, &instance.overrides);
    if forge_form_kit::cooldown_applies(descriptor) {
        condition.push_str(&forge_form_kit::cooldown_suffix(
            instance.cooldown_secs,
            instance.cooldown_global,
        ));
    }
    if let Some(permission) = descriptor
        .and_then(TriggerKindDescriptor::chat_trigger_family)
        .and_then(|_| forge_form_kit::permission_suffix(instance.permission_rung))
    {
        condition.push_str(&permission);
    }
    condition
}

fn trigger_card_title(
    instance: &TriggerInstance,
    descriptor: Option<&dyn TriggerKindDescriptor>,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> gpui::Div {
    let name_color = if instance.enabled {
        palette.text_primary
    } else {
        palette.text_faint
    };
    let kind_label = descriptor
        .map(forge_form_kit::trigger_name)
        .unwrap_or_else(|| instance.kind_id.clone());
    div()
        .min_w_0()
        .flex()
        .items_center()
        .gap(spacing(Spacing::Xs, density))
        .child(
            div()
                .font_family(cx.body_family())
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(FONT_XS)
                .flex_none()
                .text_color(name_color)
                .child(forge_form_kit::trigger_instance_name(
                    &instance.name,
                    descriptor,
                )),
        )
        .child(
            div()
                .font_family(cx.body_family())
                .text_size(FONT_XXS)
                .flex_none()
                .text_color(palette.text_faint)
                .child(kind_label),
        )
        .child(
            div()
                .font_family(cx.mono_family())
                .text_size(FONT_XXS)
                .min_w_0()
                .truncate()
                .text_color(palette.accent_peach)
                .child(trigger_card_condition(instance, descriptor)),
        )
}

impl ActionEditor {
    fn unlink_trigger(&mut self, instance_id: TriggerInstanceId, cx: &mut Context<Self>) {
        let Some(action_id) = self.selected else {
            return;
        };
        let service = Arc::clone(&self.deps.actions_service);
        forge_ui_base::run_async(
            &self.deps.rt_handle,
            async move {
                service
                    .unlink_trigger_instance(action_id, instance_id)
                    .await
                    .map_err(RepoFailure::from)
            },
            move |this, result, cx| match result {
                Ok(()) => {
                    this.reload_detail(cx);
                    this.raise_unlink_undo_toast(action_id, instance_id, cx);
                }
                Err(failure) => on_repo_error(&failure, cx),
            },
            cx,
        );
        cx.notify();
    }

    fn raise_unlink_undo_toast(
        &self,
        action_id: ActionId,
        instance_id: TriggerInstanceId,
        cx: &mut Context<Self>,
    ) {
        let view = cx.entity();
        cx.push_undo_toast(
            tr!("actions_trigger_unlinked_toast"),
            move |_window, app: &mut App| {
                view.update(app, |this, cx| {
                    this.relink_trigger(action_id, instance_id, cx)
                });
            },
        );
    }

    fn relink_trigger(
        &mut self,
        action_id: ActionId,
        instance_id: TriggerInstanceId,
        cx: &mut Context<Self>,
    ) {
        let service = Arc::clone(&self.deps.actions_service);
        forge_ui_base::run_async(
            &self.deps.rt_handle,
            async move {
                service
                    .link_trigger_instance(action_id, instance_id)
                    .await
                    .map_err(RepoFailure::from)
            },
            |this, result, cx| match result {
                Ok(()) => this.reload_detail(cx),
                Err(failure) => on_repo_error(&failure, cx),
            },
            cx,
        );
        cx.notify();
    }

    pub(super) fn render_triggers_section(
        &self,
        detail: &ActionDetail,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        let label = div()
            .font_family(cx.mono_family())
            .text_size(FONT_XXS)
            .text_color(palette.text_muted)
            .child(tr!(
                "action_editor_section_triggers_count",
                count = i64::try_from(detail.trigger_instances.len()).unwrap_or(i64::MAX)
            ));

        let mut col = div().flex().flex_col().gap(spacing(Spacing::Xs, density));
        if detail.trigger_instances.is_empty() {
            col = col.child(empty_placeholder_card(
                Icon::Bolt,
                palette.warning,
                tr!("action_editor_no_triggers"),
                palette,
                density,
                cx,
            ));
        } else {
            for instance in &detail.trigger_instances {
                col = col.child(self.render_trigger_card(instance, palette, cx));
            }
        }
        col = col.child(add_row_button(
            "actions-add-trigger",
            Icon::Plus,
            tr!("action_editor_add_trigger"),
            palette.warning,
            cx.listener(|this, _: &ClickEvent, window, cx| this.open_trigger_picker(window, cx)),
            density,
            cx,
        ));

        div()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xs, density))
            .child(label)
            .child(col)
            .into_any_element()
    }

    fn render_trigger_card(
        &self,
        instance: &TriggerInstance,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        let descriptor = self.deps.trigger_registry.get(&instance.kind_id);
        let switched_off_owner = self.switched_off_trigger_owner(&instance.kind_id);
        let uncovered_category = self.uncovered_trigger_category(&instance.kind_id);
        let accent = if instance.enabled {
            palette.brand
        } else {
            palette.disabled
        };
        let glyph = Icon::from_name(descriptor.map(|kind| kind.icon_name()).unwrap_or("bolt"));

        let leading = div()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xxs, density))
            .child(status_dot(accent, TRIGGER_DOT))
            .child(icon(glyph, TRIGGER_GLYPH, accent));

        let title = trigger_card_title(instance, descriptor, palette, density, cx)
            .children(
                switched_off_owner
                    .as_ref()
                    .map(|owner| inactive_badge(owner, palette, density, cx)),
            )
            .children(
                uncovered_category
                    .map(|category| category_inactive_badge(category, palette, density, cx)),
            );
        let dimmed =
            !instance.enabled || switched_off_owner.is_some() || uncovered_category.is_some();

        let instance_id = instance.id;
        let unlink = trigger_unlink_btn(
            SharedString::from(format!("actions-trigger-unlink-{instance_id}")),
            palette,
            cx.listener(move |this, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                this.unlink_trigger(instance_id, cx)
            }),
            density,
        );

        let card = row_card(title, palette)
            .leading(leading)
            .trailing(unlink)
            .trailing_reveal(SharedString::from(format!(
                "actions-trigger-row-{instance_id}"
            )))
            .idle_background(palette.elevated)
            .bordered(palette.border_regular, BORDER_THIN, radius(Radius::Md))
            .on_click(
                SharedString::from(format!("actions-trigger-open-{instance_id}")),
                cx.listener(move |_this, _: &ClickEvent, _, cx| {
                    cx.emit(ActionEditorEvent::Navigate(Screen::Triggers(Some(
                        instance_id,
                    ))))
                }),
            );
        div()
            .w_full()
            .when(dimmed, |row| row.opacity(TRIGGER_DIMMED_OPACITY))
            .child(card)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use forge_engine::ActionsService;
    use std::sync::Mutex;

    use forge_components::{ToastKind, Toasts};
    use forge_storage::MockQueueRepo;
    use forge_storage::{MockTriggerInstanceRepo, StorageError};
    use gpui::TestAppContext;

    use super::*;
    use crate::actions_screen::editor::action_writes::tests::Screen;
    use crate::test_support::{StubHistory, blank_window, error_toasts, press_undo};

    type Links = Arc<Mutex<Vec<(ActionId, TriggerInstanceId)>>>;

    fn refused() -> StorageError {
        StorageError::NotFound {
            key: "link".to_owned(),
        }
    }

    #[derive(Clone, Copy)]
    struct Outcomes {
        unlink_works: bool,
        link_works: bool,
    }

    const BOTH_WORK: Outcomes = Outcomes {
        unlink_works: true,
        link_works: true,
    };

    fn links_recorded(screen: &Screen, cx: &mut TestAppContext, outcomes: Outcomes) -> Links {
        let linked = Links::default();
        let recorded = Arc::clone(&linked);
        let mut triggers = MockTriggerInstanceRepo::new();
        triggers.expect_list_all().returning(|| Ok(Vec::new()));
        triggers
            .expect_list_for_action()
            .returning(|_| Ok(Vec::new()));
        triggers
            .expect_instances_by_action()
            .returning(|| Ok(Default::default()));
        triggers
            .expect_actions_by_instance()
            .returning(|| Ok(Default::default()));
        triggers.expect_unlink_action().returning(move |_, _| {
            if outcomes.unlink_works {
                Ok(true)
            } else {
                Err(refused())
            }
        });
        triggers
            .expect_link_action()
            .returning(move |action, instance| {
                recorded.lock().unwrap().push((action, instance));
                if outcomes.link_works {
                    Ok(())
                } else {
                    Err(refused())
                }
            });
        let mut queues = MockQueueRepo::new();
        queues.expect_list().returning(|| Ok(Vec::new()));
        let actions = Arc::clone(&screen.store) as Arc<dyn forge_storage::ActionRepo>;
        screen.view.update(cx, |view, _| {
            view.deps.actions_service = Arc::new(ActionsService::new(
                actions,
                Arc::new(queues),
                Arc::new(StubHistory),
                Arc::new(triggers),
            ));
        });
        linked
    }

    fn unlink(screen: &Screen, cx: &mut TestAppContext, instance: TriggerInstanceId) {
        screen
            .view
            .update(cx, |view, cx| view.unlink_trigger(instance, cx));
        screen.settle(cx);
    }

    fn undo_messages(cx: &mut TestAppContext) -> Vec<String> {
        cx.update(|cx| {
            cx.global::<Toasts>()
                .items()
                .iter()
                .filter(|toast| toast.kind == ToastKind::Undo)
                .map(|toast| toast.message.to_string())
                .collect()
        })
    }

    mod unlink_trigger {
        use super::*;

        #[gpui::test]
        fn undo_relinks_to_original_action(cx: &mut TestAppContext) {
            let screen = Screen::open(cx);
            blank_window(cx);
            let linked = links_recorded(&screen, cx, BOTH_WORK);
            let instance = TriggerInstanceId::new();
            unlink(&screen, cx, instance);
            assert_eq!(undo_messages(cx), [tr!("actions_trigger_unlinked_toast")]);

            press_undo(cx);
            screen.settle(cx);

            assert_eq!(*linked.lock().unwrap(), [(screen.alpha, instance)]);
        }

        #[gpui::test]
        fn undo_targets_original_after_switching_action(cx: &mut TestAppContext) {
            let screen = Screen::open(cx);
            blank_window(cx);
            let linked = links_recorded(&screen, cx, BOTH_WORK);
            let instance = TriggerInstanceId::new();
            unlink(&screen, cx, instance);
            let bravo = screen.bravo;
            screen.tree.update(cx, |view, cx| view.select(bravo, cx));
            screen.settle(cx);

            press_undo(cx);
            screen.settle(cx);

            assert_eq!(*linked.lock().unwrap(), [(screen.alpha, instance)]);
        }

        fn refuse_unlink(cx: &mut TestAppContext) -> Screen {
            let screen = Screen::open(cx);
            links_recorded(
                &screen,
                cx,
                Outcomes {
                    unlink_works: false,
                    link_works: true,
                },
            );

            unlink(&screen, cx, TriggerInstanceId::new());
            screen
        }

        #[gpui::test]
        fn refused_unlink_offers_no_undo(cx: &mut TestAppContext) {
            let _screen = refuse_unlink(cx);

            assert!(undo_messages(cx).is_empty());
        }

        #[gpui::test]
        fn refused_unlink_toasts_error(cx: &mut TestAppContext) {
            let _screen = refuse_unlink(cx);

            assert_eq!(cx.update(|cx| error_toasts(cx)), 1);
        }

        #[gpui::test]
        fn refused_relink_toasts_error(cx: &mut TestAppContext) {
            let screen = Screen::open(cx);
            blank_window(cx);
            links_recorded(
                &screen,
                cx,
                Outcomes {
                    unlink_works: true,
                    link_works: false,
                },
            );
            unlink(&screen, cx, TriggerInstanceId::new());

            press_undo(cx);
            screen.settle(cx);

            assert_eq!(cx.update(|cx| error_toasts(cx)), 1);
        }
    }
}

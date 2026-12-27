use super::*;
use forge_components::{
    ActivePresentation, BORDER_THIN, DRAG_SOURCE_OPACITY, FONT_XS, ForgePalette, Icon, Radius,
    Spacing, icon, radius, scaled, spacing,
};
use forge_ui_base::{STEP_DRAG_CONTEXT, StepDragCancel};
use gpui::{
    AnyElement, Bounds, ClickEvent, Context, CursorStyle, DispatchPhase, DragMoveEvent,
    FocusHandle, FontWeight, Half, MouseUpEvent, Pixels, Rgba, SharedString, Window, canvas, div,
};

struct StepDrag {
    action_id: ActionId,
    path: Vec<nav::NavFrame>,
    from: usize,
}

pub(in crate::actions_screen) struct StepDragSession {
    from: usize,
    slot: Option<usize>,
    restore_focus: Option<FocusHandle>,
}

#[derive(Clone)]
struct StepDragGhost {
    title: SharedString,
    glyph: Icon,
    glyph_color: Rgba,
    text: Rgba,
    surface: Rgba,
    border: Rgba,
}

impl Render for StepDragGhost {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let density = cx.density();
        div()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xs, density))
            .py(STEP_CARD_PAD_V)
            .px(scaled(STEP_CARD_PAD_H, density))
            .bg(self.surface)
            .border(BORDER_THIN)
            .border_color(self.border)
            .rounded(radius(Radius::Md))
            .child(icon(self.glyph, CARD_GLYPH, self.glyph_color))
            .child(
                div()
                    .font_family(cx.body_family())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(FONT_XS)
                    .text_color(self.text)
                    .child(self.title.clone()),
            )
    }
}

fn drop_slot_for_pointer(index: usize, pointer_y: Pixels, row: Bounds<Pixels>) -> usize {
    if pointer_y < row.center().y {
        index
    } else {
        index + 1
    }
}

fn moved_step_index(from: usize, slot: usize, len: usize) -> Option<usize> {
    if from >= len || slot > len {
        return None;
    }
    let to = if slot > from { slot - 1 } else { slot };
    (to != from).then_some(to)
}

impl ActionEditor {
    fn step_drag_blocked(&self) -> bool {
        self.step_drag_locked || self.has_open_modal() || self.step_open.is_some()
    }

    fn accepts_step_drag(&self, drag: &StepDrag) -> bool {
        let Some(detail) = self.detail.as_ref() else {
            return false;
        };
        detail.action.id == drag.action_id
            && self.nav_path == drag.path
            && drag.from < nav::resolve_chain(&detail.action.sub_actions, &self.nav_path).len()
            && !self.step_drag_blocked()
    }

    fn step_drop_indicator_slot(&self) -> Option<usize> {
        let session = self.step_drag.as_ref()?;
        let slot = session.slot?;
        let len = self.current_chain().len();
        moved_step_index(session.from, slot, len).map(|_| slot)
    }

    fn is_step_dragged(&self, i: usize) -> bool {
        self.step_drag
            .as_ref()
            .is_some_and(|session| session.from == i)
    }

    fn begin_step_drag(&mut self, from: usize, window: &mut Window, cx: &mut Context<Self>) {
        let restore_focus = window.focused(cx);
        window.focus(&self.step_drag_focus, cx);
        self.step_drag = Some(StepDragSession {
            from,
            slot: None,
            restore_focus,
        });
        cx.notify();
    }

    fn set_step_drop_slot(&mut self, slot: Option<usize>, cx: &mut Context<Self>) {
        let Some(session) = self.step_drag.as_mut() else {
            return;
        };
        if session.slot != slot {
            session.slot = slot;
            cx.notify();
        }
    }

    fn hover_step_row(
        &mut self,
        i: usize,
        event: &DragMoveEvent<StepDrag>,
        cx: &mut Context<Self>,
    ) {
        if !event.bounds.contains(&event.event.position) {
            return;
        }
        let accepted = self.accepts_step_drag(event.drag(cx));
        let slot = accepted.then(|| drop_slot_for_pointer(i, event.event.position.y, event.bounds));
        self.set_step_drop_slot(slot, cx);
    }

    fn hover_step_list(&mut self, event: &DragMoveEvent<StepDrag>, cx: &mut Context<Self>) {
        if !event.bounds.contains(&event.event.position) {
            self.set_step_drop_slot(None, cx);
        }
    }

    fn finish_step_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = self.step_drag.take()
            && self.step_drag_focus.is_focused(window)
        {
            match session.restore_focus {
                Some(focus) => window.focus(&focus, cx),
                None => window.blur(cx),
            }
        }
        cx.notify();
    }

    fn drop_step(&mut self, drag: &StepDrag, window: &mut Window, cx: &mut Context<Self>) {
        let accepted = self.accepts_step_drag(drag);
        let slot = self.step_drag.as_ref().and_then(|session| session.slot);
        let from = drag.from;
        self.finish_step_drag(window, cx);
        let Some(slot) = slot.filter(|_| accepted) else {
            return;
        };
        let Some(to) = moved_step_index(from, slot, self.current_chain().len()) else {
            return;
        };
        self.persist_chain_mutation(
            move |chain| super::step_controls::moved_within(chain, from, to),
            cx,
        );
        cx.notify();
    }

    fn cancel_step_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.step_drag.is_none() {
            return;
        }
        cx.stop_active_drag(window);
        self.finish_step_drag(window, cx);
    }

    fn release_step_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.step_drag.is_some() && !cx.has_active_drag() {
            self.finish_step_drag(window, cx);
        }
    }

    pub(super) fn step_drag_release_watch(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.step_drag.as_ref()?;
        let view = cx.entity().downgrade();
        let watch = canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let released = view.update(cx, |_, cx| {
                        cx.defer_in(window, Self::release_step_drag);
                    });
                    if released.is_err() {
                        tracing::debug!("the action editor closed during a step drag");
                    }
                });
            },
        )
        .absolute()
        .size_0();
        Some(watch.into_any_element())
    }

    pub(super) fn render_step_grip(
        &self,
        i: usize,
        title: SharedString,
        glyph: Icon,
        glyph_color: Rgba,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let grip = div()
            .id(SharedString::from(format!("actions-step-grip-{i}")))
            .flex()
            .items_center()
            .child(icon(Icon::GripVertical, CARD_GLYPH, palette.text_faint));
        let Some(detail) = self.detail.as_ref() else {
            return grip.into_any_element();
        };
        if self.step_drag_blocked() {
            return grip.into_any_element();
        }
        let payload = StepDrag {
            action_id: detail.action.id,
            path: self.nav_path.clone(),
            from: i,
        };
        let ghost = StepDragGhost {
            title,
            glyph,
            glyph_color,
            text: palette.text_primary,
            surface: palette.elevated,
            border: palette.border_active,
        };
        let view = cx.entity().downgrade();
        grip.cursor(CursorStyle::OpenHand)
            .on_click(|_: &ClickEvent, _, cx| cx.stop_propagation())
            .on_drag(payload, move |drag, _offset, window, cx| {
                let from = drag.from;
                view.update(cx, |this, cx| this.begin_step_drag(from, window, cx))
                    .ok();
                cx.new(|_| ghost.clone())
            })
            .into_any_element()
    }

    pub(super) fn wire_step_row_drop(
        &self,
        row: gpui::Div,
        i: usize,
        total: usize,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let density = cx.density();
        let indicator = self.step_drop_indicator_slot().and_then(|slot| {
            let line = div()
                .absolute()
                .left(STEP_COL_W + spacing(Spacing::Xs, density))
                .right_0()
                .h(BORDER_THIN)
                .bg(palette.brand);
            if slot == i {
                Some(line.top(-STEP_GAP.half()))
            } else if slot == total && i + 1 == total {
                Some(line.bottom(-STEP_GAP.half()))
            } else {
                None
            }
        });
        row.relative()
            .when(self.is_step_dragged(i), |el| {
                el.opacity(DRAG_SOURCE_OPACITY)
            })
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<StepDrag>, _, cx| {
                    this.hover_step_row(i, event, cx)
                }),
            )
            .children(indicator)
    }

    pub(super) fn wire_step_list_drop(
        &self,
        list: gpui::Div,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        list.id("actions-step-list")
            .key_context(STEP_DRAG_CONTEXT)
            .when(self.step_drag.is_some(), |el| {
                el.track_focus(&self.step_drag_focus)
            })
            .on_action(cx.listener(|this, _: &StepDragCancel, window, cx| {
                this.cancel_step_drag(window, cx);
            }))
            .on_drag_move(cx.listener(|this, event: &DragMoveEvent<StepDrag>, _, cx| {
                this.hover_step_list(event, cx)
            }))
            .on_drop(
                cx.listener(|this, drag: &StepDrag, window, cx| this.drop_step(drag, window, cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use forge_storage::MockActionRepo;
    use forge_storage::MockMediaRepo;
    use gpui::{
        Entity, Modifiers, MouseButton, Point, TestAppContext, VisualTestContext, point, px, size,
    };

    use super::super::tests::{screen_parts, view_with};
    use super::*;
    use crate::actions_screen::editor::integration_gating::tests::detail;
    use crate::test_support::{runtime, toggled_step};
    use rstest::rstest;

    const FIRST: &str = "test.first";
    const SECOND: &str = "test.second";
    const THIRD: &str = "test.third";
    const ROW_INDEX: usize = 2;
    const ROW_TOP: f32 = 100.0;
    const ROW_WIDTH: f32 = 200.0;
    const ROW_HEIGHT: f32 = 40.0;
    const NUDGE: f32 = 0.5;
    const MAX_CHAIN_LEN: usize = 5;
    const SOURCE_HEIGHT: f32 = 40.0;
    const PRESS_AT: f32 = 10.0;
    const DRAG_TRAVEL: f32 = 20.0;
    const PROBE_X_FRACTION: f32 = 0.75;
    const PROBE_STEP: f32 = 4.0;

    #[rstest]
    #[case::top_edge(ROW_TOP, ROW_INDEX)]
    #[case::just_above_center(ROW_TOP + ROW_HEIGHT / 2.0 - NUDGE, ROW_INDEX)]
    #[case::exact_center(ROW_TOP + ROW_HEIGHT / 2.0, ROW_INDEX + 1)]
    #[case::bottom_edge(ROW_TOP + ROW_HEIGHT, ROW_INDEX + 1)]
    fn drop_slot_follows_pointer_side_of_row_center(#[case] pointer_y: f32, #[case] slot: usize) {
        let row = Bounds::new(
            point(px(0.0), px(ROW_TOP)),
            size(px(ROW_WIDTH), px(ROW_HEIGHT)),
        );

        assert_eq!(drop_slot_for_pointer(ROW_INDEX, px(pointer_y), row), slot);
    }

    mod moved_step_index {
        use rstest::rstest;

        use super::*;

        #[test]
        fn lands_between_neighbours_of_chosen_gap() {
            for len in 1..=MAX_CHAIN_LEN {
                for from in 0..len {
                    for slot in 0..=len {
                        let Some(to) = moved_step_index(from, slot, len) else {
                            continue;
                        };
                        let mut order: Vec<usize> = (0..len).collect();
                        let dragged = order.remove(from);
                        order.insert(to, dragged);
                        let expected = (
                            (0..slot).rev().find(|&k| k != from),
                            (slot..len).find(|&k| k != from),
                        );
                        let landed = (
                            to.checked_sub(1).map(|k| order[k]),
                            order.get(to + 1).copied(),
                        );
                        assert_eq!(landed, expected, "len {len} from {from} slot {slot}");
                    }
                }
            }
        }

        #[test]
        fn returns_none_only_for_gaps_beside_dragged_step() {
            for len in 1..=MAX_CHAIN_LEN {
                for from in 0..len {
                    for slot in 0..=len {
                        assert_eq!(
                            moved_step_index(from, slot, len).is_none(),
                            slot == from || slot == from + 1,
                            "len {len} from {from} slot {slot}"
                        );
                    }
                }
            }
        }

        #[rstest]
        #[case::dragged_index_past_end(3, 0, 3)]
        #[case::gap_past_end(0, 4, 3)]
        #[case::empty_chain(0, 0, 0)]
        fn returns_none_when_out_of_range(
            #[case] from: usize,
            #[case] slot: usize,
            #[case] len: usize,
        ) {
            assert_eq!(moved_step_index(from, slot, len), None);
        }
    }

    #[derive(Clone)]
    struct ForeignDrag;

    struct Ghost;

    impl Render for Ghost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    struct Host {
        screen: Option<Entity<ScreenActionsView>>,
        focus: FocusHandle,
        probe: Option<(ActionId, usize)>,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let source = div().id("drag-source").w_full().h(px(SOURCE_HEIGHT));
            let source = match self.probe {
                Some((action_id, from)) => source.on_drag(
                    StepDrag {
                        action_id,
                        path: Vec::new(),
                        from,
                    },
                    |_, _, _, cx| cx.new(|_| Ghost),
                ),
                None => source.on_drag(ForeignDrag, |_, _, _, cx| cx.new(|_| Ghost)),
            };
            div()
                .size_full()
                .flex()
                .flex_col()
                .track_focus(&self.focus)
                .child(source)
                .children(self.screen.clone())
        }
    }

    struct Store {
        current: Mutex<Action>,
        saved: Mutex<Vec<Action>>,
        failures_left: Mutex<usize>,
    }

    impl Store {
        fn save(&self, action: &Action) -> Result<(), forge_storage::StorageError> {
            let mut failures = self.failures_left.lock().unwrap();
            if *failures > 0 {
                *failures -= 1;
                return Err(forge_storage::StorageError::NotFound {
                    key: action.id.to_string(),
                });
            }
            self.saved.lock().unwrap().push(action.clone());
            *self.current.lock().unwrap() = action.clone();
            Ok(())
        }
    }

    struct Fixture<'a> {
        view: Entity<ActionEditor>,
        _tree: Entity<ActionTree>,
        _screen: Entity<ScreenActionsView>,
        host: Entity<Host>,
        store: Arc<Store>,
        rt: tokio::runtime::Runtime,
        vcx: &'a mut VisualTestContext,
    }

    fn chain() -> Vec<SubActionStep> {
        vec![
            toggled_step(FIRST, true),
            toggled_step(SECOND, false),
            toggled_step(THIRD, true),
        ]
    }

    fn order(kinds: [&str; 3]) -> Vec<String> {
        kinds.map(str::to_owned).to_vec()
    }

    fn kinds(action: &Action) -> Vec<String> {
        action
            .sub_actions
            .iter()
            .map(|step| step.kind_id.clone())
            .collect()
    }

    fn mount(cx: &mut TestAppContext, rendered: bool) -> Fixture<'_> {
        mount_failing(cx, rendered, 0)
    }

    fn mount_failing(cx: &mut TestAppContext, rendered: bool, failures: usize) -> Fixture<'_> {
        crate::test_support::install_language(forge_storage::Language::En);
        cx.update(|cx| cx.set_global(forge_components::Toasts::new()));
        cx.update(forge_ui_base::register_key_bindings);
        let rt = runtime();
        let opened = detail(chain());
        let store = Arc::new(Store {
            current: Mutex::new(opened.action.clone()),
            saved: Mutex::new(Vec::new()),
            failures_left: Mutex::new(failures),
        });
        let mut repo = MockActionRepo::new();
        let listed = Arc::clone(&store);
        repo.expect_list()
            .returning(move || Ok(vec![listed.current.lock().unwrap().clone()]));
        let fetched = Arc::clone(&store);
        repo.expect_get()
            .returning(move |_| Ok(Some(fetched.current.lock().unwrap().clone())));
        let saving = Arc::clone(&store);
        repo.expect_save()
            .returning(move |action| saving.save(action));
        let screen_view = view_with(
            cx,
            &rt,
            Vec::new(),
            MockMediaRepo::new(),
            SubActionRegistry::new(),
            Arc::new(repo),
        );
        crate::test_support::settle_runtime_work(cx, &rt);
        let action_id = opened.action.id;
        let (view, tree) = screen_parts(cx, &screen_view);
        tree.update(cx, |tree, _| tree.set_selected(Some(action_id)));
        view.update(cx, |view, _| {
            view.selected = Some(action_id);
            view.detail = Some(opened);
        });
        let screen = rendered.then(|| screen_view.clone());
        let (host, vcx) = cx.add_window_view(|_, cx| Host {
            screen,
            focus: cx.focus_handle(),
            probe: None,
        });
        Fixture {
            view,
            _tree: tree,
            _screen: screen_view,
            host,
            store,
            rt,
            vcx,
        }
    }

    impl Fixture<'_> {
        fn settle(&mut self) {
            crate::test_support::settle_runtime_work(self.vcx, &self.rt);
        }

        fn action_id(&mut self) -> ActionId {
            self.view
                .read_with(self.vcx, |view, _| view.detail.as_ref().unwrap().action.id)
        }

        fn payload(&mut self, from: usize) -> StepDrag {
            let action_id = self.action_id();
            let path = self
                .view
                .read_with(self.vcx, |view, _| view.nav_path.clone());
            StepDrag {
                action_id,
                path,
                from,
            }
        }

        fn focus_host(&mut self) {
            let focus = self.host.read_with(self.vcx, |host, _| host.focus.clone());
            self.vcx.update(|window, cx| window.focus(&focus, cx));
        }

        fn host_focused(&mut self) -> bool {
            let focus = self.host.read_with(self.vcx, |host, _| host.focus.clone());
            self.vcx.update(|window, _| focus.is_focused(window))
        }

        fn start_pointer_drag(&mut self) {
            let press: Point<Pixels> = point(px(PRESS_AT), px(PRESS_AT));
            self.vcx
                .simulate_mouse_down(press, MouseButton::Left, Modifiers::none());
            self.vcx.simulate_mouse_move(
                point(px(PRESS_AT + DRAG_TRAVEL), px(PRESS_AT)),
                MouseButton::Left,
                Modifiers::none(),
            );
        }

        fn release_pointer(&mut self) {
            self.vcx.simulate_mouse_up(
                point(px(PRESS_AT + DRAG_TRAVEL), px(PRESS_AT)),
                MouseButton::Left,
                Modifiers::none(),
            );
        }

        fn point_over_first_row(&mut self) -> Point<Pixels> {
            let last = chain().len() - 1;
            let action_id = self.action_id();
            self.host.update(self.vcx, |host, cx| {
                host.probe = Some((action_id, last));
                cx.notify();
            });
            self.settle();
            self.start_pointer_drag();
            self.begin(last);
            let viewport = self.vcx.update(|window, _| window.viewport_size());
            let x = viewport.width * PROBE_X_FRACTION;
            let mut y = px(SOURCE_HEIGHT);
            let mut found = None;
            while found.is_none() && y < viewport.height {
                let at = point(x, y);
                self.vcx
                    .simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
                if self.indicator() == Some(0) {
                    found = Some(at);
                }
                y += px(PROBE_STEP);
            }
            self.vcx.simulate_keystrokes("escape");
            found.unwrap()
        }

        fn begin(&mut self, from: usize) {
            let view = self.view.clone();
            self.vcx.update(|window, cx| {
                view.update(cx, |view, cx| view.begin_step_drag(from, window, cx));
            });
        }

        fn hover(&mut self, slot: usize) {
            self.view
                .update(self.vcx, |view, cx| view.set_step_drop_slot(Some(slot), cx));
        }

        fn drop_payload(&mut self, drag: StepDrag) {
            let view = self.view.clone();
            self.vcx.update(|window, cx| {
                view.update(cx, |view, cx| view.drop_step(&drag, window, cx));
            });
        }

        fn reorder(&mut self, from: usize, slot: usize) {
            let drag = self.payload(from);
            self.begin(from);
            self.hover(slot);
            self.drop_payload(drag);
        }

        fn drag_and_drop(&mut self, from: usize, slot: usize) {
            self.reorder(from, slot);
            self.settle();
        }

        fn saved_orders(&self) -> Vec<Vec<String>> {
            self.store.saved.lock().unwrap().iter().map(kinds).collect()
        }

        fn shown_order(&mut self) -> Vec<String> {
            self.view.read_with(self.vcx, |view, _| {
                kinds(&view.detail.as_ref().unwrap().action)
            })
        }

        fn save_idle(&mut self) -> bool {
            self.view
                .read_with(self.vcx, |view, _| view.action_writes.is_empty())
        }

        fn accepts(&mut self, drag: &StepDrag) -> bool {
            self.view
                .read_with(self.vcx, |view, _| view.accepts_step_drag(drag))
        }

        fn indicator(&mut self) -> Option<usize> {
            self.view
                .read_with(self.vcx, |view, _| view.step_drop_indicator_slot())
        }

        fn session_open(&mut self) -> bool {
            self.view
                .read_with(self.vcx, |view, _| view.step_drag.is_some())
        }

        fn pointer_dragging(&mut self) -> bool {
            self.vcx.update(|_, cx| cx.has_active_drag())
        }
    }

    type Arrange = fn(&mut Fixture<'_>, &mut StepDrag);

    type Block = fn(&mut ActionEditor);

    mod drop_step {
        use super::*;

        #[rstest]
        #[case::first_to_last_gap(0, 3, [SECOND, THIRD, FIRST])]
        #[case::last_to_first_gap(2, 0, [THIRD, FIRST, SECOND])]
        #[case::first_one_down(0, 2, [SECOND, FIRST, THIRD])]
        #[case::disabled_step_to_top(1, 0, [SECOND, FIRST, THIRD])]
        fn saves_chain_once_in_new_order(
            #[case] from: usize,
            #[case] slot: usize,
            #[case] expected: [&str; 3],
        ) {
            let mut cx = TestAppContext::single();
            let mut fixture = mount(&mut cx, false);

            fixture.drag_and_drop(from, slot);

            assert_eq!(fixture.saved_orders(), vec![order(expected)]);
        }

        #[rstest]
        #[case::gap_above(1)]
        #[case::gap_below(2)]
        fn saves_nothing_for_gap_beside_dragged_step(#[case] slot: usize) {
            let mut cx = TestAppContext::single();
            let mut fixture = mount(&mut cx, false);

            fixture.drag_and_drop(1, slot);

            assert!(fixture.saved_orders().is_empty());
        }

        #[gpui::test]
        fn saves_nothing_without_hovered_gap(cx: &mut TestAppContext) {
            let mut fixture = mount(cx, false);
            let drag = fixture.payload(0);
            fixture.begin(0);

            fixture.drop_payload(drag);
            fixture.settle();

            assert!(fixture.saved_orders().is_empty());
        }

        #[gpui::test]
        fn ends_drag_session(cx: &mut TestAppContext) {
            let mut fixture = mount(cx, false);

            fixture.drag_and_drop(0, 3);

            assert!(!fixture.session_open());
        }

        #[gpui::test]
        fn saves_nothing_for_payload_of_other_action(cx: &mut TestAppContext) {
            let mut fixture = mount(cx, false);
            let mut drag = fixture.payload(0);
            drag.action_id = ActionId::new();
            fixture.begin(0);
            fixture.hover(3);

            fixture.drop_payload(drag);
            fixture.settle();

            assert!(fixture.saved_orders().is_empty());
        }

        #[rstest]
        #[case::dragged_step_gone(2, 0)]
        #[case::hovered_gap_gone(0, 3)]
        fn saves_nothing_after_chain_shrank(#[case] from: usize, #[case] slot: usize) {
            let mut cx = TestAppContext::single();
            let mut fixture = mount(&mut cx, false);
            let drag = fixture.payload(from);
            fixture.begin(from);
            fixture.hover(slot);
            fixture.view.update(fixture.vcx, |view, _| {
                let detail = view.detail.as_mut().unwrap();
                detail.action.sub_actions.truncate(chain().len() - 1);
            });

            fixture.drop_payload(drag);
            fixture.settle();

            assert!(fixture.saved_orders().is_empty());
        }
    }

    mod accepts_step_drag {
        use super::*;

        #[rstest]
        #[case::visible_chain(true, |_: &mut Fixture<'_>, _: &mut StepDrag| {})]
        #[case::other_action(false, |_: &mut Fixture<'_>, drag: &mut StepDrag| {
            drag.action_id = ActionId::new();
        })]
        #[case::nested_chain(false, |_: &mut Fixture<'_>, drag: &mut StepDrag| {
            drag.path = vec![nav::NavFrame {
                step_index: 0,
                chain_key: FIRST.to_owned(),
                case_index: None,
            }];
        })]
        #[case::index_past_chain(false, |_: &mut Fixture<'_>, drag: &mut StepDrag| {
            drag.from = chain().len();
        })]
        #[case::no_action_open(false, |fixture: &mut Fixture<'_>, _: &mut StepDrag| {
            fixture
                .view
                .update(fixture.vcx, |view, _| view.detail = None);
        })]
        fn accepts_only_payload_of_visible_chain(#[case] accepted: bool, #[case] arrange: Arrange) {
            let mut cx = TestAppContext::single();
            let mut fixture = mount(&mut cx, false);
            let mut drag = fixture.payload(0);
            arrange(&mut fixture, &mut drag);

            assert_eq!(fixture.accepts(&drag), accepted);
        }

        #[rstest]
        #[case::dialog_open(|view: &mut ActionEditor| view.set_step_drag_locked(true))]
        #[case::step_menu_open(|view: &mut ActionEditor| view.step_open = Some(0))]
        fn refuses_payload_when_blocked(#[case] block: Block) {
            let mut cx = TestAppContext::single();
            let mut fixture = mount(&mut cx, false);
            let drag = fixture.payload(0);
            fixture.view.update(fixture.vcx, |view, _| block(view));

            assert!(!fixture.accepts(&drag));
        }
    }

    #[rstest]
    #[case::first_gap(0, Some(0))]
    #[case::gap_above_dragged(1, None)]
    #[case::gap_below_dragged(2, None)]
    #[case::last_gap(3, Some(3))]
    fn drop_indicator_shows_only_for_moving_gap(#[case] slot: usize, #[case] shown: Option<usize>) {
        let mut cx = TestAppContext::single();
        let mut fixture = mount(&mut cx, false);
        fixture.begin(1);

        fixture.hover(slot);

        assert_eq!(fixture.indicator(), shown);
    }

    mod escape {
        use super::*;

        fn escape_pointer_drag(fixture: &mut Fixture<'_>) {
            fixture.start_pointer_drag();
            fixture.begin(0);
            fixture.settle();

            fixture.vcx.simulate_keystrokes("escape");
        }

        #[gpui::test]
        fn stops_pointer_drag(cx: &mut TestAppContext) {
            let mut fixture = mount(cx, true);

            escape_pointer_drag(&mut fixture);

            assert!(!fixture.pointer_dragging());
        }

        #[gpui::test]
        fn ends_drag_session(cx: &mut TestAppContext) {
            let mut fixture = mount(cx, true);

            escape_pointer_drag(&mut fixture);

            assert!(!fixture.session_open());
        }

        #[gpui::test]
        fn restores_focus(cx: &mut TestAppContext) {
            let mut fixture = mount(cx, true);
            fixture.start_pointer_drag();
            fixture.focus_host();
            fixture.begin(0);
            fixture.settle();

            fixture.vcx.simulate_keystrokes("escape");

            assert!(fixture.host_focused());
        }

        #[gpui::test]
        fn restores_focus_after_press_inside_list(cx: &mut TestAppContext) {
            let mut fixture = mount(cx, true);
            let inside = fixture.point_over_first_row();
            fixture.settle();
            fixture.focus_host();
            fixture
                .vcx
                .simulate_mouse_down(inside, MouseButton::Left, Modifiers::none());
            fixture.begin(0);
            fixture.settle();

            fixture.vcx.simulate_keystrokes("escape");

            assert!(fixture.host_focused());
        }
    }

    mod drag_session {
        use super::*;

        #[gpui::test]
        fn survives_render_during_pointer_drag(cx: &mut TestAppContext) {
            let mut fixture = mount(cx, true);
            fixture.start_pointer_drag();
            fixture.begin(0);

            fixture.vcx.update(|window, _| window.refresh());
            fixture.settle();

            assert!(fixture.session_open());
        }

        #[gpui::test]
        fn ends_on_release_outside_list(cx: &mut TestAppContext) {
            let mut fixture = mount(cx, true);
            fixture.start_pointer_drag();
            fixture.begin(0);
            fixture.settle();

            fixture.release_pointer();
            fixture.settle();

            assert!(!fixture.session_open());
        }
    }

    #[gpui::test]
    fn press_inside_step_list_keeps_previous_focus(cx: &mut TestAppContext) {
        let mut fixture = mount(cx, true);
        let inside = fixture.point_over_first_row();
        fixture.settle();
        fixture.focus_host();

        fixture
            .vcx
            .simulate_mouse_down(inside, MouseButton::Left, Modifiers::none());

        assert!(fixture.host_focused());
    }

    mod reorder {
        use super::*;

        #[gpui::test]
        fn shows_both_moves_before_first_save_lands(cx: &mut TestAppContext) {
            let mut fixture = mount(cx, false);

            fixture.reorder(0, 3);
            fixture.reorder(0, 3);

            assert_eq!(fixture.shown_order(), order([THIRD, FIRST, SECOND]));
        }

        #[gpui::test]
        fn settles_with_both_moves(cx: &mut TestAppContext) {
            let mut fixture = mount(cx, false);
            fixture.reorder(0, 3);
            fixture.reorder(0, 3);

            fixture.settle();

            let both = order([THIRD, FIRST, SECOND]);
            assert_eq!(
                (
                    fixture.saved_orders().last().cloned(),
                    fixture.shown_order(),
                    fixture.save_idle()
                ),
                (Some(both.clone()), both, true)
            );
        }

        #[gpui::test]
        fn sends_only_latest_of_reorders_queued_behind_running_save(cx: &mut TestAppContext) {
            let mut fixture = mount(cx, false);
            fixture.reorder(0, 3);
            fixture.reorder(0, 3);
            fixture.reorder(0, 3);

            fixture.settle();

            assert_eq!(
                fixture.saved_orders(),
                vec![order([SECOND, THIRD, FIRST]), order([FIRST, SECOND, THIRD])]
            );
        }

        #[gpui::test]
        fn sends_reorder_queued_behind_failed_save(cx: &mut TestAppContext) {
            let mut fixture = mount_failing(cx, false, 1);
            fixture.reorder(0, 3);
            fixture.reorder(0, 3);

            fixture.settle();

            let both = order([THIRD, FIRST, SECOND]);
            assert_eq!(
                (fixture.saved_orders(), fixture.shown_order()),
                (vec![both.clone()], both)
            );
        }
    }

    mod apply_detail {
        use super::*;

        #[gpui::test]
        fn keeps_unsaved_order_during_save(cx: &mut TestAppContext) {
            let mut fixture = mount(cx, false);
            fixture.reorder(0, 3);
            let action_id = fixture.action_id();
            let stale = fixture.view.read_with(fixture.vcx, |view, _| {
                let mut stale = view.detail.clone().unwrap();
                stale.action.sub_actions = chain();
                stale
            });

            fixture.view.update(fixture.vcx, |view, cx| {
                view.apply_detail(action_id, stale, cx)
            });

            assert_eq!(fixture.shown_order(), order([SECOND, THIRD, FIRST]));
        }

        #[gpui::test]
        fn replaces_shown_order_when_no_save_running(cx: &mut TestAppContext) {
            let mut fixture = mount(cx, false);
            let action_id = fixture.action_id();
            let stored = fixture.view.read_with(fixture.vcx, |view, _| {
                let mut stored = view.detail.clone().unwrap();
                stored.action.sub_actions.reverse();
                stored
            });

            fixture.view.update(fixture.vcx, |view, cx| {
                view.apply_detail(action_id, stored, cx)
            });

            assert_eq!(fixture.shown_order(), order([THIRD, SECOND, FIRST]));
        }
    }
}

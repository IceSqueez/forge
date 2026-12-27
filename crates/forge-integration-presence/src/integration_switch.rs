use forge_components::Density;
use std::collections::HashSet;

use forge_components::{ForgePalette, integration_inactive_badge, tr};
use forge_events::DONATION_RECEIVED_KIND;
use forge_platform_core::IntegrationCategory;
use forge_types::IntegrationId;
use gpui::{App, Context, Entity, IntoElement, Subscription};

use crate::integration_lifecycle::IntegrationLifecycle;
use forge_host::BuiltinObject;
use forge_host::declarations;
use forge_integration_lifecycle::IntegrationSupervisor;
use forge_ui_base::integration_name;

#[derive(Clone)]
pub struct IntegrationSwitch {
    lifecycle: Entity<IntegrationLifecycle>,
    supervisor: IntegrationSupervisor<BuiltinObject>,
}

pub struct SwitchWatch {
    switch: IntegrationSwitch,
    off: HashSet<IntegrationId>,
    failed: HashSet<IntegrationId>,
    _observer: Subscription,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClosedGate {
    SwitchedOff(IntegrationId),
    Failed(IntegrationId),
}

impl ClosedGate {
    pub fn owner(&self) -> &IntegrationId {
        match self {
            ClosedGate::SwitchedOff(owner) | ClosedGate::Failed(owner) => owner,
        }
    }
}

impl IntegrationSwitch {
    pub fn new(
        lifecycle: Entity<IntegrationLifecycle>,
        supervisor: IntegrationSupervisor<BuiltinObject>,
    ) -> Self {
        Self {
            lifecycle,
            supervisor,
        }
    }

    fn enable(&self, id: &IntegrationId) {
        if let Some(slot) = self.supervisor.slot(id) {
            slot.request_enable();
        }
    }

    pub fn watch<V: 'static>(
        self,
        cx: &mut Context<V>,
        apply: impl Fn(&mut V, HashSet<IntegrationId>, &mut Context<V>) + 'static,
    ) -> SwitchWatch {
        let off = self.lifecycle.read(cx).switched_off();
        let failed = self.lifecycle.read(cx).failed();
        let observer = cx.observe(&self.lifecycle, move |view, lifecycle, cx| {
            let off = lifecycle.read(cx).switched_off();
            apply(view, off, cx);
            cx.notify();
        });
        SwitchWatch {
            switch: self,
            off,
            failed,
            _observer: observer,
        }
    }
}

impl SwitchWatch {
    pub fn replace(&mut self, off: HashSet<IntegrationId>, cx: &App) {
        self.off = off;
        self.sync_failed(cx);
    }

    fn sync_failed(&mut self, cx: &App) {
        self.failed = self.switch.lifecycle.read(cx).failed();
    }

    pub fn failed(&self) -> &HashSet<IntegrationId> {
        &self.failed
    }

    pub fn failed_owner<'a>(&self, owner: Option<&'a IntegrationId>) -> Option<&'a IntegrationId> {
        owner.filter(|id| self.failed.contains(*id))
    }

    pub fn off(&self) -> &HashSet<IntegrationId> {
        &self.off
    }

    pub fn switch(&self) -> IntegrationSwitch {
        self.switch.clone()
    }

    pub fn off_owner<'a>(&self, owner: Option<&'a IntegrationId>) -> Option<&'a IntegrationId> {
        owner.filter(|id| self.off.contains(*id))
    }

    pub fn uncovered_category(&self, kind_id: &str) -> Option<IntegrationCategory> {
        let category = required_category(kind_id)?;
        let mut providers = declarations()
            .into_iter()
            .filter(|declaration| declaration.category == category);
        providers
            .all(|declaration| self.off.contains(&declaration.id))
            .then_some(category)
    }

    pub fn is_off(&self, id: &IntegrationId) -> bool {
        self.off.contains(id)
    }

    pub fn enable(&self, id: &IntegrationId) {
        self.switch.enable(id);
    }
}

pub fn inactive_badge(
    owner: &IntegrationId,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    integration_inactive_badge(
        tr!(
            "integration_inactive_badge",
            name = integration_name(owner).to_string()
        ),
        palette,
        density,
        cx,
    )
}

fn required_category(kind_id: &str) -> Option<IntegrationCategory> {
    (kind_id == DONATION_RECEIVED_KIND).then_some(IntegrationCategory::DONATIONS)
}

pub(crate) fn category_members(kind_id: &str) -> Vec<IntegrationId> {
    let Some(category) = required_category(kind_id) else {
        return Vec::new();
    };
    declarations()
        .into_iter()
        .filter(|declaration| declaration.category == category)
        .map(|declaration| declaration.id)
        .collect()
}

pub fn category_inactive_badge(
    category: IntegrationCategory,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    integration_inactive_badge(
        tr!(
            "integration_inactive_category_badge",
            category = tr!(category.label_key())
        ),
        palette,
        density,
        cx,
    )
}

#[cfg(test)]
mod tests {

    use forge_storage::integration_enabled_key;
    use gpui::{AppContext, TestAppContext};
    use rstest::rstest;

    use super::*;
    use crate::test_support::{
        SettingWrite, declared, idle_supervisor, lifecycle_switch, pump, runtime, switch_lifecycle,
        test_backend,
    };
    use forge_integration_lifecycle::{LifecycleState, LifecycleStates};

    fn obs() -> IntegrationId {
        IntegrationId::new("obs")
    }

    fn twitch() -> IntegrationId {
        IntegrationId::new("twitch")
    }

    fn states(entries: &[(IntegrationId, LifecycleState)]) -> LifecycleStates {
        entries.iter().cloned().collect()
    }

    fn drain(writes: &mut tokio::sync::mpsc::UnboundedReceiver<SettingWrite>) -> Vec<SettingWrite> {
        std::iter::from_fn(|| writes.try_recv().ok()).collect()
    }

    struct Host {
        watch: Option<SwitchWatch>,
        applied: Vec<HashSet<IntegrationId>>,
    }

    fn watching(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        initial: LifecycleStates,
    ) -> (Entity<IntegrationLifecycle>, Entity<Host>) {
        let (lifecycle, switch) = lifecycle_switch(cx, rt, initial);
        let host = cx.update(|cx| {
            cx.new(|cx| Host {
                watch: Some(switch.watch(cx, |host: &mut Host, off, _cx| host.applied.push(off))),
                applied: Vec::new(),
            })
        });
        (lifecycle, host)
    }

    fn failed() -> LifecycleState {
        LifecycleState::Failed(crate::test_support::start_failure("token revoked"))
    }

    fn failed_set(host: &Entity<Host>, cx: &mut TestAppContext) -> HashSet<IntegrationId> {
        host.read_with(cx, |host, _| {
            host.watch
                .as_ref()
                .expect("the host keeps its watch")
                .failed()
                .clone()
        })
    }

    #[gpui::test]
    fn enable_persists_integration_enabled(cx: &mut TestAppContext) {
        let rt = runtime();
        let (settings, mut writes) = test_backend();
        let supervisor = idle_supervisor(&rt, settings.settings_repo(), &[obs()]);
        pump(&rt);
        drain(&mut writes);
        let switch = cx.update(|cx| {
            let lifecycle = cx.new(|_| IntegrationLifecycle::new(LifecycleStates::new()));
            IntegrationSwitch::new(lifecycle, supervisor)
        });

        switch.enable(&obs());
        pump(&rt);

        assert_eq!(
            drain(&mut writes),
            vec![(integration_enabled_key(&obs()), "true".to_owned())]
        );
    }

    #[gpui::test]
    fn enable_writes_nothing_for_unmanaged_integration(cx: &mut TestAppContext) {
        let rt = runtime();
        let (settings, mut writes) = test_backend();
        let supervisor = idle_supervisor(&rt, settings.settings_repo(), &[obs()]);
        pump(&rt);
        drain(&mut writes);
        let switch = cx.update(|cx| {
            let lifecycle = cx.new(|_| IntegrationLifecycle::new(LifecycleStates::new()));
            IntegrationSwitch::new(lifecycle, supervisor)
        });

        switch.enable(&twitch());
        pump(&rt);

        assert_eq!(drain(&mut writes), Vec::<SettingWrite>::new());
    }

    #[rstest]
    #[case::donation_trigger(DONATION_RECEIVED_KIND, &["donatello", "monobank"])]
    #[case::chat_trigger("twitch.chat", &[])]
    fn category_members_lists_serving_integrations(
        #[case] kind_id: &str,
        #[case] expected: &[&str],
    ) {
        assert_eq!(
            category_members(kind_id)
                .into_iter()
                .collect::<HashSet<_>>(),
            expected.iter().map(|id| IntegrationId::new(*id)).collect()
        );
    }

    mod watch {
        use super::*;

        #[gpui::test]
        fn starts_from_switched_off_set(cx: &mut TestAppContext) {
            let rt = runtime();
            let (_lifecycle, host) = watching(
                cx,
                &rt,
                states(&[
                    (obs(), LifecycleState::Disabled),
                    (twitch(), LifecycleState::Running),
                ]),
            );

            host.read_with(cx, |host, _| {
                assert_eq!(
                    host.watch.as_ref().map(SwitchWatch::off),
                    Some(&HashSet::from([obs()]))
                );
            });
        }

        #[gpui::test]
        fn receives_new_switched_off_set_on_lifecycle_change(cx: &mut TestAppContext) {
            let rt = runtime();
            let (lifecycle, host) =
                watching(cx, &rt, states(&[(twitch(), LifecycleState::Running)]));

            switch_lifecycle(
                cx,
                &lifecycle,
                states(&[
                    (twitch(), LifecycleState::Stopping),
                    (obs(), LifecycleState::Starting),
                ]),
            );

            host.read_with(cx, |host, _| {
                assert_eq!(host.applied, vec![HashSet::from([twitch()])]);
            });
        }

        #[gpui::test]
        fn uncategorised_trigger_is_never_uncovered(cx: &mut TestAppContext) {
            let rt = runtime();
            let off = HashSet::from([declared("donatello").id, declared("monobank").id, obs()]);
            let (_lifecycle, host) = watching(cx, &rt, LifecycleStates::new());

            let uncovered = host.update(cx, |host, cx| {
                let watch = host.watch.as_mut().expect("the host keeps its watch");
                watch.replace(off, cx);
                watch.uncovered_category("obs.scene.changed")
            });

            assert_eq!(uncovered, None);
        }

        #[gpui::test]
        fn starts_from_failed_set(cx: &mut TestAppContext) {
            let rt = runtime();
            let (_lifecycle, host) = watching(
                cx,
                &rt,
                states(&[(obs(), failed()), (twitch(), LifecycleState::Disabled)]),
            );

            assert_eq!(failed_set(&host, cx), HashSet::from([obs()]));
        }

        #[gpui::test]
        fn sync_failed_picks_up_new_failed_set(cx: &mut TestAppContext) {
            let rt = runtime();
            let (lifecycle, host) = watching(
                cx,
                &rt,
                states(&[(obs(), failed()), (twitch(), LifecycleState::Running)]),
            );

            switch_lifecycle(
                cx,
                &lifecycle,
                states(&[(obs(), LifecycleState::Running), (twitch(), failed())]),
            );
            host.update(cx, |host, cx| {
                if let Some(watch) = &mut host.watch {
                    watch.sync_failed(cx);
                }
            });

            assert_eq!(failed_set(&host, cx), HashSet::from([twitch()]));
        }

        #[rstest]
        #[case::off(Some("obs"), true)]
        #[case::running(Some("twitch"), false)]
        #[case::no_owner(None, false)]
        fn off_owner_is_set_only_for_switched_off_owner(
            #[case] owner: Option<&'static str>,
            #[case] flagged: bool,
        ) {
            let mut cx = TestAppContext::single();
            let rt = runtime();
            let owner = owner.map(IntegrationId::new);
            let (_lifecycle, host) = watching(
                &mut cx,
                &rt,
                states(&[
                    (obs(), LifecycleState::Disabled),
                    (twitch(), LifecycleState::Running),
                ]),
            );

            let off = host.read_with(&cx, |host, _| {
                host.watch
                    .as_ref()
                    .expect("the host keeps its watch")
                    .off_owner(owner.as_ref())
                    .cloned()
            });

            assert_eq!(off, owner.filter(|_| flagged));
        }

        #[rstest]
        #[case::failed(Some("obs"), true)]
        #[case::disabled(Some("twitch"), false)]
        #[case::no_owner(None, false)]
        fn failed_owner_is_set_only_for_failed_owner(
            #[case] owner: Option<&'static str>,
            #[case] flagged: bool,
        ) {
            let mut cx = TestAppContext::single();
            let rt = runtime();
            let owner = owner.map(IntegrationId::new);
            let (_lifecycle, host) = watching(
                &mut cx,
                &rt,
                states(&[(obs(), failed()), (twitch(), LifecycleState::Disabled)]),
            );

            let failed_owner = host.read_with(&cx, |host, _| {
                host.watch
                    .as_ref()
                    .expect("the host keeps its watch")
                    .failed_owner(owner.as_ref())
                    .cloned()
            });

            assert_eq!(failed_owner, owner.filter(|_| flagged));
        }

        #[rstest]
        #[case::none_off(&[], None)]
        #[case::donatello_off(&["donatello"], None)]
        #[case::monobank_off(&["monobank"], None)]
        #[case::both_off(&["donatello", "monobank"], Some(IntegrationCategory::DONATIONS))]
        fn donation_trigger_uncovered_only_when_every_service_is_off(
            #[case] off: &[&'static str],
            #[case] expected: Option<IntegrationCategory>,
        ) {
            let mut cx = TestAppContext::single();
            let rt = runtime();
            let off: HashSet<IntegrationId> =
                off.iter().copied().map(|id| declared(id).id).collect();
            let (_lifecycle, host) = watching(&mut cx, &rt, LifecycleStates::new());

            let uncovered = host.update(&mut cx, |host, cx| {
                let watch = host.watch.as_mut().expect("the host keeps its watch");
                watch.replace(off, cx);
                watch.uncovered_category(DONATION_RECEIVED_KIND)
            });

            assert_eq!(uncovered, expected);
        }
    }
}

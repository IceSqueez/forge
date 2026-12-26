use super::*;
use crate::actions_screen::sub_action_modal::SubFormTarget;
use forge_registry::{ScopeLevel, ScopedVariable, variables_in_scope};

impl ActionEditor {
    pub(super) fn step_scope(&self, target: SubFormTarget) -> Vec<ScopedVariable> {
        let Some(detail) = &self.detail else {
            return Vec::new();
        };
        scope_at(
            detail,
            &self.nav_path,
            target,
            &self.deps.sub_action_registry,
            &self.deps.trigger_registry,
        )
    }
}

fn scope_at(
    detail: &ActionDetail,
    nav_path: &[nav::NavFrame],
    target: SubFormTarget,
    sub_registry: &SubActionRegistry,
    trigger_registry: &TriggerRegistry,
) -> Vec<ScopedVariable> {
    let root = &detail.action.sub_actions;
    let items: Vec<Vec<nav::ChainItem>> = (0..=nav_path.len())
        .map(|depth| nav::resolve_chain(root, &nav_path[..depth]))
        .collect();
    let edited = match target {
        SubFormTarget::Edit(index) => index,
        SubFormTarget::Add => items.last().map_or(0, Vec::len),
    };
    let chains: Vec<Vec<SubActionStep>> =
        items.iter().map(|chain| nav::chain_steps(chain)).collect();
    let levels: Vec<ScopeLevel<'_>> = items
        .iter()
        .zip(&chains)
        .enumerate()
        .map(|(depth, (raw, chain))| ScopeLevel {
            chain,
            step_index: nav::steps_before(
                raw,
                nav_path.get(depth).map_or(edited, |frame| frame.step_index),
            ),
        })
        .collect();
    variables_in_scope(
        &detail.action,
        &levels,
        &detail.trigger_instances,
        sub_registry,
        trigger_registry,
    )
}

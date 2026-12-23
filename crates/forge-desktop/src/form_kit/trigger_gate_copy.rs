use forge_components::tr;
use forge_types::PermissionRung;

pub(crate) fn cooldown_suffix(secs: u32, global: bool) -> String {
    if global {
        tr!("triggers_cooldown_suffix_global", secs = secs)
    } else {
        tr!("triggers_cooldown_suffix_per_user", secs = secs)
    }
}

pub(crate) fn permission_rung_label(rung: PermissionRung) -> String {
    match rung {
        PermissionRung::Everyone => tr!("triggers_permission_rung_everyone"),
        PermissionRung::Subscriber => tr!("triggers_permission_rung_subscriber"),
        PermissionRung::Vip => tr!("triggers_permission_rung_vip"),
        PermissionRung::Moderator => tr!("triggers_permission_rung_moderator"),
        PermissionRung::Broadcaster => tr!("triggers_permission_rung_broadcaster"),
    }
}

pub(crate) fn permission_suffix(rung: PermissionRung) -> Option<String> {
    (rung > PermissionRung::Everyone).then(|| {
        let label = permission_rung_label(rung);
        tr!("triggers_permission_suffix", rung = label.as_str())
    })
}

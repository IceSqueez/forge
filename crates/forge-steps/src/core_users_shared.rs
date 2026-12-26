use forge_registry::{
    ActorRole, ActorSlot, CanonicalVariable, TemplateField, TextEditor, TextField,
};
use forge_storage::{GlobalsRepo, StorageError, UserGlobalKey, UserGlobalsRepo};
use forge_types::{ArgStack, MessageRef, PlatformId, Variant, variable_references};

use crate::step_messages;

const SINGLE_BROADCASTER_NAMESPACE: &str = "local";
const USER_LOGIN_TEMPLATE: &str = "%user_login%";
const BROADCASTER_ID_KEY: &str = "broadcaster_id";

pub(super) const USER_LOGIN: TemplateField = TemplateField {
    key: "user_login",
    label: "User Login",
    placeholder: USER_LOGIN_TEMPLATE,
    default: USER_LOGIN_TEMPLATE,
    required: true,
};

pub(super) const VAR_NAME: TextField = TextField {
    key: "var_name",
    label: "Variable Name",
    editor: TextEditor::Line {
        placeholder: "points",
    },
    default: "",
    required: true,
};

pub(super) async fn resolve_broadcaster_id(
    arg_stack: &ArgStack,
    globals: &dyn GlobalsRepo,
) -> Result<String, StorageError> {
    let resolved = match arg_stack.get(BROADCASTER_ID_KEY) {
        Some(value) => Some(value.to_string()),
        None => globals
            .peek(BROADCASTER_ID_KEY)
            .await?
            .map(|value| value.to_string()),
    };
    Ok(resolved
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| SINGLE_BROADCASTER_NAMESPACE.to_owned()))
}

pub(super) fn resolve_user_login(
    template: &str,
    arg_stack: &ArgStack,
) -> Result<String, MessageRef> {
    if let Some(missing) =
        variable_references(template).find(|name| arg_stack.resolve(name).is_none())
    {
        return Err(step_messages::user_login_unset(missing));
    }
    let login = normalized_login(&arg_stack.interpolate(template));
    if login.is_empty() {
        Err(step_messages::user_login_empty())
    } else {
        Ok(login)
    }
}

fn normalized_login(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix('@')
        .unwrap_or(trimmed)
        .trim_start()
        .to_lowercase()
}

enum ViewerResolution {
    Viewer {
        platform: PlatformId,
        viewer_id: String,
    },
    Provisional,
    Unidentifiable,
}

pub(super) async fn user_global_key(
    broadcaster_id: &str,
    login: &str,
    var_name: &str,
    arg_stack: &ArgStack,
    user_globals: &dyn UserGlobalsRepo,
) -> Result<UserGlobalKey, MessageRef> {
    match resolve_viewer(login, arg_stack, user_globals).await? {
        ViewerResolution::Viewer {
            platform,
            viewer_id,
        } => {
            user_globals
                .adopt_login(platform, &viewer_id, login)
                .await
                .map_err(forge_engine::storage_failed)?;
            Ok(UserGlobalKey::for_viewer(
                broadcaster_id,
                platform,
                &viewer_id,
                var_name,
            ))
        }
        ViewerResolution::Provisional => {
            Ok(UserGlobalKey::for_login(broadcaster_id, login, var_name))
        }
        ViewerResolution::Unidentifiable => Err(step_messages::user_not_identifiable(login)),
    }
}

pub(super) async fn read_user_global(
    broadcaster_id: &str,
    login: &str,
    var_name: &str,
    arg_stack: &ArgStack,
    user_globals: &dyn UserGlobalsRepo,
) -> Result<Option<Variant>, MessageRef> {
    let login_key = match resolve_viewer(login, arg_stack, user_globals).await? {
        ViewerResolution::Viewer {
            platform,
            viewer_id,
        } => {
            let viewer_key =
                UserGlobalKey::for_viewer(broadcaster_id, platform, &viewer_id, var_name);
            let stored = user_globals
                .get(&viewer_key)
                .await
                .map_err(forge_engine::storage_failed)?;
            if stored.is_some() || !platform.issues_unique_logins() {
                return Ok(stored);
            }
            UserGlobalKey::for_login(broadcaster_id, login, var_name)
        }
        ViewerResolution::Provisional => UserGlobalKey::for_login(broadcaster_id, login, var_name),
        ViewerResolution::Unidentifiable => {
            return Err(step_messages::user_not_identifiable(login));
        }
    };
    user_globals
        .get(&login_key)
        .await
        .map_err(forge_engine::storage_failed)
}

async fn resolve_viewer(
    login: &str,
    arg_stack: &ArgStack,
    user_globals: &dyn UserGlobalsRepo,
) -> Result<ViewerResolution, MessageRef> {
    if let Some((platform, viewer_id)) = unique_login_context_viewer(login, arg_stack) {
        return Ok(ViewerResolution::Viewer {
            platform,
            viewer_id,
        });
    }
    let principal_platform = actor_platform(arg_stack, ActorRole::Principal);
    if let Some(platform) = principal_platform.filter(|platform| !platform.issues_unique_logins()) {
        return Ok(
            match same_platform_context_viewer(login, platform, arg_stack) {
                Some(viewer_id) => ViewerResolution::Viewer {
                    platform,
                    viewer_id,
                },
                None => ViewerResolution::Unidentifiable,
            },
        );
    }
    let found = user_globals
        .find_viewer(login, principal_platform)
        .await
        .map_err(forge_engine::storage_failed)?;
    Ok(match found {
        Some((platform, viewer_id)) => ViewerResolution::Viewer {
            platform,
            viewer_id,
        },
        None => ViewerResolution::Provisional,
    })
}

fn unique_login_context_viewer(login: &str, arg_stack: &ArgStack) -> Option<(PlatformId, String)> {
    ActorRole::ALL.into_iter().find_map(|role| {
        let platform = actor_platform(arg_stack, role)?;
        if !platform.issues_unique_logins() {
            return None;
        }
        let actor_login = actor_text(arg_stack, role, ActorSlot::Login)?;
        if normalized_login(actor_login) != login {
            return None;
        }
        let viewer_id = actor_text(arg_stack, role, ActorSlot::Id)?;
        Some((platform, viewer_id.to_owned()))
    })
}

fn same_platform_context_viewer(
    login: &str,
    platform: PlatformId,
    arg_stack: &ArgStack,
) -> Option<String> {
    let mut matching_ids = ActorRole::ALL.into_iter().filter_map(|role| {
        if actor_platform(arg_stack, role) != Some(platform) {
            return None;
        }
        let viewer_id = actor_text(arg_stack, role, ActorSlot::Id)?;
        let names_this_actor = [ActorSlot::Login, ActorSlot::Name]
            .into_iter()
            .filter_map(|slot| actor_text(arg_stack, role, slot))
            .chain([viewer_id])
            .any(|handle| normalized_login(handle) == login);
        names_this_actor.then_some(viewer_id)
    });
    let first = matching_ids.next()?;
    matching_ids
        .all(|other| other == first)
        .then(|| first.to_owned())
}

fn actor_platform(arg_stack: &ArgStack, role: ActorRole) -> Option<PlatformId> {
    actor_text(arg_stack, role, ActorSlot::Platform).and_then(PlatformId::from_wire)
}

fn actor_text(arg_stack: &ArgStack, role: ActorRole, slot: ActorSlot) -> Option<&str> {
    match arg_stack.get(CanonicalVariable::actor(role, slot).name()) {
        Some(Variant::String(value)) if !value.trim().is_empty() => Some(value.trim()),
        _ => None,
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use forge_storage::{GlobalEntry, StorageError};
    use forge_types::Variant;

    struct FakeGlobals {
        broadcaster: Option<Variant>,
        forbid_get: bool,
    }

    struct UnreadableGlobals;

    #[async_trait]
    impl GlobalsRepo for UnreadableGlobals {
        async fn get(&self, _name: &str) -> Result<Option<Variant>, StorageError> {
            Err(StorageError::Connection {
                reason: "disk gone".to_owned(),
            })
        }
        async fn set(&self, _name: &str, _value: Variant, _p: bool) -> Result<(), StorageError> {
            Ok(())
        }
        async fn delete(&self, _name: &str) -> Result<bool, StorageError> {
            Ok(false)
        }
        async fn list(&self) -> Result<Vec<GlobalEntry>, StorageError> {
            Ok(vec![])
        }
        async fn incr(&self, _name: &str, _amount: i64) -> Result<Variant, StorageError> {
            Ok(Variant::Int(0))
        }

        async fn peek(
            &self,
            name: &str,
        ) -> Result<Option<forge_types::Variant>, forge_storage::StorageError> {
            forge_storage::GlobalsRepo::get(self, name).await
        }

        async fn persisted(&self, name: &str) -> Result<Option<bool>, forge_storage::StorageError> {
            Ok(forge_storage::GlobalsRepo::list(self)
                .await?
                .into_iter()
                .find(|entry| entry.name == name)
                .map(|entry| entry.persisted))
        }

        async fn set_persisted(
            &self,
            _name: &str,
            _persisted: bool,
        ) -> Result<bool, forge_storage::StorageError> {
            Err(forge_storage::StorageError::Connection {
                reason: "unavailable".to_owned(),
            })
        }

        async fn rename(
            &self,
            _old_name: &str,
            _new_name: &str,
        ) -> Result<(), forge_storage::StorageError> {
            Err(forge_storage::StorageError::Connection {
                reason: "unavailable".to_owned(),
            })
        }

        async fn rename_and_set(
            &self,
            _old_name: &str,
            _new_name: &str,
            _value: Variant,
            _persisted: bool,
        ) -> Result<(), forge_storage::StorageError> {
            Err(forge_storage::StorageError::Connection {
                reason: "unavailable".to_owned(),
            })
        }

        async fn count(&self) -> Result<usize, forge_storage::StorageError> {
            Ok(forge_storage::GlobalsRepo::list(self).await?.len())
        }

        async fn archive(&self, _name: &str) -> Result<bool, forge_storage::StorageError> {
            Err(forge_storage::StorageError::Connection {
                reason: "unavailable".to_owned(),
            })
        }

        async fn restore(&self, _name: &str) -> Result<bool, forge_storage::StorageError> {
            Err(forge_storage::StorageError::Connection {
                reason: "unavailable".to_owned(),
            })
        }

        async fn list_archived(
            &self,
        ) -> Result<Vec<forge_storage::GlobalEntry>, forge_storage::StorageError> {
            Ok(Vec::new())
        }

        async fn array_append(
            &self,
            _name: &str,
            _item: forge_types::Variant,
            _max_len: Option<usize>,
        ) -> Result<usize, forge_storage::StorageError> {
            Err(forge_storage::StorageError::Connection {
                reason: "unavailable".to_owned(),
            })
        }

        async fn array_remove(
            &self,
            _name: &str,
            _item: &forge_types::Variant,
            _remove_all: bool,
        ) -> Result<usize, forge_storage::StorageError> {
            Err(forge_storage::StorageError::Connection {
                reason: "unavailable".to_owned(),
            })
        }

        async fn toggle(&self, _name: &str) -> Result<bool, forge_storage::StorageError> {
            Err(forge_storage::StorageError::Connection {
                reason: "unavailable".to_owned(),
            })
        }
    }

    #[async_trait]
    impl GlobalsRepo for FakeGlobals {
        async fn get(&self, name: &str) -> Result<Option<Variant>, StorageError> {
            assert!(
                !self.forbid_get,
                "globals must not be consulted when scope carries broadcaster_id"
            );
            if name == "broadcaster_id" {
                Ok(self.broadcaster.clone())
            } else {
                Ok(None)
            }
        }
        async fn set(&self, _name: &str, _value: Variant, _p: bool) -> Result<(), StorageError> {
            Ok(())
        }
        async fn delete(&self, _name: &str) -> Result<bool, StorageError> {
            Ok(false)
        }
        async fn list(&self) -> Result<Vec<GlobalEntry>, StorageError> {
            Ok(vec![])
        }
        async fn incr(&self, _name: &str, _amount: i64) -> Result<Variant, StorageError> {
            Ok(Variant::Int(0))
        }

        async fn peek(
            &self,
            name: &str,
        ) -> Result<Option<forge_types::Variant>, forge_storage::StorageError> {
            forge_storage::GlobalsRepo::get(self, name).await
        }

        async fn persisted(&self, name: &str) -> Result<Option<bool>, forge_storage::StorageError> {
            Ok(forge_storage::GlobalsRepo::list(self)
                .await?
                .into_iter()
                .find(|entry| entry.name == name)
                .map(|entry| entry.persisted))
        }

        async fn set_persisted(
            &self,
            _name: &str,
            _persisted: bool,
        ) -> Result<bool, forge_storage::StorageError> {
            Err(forge_storage::StorageError::Connection {
                reason: "unavailable".to_owned(),
            })
        }

        async fn rename(
            &self,
            _old_name: &str,
            _new_name: &str,
        ) -> Result<(), forge_storage::StorageError> {
            Err(forge_storage::StorageError::Connection {
                reason: "unavailable".to_owned(),
            })
        }

        async fn rename_and_set(
            &self,
            _old_name: &str,
            _new_name: &str,
            _value: Variant,
            _persisted: bool,
        ) -> Result<(), forge_storage::StorageError> {
            Err(forge_storage::StorageError::Connection {
                reason: "unavailable".to_owned(),
            })
        }

        async fn count(&self) -> Result<usize, forge_storage::StorageError> {
            Ok(forge_storage::GlobalsRepo::list(self).await?.len())
        }

        async fn archive(&self, _name: &str) -> Result<bool, forge_storage::StorageError> {
            Err(forge_storage::StorageError::Connection {
                reason: "unavailable".to_owned(),
            })
        }

        async fn restore(&self, _name: &str) -> Result<bool, forge_storage::StorageError> {
            Err(forge_storage::StorageError::Connection {
                reason: "unavailable".to_owned(),
            })
        }

        async fn list_archived(
            &self,
        ) -> Result<Vec<forge_storage::GlobalEntry>, forge_storage::StorageError> {
            Ok(Vec::new())
        }

        async fn array_append(
            &self,
            _name: &str,
            _item: forge_types::Variant,
            _max_len: Option<usize>,
        ) -> Result<usize, forge_storage::StorageError> {
            Err(forge_storage::StorageError::Connection {
                reason: "unavailable".to_owned(),
            })
        }

        async fn array_remove(
            &self,
            _name: &str,
            _item: &forge_types::Variant,
            _remove_all: bool,
        ) -> Result<usize, forge_storage::StorageError> {
            Err(forge_storage::StorageError::Connection {
                reason: "unavailable".to_owned(),
            })
        }

        async fn toggle(&self, _name: &str) -> Result<bool, forge_storage::StorageError> {
            Err(forge_storage::StorageError::Connection {
                reason: "unavailable".to_owned(),
            })
        }
    }

    mod broadcaster_id {
        use super::*;

        #[tokio::test]
        async fn scope_value_wins_without_consulting_globals() {
            let stack = ArgStack::new().set(
                "broadcaster_id".to_owned(),
                Variant::String("chan-42".to_owned()),
            );
            let globals = FakeGlobals {
                broadcaster: Some(Variant::String("other".to_owned())),
                forbid_get: true,
            };
            assert_eq!(
                resolve_broadcaster_id(&stack, &globals).await.unwrap(),
                "chan-42"
            );
        }

        #[tokio::test]
        async fn falls_back_to_named_global_when_absent_from_scope() {
            let globals = FakeGlobals {
                broadcaster: Some(Variant::String("chan-from-global".to_owned())),
                forbid_get: false,
            };
            assert_eq!(
                resolve_broadcaster_id(&ArgStack::new(), &globals)
                    .await
                    .unwrap(),
                "chan-from-global"
            );
        }

        #[tokio::test]
        async fn uses_local_namespace_when_absent_everywhere() {
            let globals = FakeGlobals {
                broadcaster: None,
                forbid_get: false,
            };
            assert_eq!(
                resolve_broadcaster_id(&ArgStack::new(), &globals)
                    .await
                    .unwrap(),
                "local"
            );
        }

        #[tokio::test]
        async fn unreadable_globals_fail_instead_of_using_local_namespace() {
            let resolved = resolve_broadcaster_id(&ArgStack::new(), &UnreadableGlobals).await;

            assert!(
                matches!(resolved, Err(StorageError::Connection { .. })),
                "{resolved:?}"
            );
        }

        #[tokio::test]
        async fn empty_scope_value_uses_local_namespace() {
            let stack =
                ArgStack::new().set("broadcaster_id".to_owned(), Variant::String(String::new()));
            let globals = FakeGlobals {
                broadcaster: Some(Variant::String("unused".to_owned())),
                forbid_get: true,
            };

            assert_eq!(
                resolve_broadcaster_id(&stack, &globals).await.unwrap(),
                "local"
            );
        }
    }

    mod user_login {
        use super::*;
        use rstest::rstest;

        fn login_stack(login: &str) -> ArgStack {
            ArgStack::new().set("user_login".to_owned(), Variant::String(login.to_owned()))
        }

        #[rstest]
        #[case::trailing_space_after_at("%user_login%", login_stack("@Name "), "name")]
        #[case::padded_at_with_mixed_case("%user_login%", login_stack("  @ MiXeD"), "mixed")]
        #[case::plain("%user_login%", login_stack("viewer"), "viewer")]
        #[case::literal_template("  @Literal  ", ArgStack::new(), "literal")]
        fn is_normalized_to_bare_lowercase_login(
            #[case] template: &str,
            #[case] stack: ArgStack,
            #[case] expected: &str,
        ) {
            assert_eq!(
                resolve_user_login(template, &stack).as_deref(),
                Ok(expected)
            );
        }

        #[test]
        fn fails_naming_variable_when_not_in_scope() {
            let reason = resolve_user_login("%user_login%", &ArgStack::new()).unwrap_err();
            assert_eq!(reason.code(), &crate::step_messages::USER_LOGIN_UNSET);
            assert_eq!(
                reason.arg("variable"),
                Some(&forge_types::MessageArg::Verbatim(
                    forge_types::VerbatimText::new("user_login")
                ))
            );
        }

        #[rstest]
        #[case::empty_template("", ArgStack::new())]
        #[case::blank_template("   ", ArgStack::new())]
        #[case::bare_at("@", ArgStack::new())]
        #[case::empty_value("%user_login%", login_stack(""))]
        #[case::at_only_value("%user_login%", login_stack("  @  "))]
        fn fails_as_empty_when_resolving_to_nothing(
            #[case] template: &str,
            #[case] stack: ArgStack,
        ) {
            assert_eq!(
                resolve_user_login(template, &stack).unwrap_err().code(),
                &crate::step_messages::USER_LOGIN_EMPTY
            );
        }
    }
}

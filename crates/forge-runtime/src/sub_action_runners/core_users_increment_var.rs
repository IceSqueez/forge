use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRunner, TypedField,
};
use forge_storage::{GlobalsRepo, StorageError, UserGlobalsRepo};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use super::core_globals_shared::AMOUNT;
use super::core_users_shared::{
    USER_LOGIN, VAR_NAME, resolve_broadcaster_id, resolve_user_login, user_global_key,
};
use crate::engine::engine_messages;
use crate::sub_action_runners::step_messages;

const CONFIG: ConfigSpec = ConfigSpec::new(&[&USER_LOGIN, &VAR_NAME, &AMOUNT]);

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<(String, String, i64), ConfigProblem> {
    Ok((
        USER_LOGIN.read(config, args)?,
        VAR_NAME.read(config, args)?,
        AMOUNT.read(config, args)?,
    ))
}

pub struct CoreUsersIncrementVarRunner {
    globals: Arc<dyn GlobalsRepo>,
    user_globals: Arc<dyn UserGlobalsRepo>,
}

impl CoreUsersIncrementVarRunner {
    pub fn new(globals: Arc<dyn GlobalsRepo>, user_globals: Arc<dyn UserGlobalsRepo>) -> Self {
        Self {
            globals,
            user_globals,
        }
    }
}

impl StepCatalogEntry for CoreUsersIncrementVarRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Globals
    }
    fn label(&self) -> &str {
        "Increment User Variable"
    }
    fn summary(&self) -> &str {
        "Increment a numeric per-user variable by an amount"
    }
    fn search_text(&self) -> &str {
        "increment user variable per-user counter add"
    }
    fn icon_name(&self) -> &str {
        "user-plus"
    }
}

#[async_trait]
impl SubActionRunner for CoreUsersIncrementVarRunner {
    fn id(&self) -> &str {
        "core.users.increment_var"
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let (user_login_template, var_name, amount) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let user_login = match resolve_user_login(&user_login_template, ctx.arg_stack) {
            Ok(login) => login,
            Err(reason) => return (timer.failed(reason.into()), None),
        };

        let broadcaster_id =
            match resolve_broadcaster_id(ctx.arg_stack, self.globals.as_ref()).await {
                Ok(broadcaster_id) => broadcaster_id,
                Err(e) => {
                    return (
                        timer.failed(engine_messages::storage_failed(e).into()),
                        None,
                    );
                }
            };

        let key = match user_global_key(
            &broadcaster_id,
            &user_login,
            &var_name,
            ctx.arg_stack,
            self.user_globals.as_ref(),
        )
        .await
        {
            Ok(key) => key,
            Err(reason) => return (timer.failed(reason.into()), None),
        };

        let outcome = match self.user_globals.incr(&key, amount).await {
            Ok(_) => SubActionOutcome::Success,
            Err(StorageError::TypeMismatch { .. }) => {
                SubActionOutcome::Failed(step_messages::user_variable_not_numeric().into())
            }
            Err(e) => SubActionOutcome::Failed(engine_messages::storage_failed(e).into()),
        };

        (timer.finish(outcome), None)
    }
}

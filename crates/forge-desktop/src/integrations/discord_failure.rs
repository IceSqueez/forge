use forge_discord::DiscordError;

use crate::shared::repo_failure::RepoFailure;

pub(crate) fn discord_failure(error: DiscordError) -> RepoFailure {
    RepoFailure::shown(error.user_message(), error)
}

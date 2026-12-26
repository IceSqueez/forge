use forge_discord::DiscordError;

use forge_ui_base::RepoFailure;

pub(crate) fn discord_failure(error: DiscordError) -> RepoFailure {
    RepoFailure::shown(error.user_message(), error)
}

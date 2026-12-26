use forge_storage::StorageError;

#[derive(Debug, thiserror::Error)]
pub enum StepsError {
    #[error(transparent)]
    Storage(#[from] StorageError),

    #[error("compile: {0}")]
    ScriptCompile(String),

    #[error("invalid url")]
    InvalidUrl,

    #[error("only http and https urls are allowed")]
    SchemeNotAllowed,

    #[error("blocked: target resolves to a private or local address")]
    BlockedAddress,

    #[error("host did not resolve")]
    UnresolvableHost,

    #[error("too many redirects")]
    TooManyRedirects,

    #[error("request timed out")]
    Timeout,

    #[error("network error: {0}")]
    Network(String),
}

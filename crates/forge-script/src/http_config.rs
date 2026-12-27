use forge_storage::{SettingsRepo, StorageError, read_setting, read_setting_or_default};

use crate::settings;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptHttpConfig {
    pub allowed_domains: Vec<String>,
    pub max_calls_per_script: u32,
    pub timeout_ms: u32,
    pub allow_local: bool,
    pub max_response_bytes: u32,
}

impl Default for ScriptHttpConfig {
    fn default() -> Self {
        Self {
            allowed_domains: Vec::new(),
            max_calls_per_script: settings::HTTP_MAX_CALLS.codec().default,
            timeout_ms: settings::HTTP_TIMEOUT_MS.codec().default,
            allow_local: settings::HTTP_ALLOW_LOCAL.codec().default,
            max_response_bytes: settings::HTTP_MAX_RESPONSE_BYTES.codec().default,
        }
    }
}

impl ScriptHttpConfig {
    pub async fn read(repo: &dyn SettingsRepo) -> Self {
        let allowed_domains = match stored_script_http_allowed_domains(repo).await {
            Ok(domains) => domains,
            Err(error) => {
                tracing::warn!(
                    key = settings::HTTP_ALLOWED_DOMAINS.name(),
                    error = %error,
                    "stored setting cannot be read; using its default"
                );
                Vec::new()
            }
        };
        Self {
            allowed_domains,
            max_calls_per_script: read_setting_or_default(repo, &settings::HTTP_MAX_CALLS).await,
            timeout_ms: read_setting_or_default(repo, &settings::HTTP_TIMEOUT_MS).await,
            allow_local: read_setting_or_default(repo, &settings::HTTP_ALLOW_LOCAL).await,
            max_response_bytes: read_setting_or_default(repo, &settings::HTTP_MAX_RESPONSE_BYTES)
                .await,
        }
    }
}

pub async fn stored_script_http_allowed_domains(
    repo: &dyn SettingsRepo,
) -> Result<Vec<String>, StorageError> {
    read_setting(repo, &settings::HTTP_ALLOWED_DOMAINS).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_storage::test_support::MemorySettings;
    use rstest::rstest;

    #[test]
    fn default_config_is_deny_by_default() {
        let cfg = ScriptHttpConfig::default();
        assert!(cfg.allowed_domains.is_empty());
        assert!(!cfg.allow_local);
    }

    fn unreachable_store() -> MemorySettings {
        let store = MemorySettings::new();
        store.fail_reads(true);
        store
    }

    mod read {
        use super::*;

        #[tokio::test]
        async fn returns_defaults_when_keys_absent() {
            let cfg = ScriptHttpConfig::read(&MemorySettings::new()).await;
            let defaults = ScriptHttpConfig::default();
            assert_eq!(cfg.allowed_domains, defaults.allowed_domains);
            assert_eq!(cfg.max_calls_per_script, defaults.max_calls_per_script);
            assert_eq!(cfg.timeout_ms, defaults.timeout_ms);
            assert_eq!(cfg.allow_local, defaults.allow_local);
            assert_eq!(cfg.max_response_bytes, defaults.max_response_bytes);
        }

        #[tokio::test]
        async fn stays_deny_by_default_when_allowlist_cannot_be_read() {
            let cfg = ScriptHttpConfig::read(&unreachable_store()).await;

            assert!(cfg.allowed_domains.is_empty());
        }

        #[rstest]
        #[case::zero("0", 1, 100, 1_024)]
        #[case::one("1", 1, 100, 1_024)]
        #[case::two("2", 2, 100, 1_024)]
        #[case::ninety_nine("99", 99, 100, 1_024)]
        #[case::one_hundred("100", 100, 100, 1_024)]
        #[case::one_hundred_one("101", 100, 101, 1_024)]
        #[case::kib_minus_one("1023", 100, 1_023, 1_024)]
        #[case::kib("1024", 100, 1_024, 1_024)]
        #[case::kib_plus_one("1025", 100, 1_025, 1_025)]
        #[case::thirty_seconds_minus_one("29999", 100, 29_999, 29_999)]
        #[case::thirty_seconds("30000", 100, 30_000, 30_000)]
        #[case::thirty_seconds_plus_one("30001", 100, 30_000, 30_001)]
        #[case::ten_mib_minus_one("10485759", 100, 30_000, 10_485_759)]
        #[case::ten_mib("10485760", 100, 30_000, 10_485_760)]
        #[case::ten_mib_plus_one("10485761", 100, 30_000, 10_485_760)]
        #[tokio::test]
        async fn clamps_persisted_http_limits_into_sandbox_range(
            #[case] stored: &str,
            #[case] max_calls: u32,
            #[case] timeout_ms: u32,
            #[case] max_response_bytes: u32,
        ) {
            let store = MemorySettings::new();
            for setting in [
                &settings::HTTP_MAX_CALLS,
                &settings::HTTP_TIMEOUT_MS,
                &settings::HTTP_MAX_RESPONSE_BYTES,
            ] {
                store.seed_raw(setting, stored);
            }

            let cfg = ScriptHttpConfig::read(&store).await;

            assert_eq!(
                (
                    cfg.max_calls_per_script,
                    cfg.timeout_ms,
                    cfg.max_response_bytes
                ),
                (max_calls, timeout_ms, max_response_bytes)
            );
        }
    }

    mod stored_allowlist {
        use super::*;

        #[tokio::test]
        async fn reads_absent_value_as_empty() {
            let domains = stored_script_http_allowed_domains(&MemorySettings::new())
                .await
                .unwrap();

            assert!(domains.is_empty());
        }

        #[rstest]
        #[case::list(r#"["good.com","also.com"]"#, vec!["good.com", "also.com"])]
        #[case::empty_list("[]", vec![])]
        #[tokio::test]
        async fn reads_stored_json_list(#[case] raw: &str, #[case] expected: Vec<&str>) {
            let store = MemorySettings::new();
            store.seed_raw(&settings::HTTP_ALLOWED_DOMAINS, raw);

            let domains = stored_script_http_allowed_domains(&store).await.unwrap();

            assert_eq!(domains, expected);
        }

        #[tokio::test]
        async fn reports_store_failure_instead_of_empty_list() {
            let loaded = stored_script_http_allowed_domains(&unreachable_store()).await;

            assert!(matches!(loaded, Err(StorageError::Connection { .. })));
        }
    }
}

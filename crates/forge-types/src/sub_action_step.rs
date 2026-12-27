use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Variant;

pub type SubActionConfig = BTreeMap<String, Variant>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubActionStep {
    pub kind_id: String,
    #[serde(default)]
    pub config: SubActionConfig,
    #[serde(default = "enabled_when_absent")]
    pub enabled: bool,
    #[serde(default)]
    pub continue_on_error: bool,
    #[serde(default)]
    pub condition: Option<String>,
    pub label: Option<String>,
}

fn enabled_when_absent() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored_without(field: &str) -> SubActionStep {
        let mut stored = serde_json::json!({
            "kind_id": "core.log.write",
            "config": {},
            "enabled": false,
            "continue_on_error": true,
            "label": null,
        });
        stored.as_object_mut().unwrap().remove(field);
        serde_json::from_value(stored).unwrap()
    }

    #[test]
    fn missing_continue_on_error_reads_as_false() {
        assert!(!stored_without("continue_on_error").continue_on_error);
    }

    #[test]
    fn missing_enabled_reads_as_true() {
        assert!(stored_without("enabled").enabled);
    }
}

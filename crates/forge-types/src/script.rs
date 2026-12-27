use serde::{Deserialize, Serialize};

use crate::variant::VariantKind;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ScriptContract {
    pub inputs: Vec<ScriptInput>,
    pub returns: Option<VariantKind>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptInput {
    pub name: String,
    pub kind: VariantKind,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_contract_persisted_json_shape_names_every_field() {
        let contract = ScriptContract {
            inputs: vec![ScriptInput {
                name: "user".to_owned(),
                kind: VariantKind::String,
            }],
            returns: Some(VariantKind::Int),
        };
        assert_eq!(
            serde_json::to_value(&contract).unwrap(),
            serde_json::json!({
                "inputs": [{ "name": "user", "kind": "string" }],
                "returns": "int",
            })
        );
    }
}

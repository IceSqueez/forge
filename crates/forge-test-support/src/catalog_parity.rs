use std::collections::{BTreeMap, BTreeSet};

use crate::ftl_variables;
use forge_types::{MessageCatalog, MessageRef};

pub fn assert_localizes_exactly(catalog: &MessageCatalog, messages: &[MessageRef]) {
    let passed: BTreeMap<String, BTreeSet<String>> = messages
        .iter()
        .map(|message| {
            (
                message.code().ftl_key(),
                message.args().map(|(name, _)| name.to_owned()).collect(),
            )
        })
        .collect();
    let declared: BTreeSet<String> = catalog.codes.iter().map(|code| code.ftl_key()).collect();
    assert_eq!(
        declared,
        passed.keys().cloned().collect::<BTreeSet<_>>(),
        "declared codes"
    );
    for (language, ftl) in [("en", catalog.en_ftl), ("uk", catalog.uk_ftl)] {
        assert_eq!(ftl_variables(ftl), passed, "{language}");
    }
}

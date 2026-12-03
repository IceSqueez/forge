mod common;
use common::registry;

use forge_registry::FormField;

#[test]
fn placeholders_of_delivered_text_fields_read_as_examples() {
    let mut inspected = 0;
    let mut offenders = Vec::new();
    for descriptor in registry().all() {
        for sectioned in descriptor.config_fields().iter().filter(|s| s.delivered) {
            let FormField::Text { placeholder, .. } = &sectioned.field else {
                continue;
            };
            inspected += 1;
            if !placeholder.starts_with("e.g. ") {
                offenders.push(format!(
                    "{} {}: {placeholder:?}",
                    descriptor.id(),
                    sectioned.field.key()
                ));
            }
        }
    }
    assert!(inspected > 0, "no delivered text field was inspected");
    assert!(
        offenders.is_empty(),
        "placeholders that read as sent text: {offenders:?}"
    );
}

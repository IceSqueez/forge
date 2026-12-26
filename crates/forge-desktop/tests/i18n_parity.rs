use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

fn app_locale_path(locale: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("locales")
        .join(locale)
        .join("main.ftl")
}

fn ui_base_locale_path(locale: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("forge-ui-base")
        .join("locales")
        .join(locale)
        .join("ui_base.ftl")
}

fn binding_capture_locale_path(locale: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("forge-binding-capture")
        .join("locales")
        .join(locale)
        .join("binding_capture.ftl")
}

fn presence_locale_path(locale: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("forge-integration-presence")
        .join("locales")
        .join(locale)
        .join("integration_presence.ftl")
}

fn form_kit_locale_path(locale: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("forge-form-kit")
        .join("locales")
        .join(locale)
        .join("form_kit.ftl")
}

fn server_console_locale_path(locale: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("forge-server-console")
        .join("locales")
        .join(locale)
        .join("server_console.ftl")
}

fn run_kit_locale_path(locale: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("forge-run-kit")
        .join("locales")
        .join(locale)
        .join("run_kit.ftl")
}

fn automation_data_locale_path(locale: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("forge-automation-data")
        .join("locales")
        .join(locale)
        .join("automation_data.ftl")
}

fn maintenance_locale_path(locale: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("forge-maintenance")
        .join("locales")
        .join(locale)
        .join("maintenance.ftl")
}

fn audio_screens_locale_path(locale: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("forge-audio-screens")
        .join("locales")
        .join(locale)
        .join("audio_screens.ftl")
}

fn triggers_locale_path(locale: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("forge-triggers")
        .join("locales")
        .join(locale)
        .join("triggers.ftl")
}

fn actions_locale_path(locale: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("forge-actions")
        .join("locales")
        .join(locale)
        .join("actions.ftl")
}

fn audience_screens_locale_path(locale: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("forge-audience-screens")
        .join("locales")
        .join(locale)
        .join("audience_screens.ftl")
}

fn overlay_designer_locale_path(locale: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("forge-overlay-designer")
        .join("locales")
        .join(locale)
        .join("overlay_designer.ftl")
}

fn integration_screens_locale_path(locale: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("forge-integration-screens")
        .join("locales")
        .join(locale)
        .join("integration_screens.ftl")
}

fn settings_locale_path(locale: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("forge-settings")
        .join("locales")
        .join(locale)
        .join("settings.ftl")
}

fn kit_locale_path(locale: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("forge-components")
        .join("locales")
        .join(locale)
        .join("main.ftl")
}

fn load(locale: &str) -> String {
    format!("{}\n{}", load_app(locale), load_kit(locale))
}

fn load_app(locale: &str) -> String {
    format!(
        "{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
        read_catalog(&app_locale_path(locale)),
        read_catalog(&ui_base_locale_path(locale)),
        read_catalog(&binding_capture_locale_path(locale)),
        read_catalog(&presence_locale_path(locale)),
        read_catalog(&form_kit_locale_path(locale)),
        read_catalog(&server_console_locale_path(locale)),
        read_catalog(&run_kit_locale_path(locale)),
        read_catalog(&automation_data_locale_path(locale)),
        read_catalog(&maintenance_locale_path(locale)),
        read_catalog(&audio_screens_locale_path(locale)),
        read_catalog(&triggers_locale_path(locale)),
        read_catalog(&actions_locale_path(locale)),
        read_catalog(&audience_screens_locale_path(locale)),
        read_catalog(&overlay_designer_locale_path(locale)),
        read_catalog(&integration_screens_locale_path(locale)),
        read_catalog(&settings_locale_path(locale))
    )
}

fn load_kit(locale: &str) -> String {
    read_catalog(&kit_locale_path(locale))
}

fn read_catalog(path: &Path) -> String {
    let content = std::fs::read_to_string(path).unwrap_or_default();
    assert!(
        !content.is_empty(),
        "could not read locale catalog at {}",
        path.display()
    );
    content
}

fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'
}

fn message_key(line: &str) -> Option<&str> {
    if !line.as_bytes().first()?.is_ascii_lowercase() {
        return None;
    }
    let ident_len = line
        .bytes()
        .position(|byte| !is_ident_byte(byte))
        .unwrap_or(line.len());
    let (key, rest) = line.split_at(ident_len);
    (rest == " =" || rest.starts_with(" = ")).then_some(key)
}

fn message_keys(content: &str) -> Vec<String> {
    let mut keys = Vec::new();
    for raw in content.lines() {
        if let Some(key) = message_key(raw.trim_end()) {
            keys.push(key.to_owned());
        }
    }
    keys
}

fn placeholders_by_key(content: &str) -> BTreeMap<String, BTreeSet<String>> {
    let mut by_key: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut current: Option<String> = None;

    for raw in content.lines() {
        let line = raw.trim_end();
        let indented = line.starts_with(' ') || line.starts_with('\t');
        if !indented {
            current = None;
            if let Some(key) = message_key(line) {
                current = Some(key.to_owned());
                by_key.entry(key.to_owned()).or_default();
            }
        }
        let Some(key) = current.as_ref() else {
            continue;
        };
        let entry = by_key.entry(key.clone()).or_default();
        for name in placeholder_names(line) {
            entry.insert(name);
        }
    }

    by_key
}

fn placeholder_names(line: &str) -> Vec<String> {
    let bytes = line.as_bytes();
    let mut names = Vec::new();
    for (index, _) in line.match_indices('$') {
        let start = index + 1;
        let end = bytes[start..]
            .iter()
            .position(|b| !is_ident_byte(*b))
            .map_or(line.len(), |offset| start + offset);
        if end > start {
            names.push(line[start..end].to_owned());
        }
    }
    names
}

fn variants_by_key(content: &str) -> BTreeMap<String, BTreeSet<String>> {
    let mut by_key: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut current: Option<String> = None;

    for raw in content.lines() {
        let line = raw.trim_end();
        if !(line.starts_with(' ') || line.starts_with('\t')) {
            current = message_key(line).map(str::to_owned);
            continue;
        }
        let Some(key) = current.as_ref() else {
            continue;
        };
        let body = line.trim_start();
        let (marker, rest) = match body.strip_prefix("*[") {
            Some(rest) => ("*", rest),
            None => match body.strip_prefix('[') {
                Some(rest) => ("", rest),
                None => continue,
            },
        };
        let Some(end) = rest.find(']') else {
            continue;
        };
        by_key
            .entry(key.clone())
            .or_default()
            .insert(format!("{marker}[{}]", &rest[..end]));
    }

    by_key
}

#[test]
fn every_counted_message_offers_the_plural_categories_its_locale_needs() {
    for (locale, required) in [
        ("en", &["[one]", "*[other]"][..]),
        ("uk", &["[one]", "[few]", "*[other]"][..]),
    ] {
        let variants = variants_by_key(&load(locale));

        assert!(
            variants.contains_key("overlays_test_delivered")
                && variants.contains_key("overlays_test_preview_only"),
            "the parser found no variants for the counted delivery messages, making this vacuous"
        );

        let mut short = Vec::new();
        for (key, offered) in &variants {
            let missing: Vec<&str> = required
                .iter()
                .copied()
                .filter(|token| !offered.contains(*token))
                .collect();
            if !missing.is_empty() {
                short.push(format!("{key}: missing {missing:?} from {offered:?}"));
            }
        }

        assert!(
            short.is_empty(),
            "these {locale} messages read wrong for some counts:\n  {}",
            short.join("\n  ")
        );
    }
}

fn duplicates(keys: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut dups = Vec::new();
    for key in keys {
        if !seen.insert(key.as_str()) {
            dups.push(key.clone());
        }
    }
    dups
}

fn assert_identical_key_sets(label: &str, en_content: &str, uk_content: &str, anchor: &str) {
    let en_keys = message_keys(en_content);
    let uk_keys = message_keys(uk_content);

    assert!(
        en_keys.iter().any(|k| k == anchor),
        "parser failed to find anchor key `{anchor}` in the en {label} catalog"
    );

    let en: HashSet<&str> = en_keys.iter().map(String::as_str).collect();
    let uk: HashSet<&str> = uk_keys.iter().map(String::as_str).collect();

    let mut en_only: Vec<&str> = en.difference(&uk).copied().collect();
    let mut uk_only: Vec<&str> = uk.difference(&en).copied().collect();
    en_only.sort_unstable();
    uk_only.sort_unstable();

    assert!(
        en_only.is_empty() && uk_only.is_empty(),
        "{label} key sets diverge:\n  en-only ({}): {en_only:?}\n  uk-only ({}): {uk_only:?}",
        en_only.len(),
        uk_only.len()
    );
}

#[test]
fn en_and_uk_define_identical_app_message_key_sets() {
    assert_identical_key_sets("app", &load_app("en"), &load_app("uk"), "nav_home");
}

#[test]
fn en_and_uk_define_identical_kit_message_key_sets() {
    assert_identical_key_sets(
        "kit",
        &load_kit("en"),
        &load_kit("uk"),
        "widget_save_saving",
    );
}

#[test]
fn no_message_key_is_defined_twice_within_a_catalog_file() {
    for locale in ["en", "uk"] {
        for (label, content) in [("app", load_app(locale)), ("kit", load_kit(locale))] {
            let dups = duplicates(&message_keys(&content));
            assert!(
                dups.is_empty(),
                "{locale} {label} catalog defines these keys more than once: {dups:?}"
            );
        }
    }
}

#[test]
fn no_message_key_is_defined_in_both_the_app_and_kit_catalogs() {
    for locale in ["en", "uk"] {
        let app: HashSet<String> = message_keys(&load_app(locale)).into_iter().collect();
        let mut shadowed: Vec<String> = message_keys(&load_kit(locale))
            .into_iter()
            .filter(|key| app.contains(key))
            .collect();
        shadowed.sort_unstable();
        assert!(
            shadowed.is_empty(),
            "{locale} app and kit catalogs both define these keys, one silently shadows the other: {shadowed:?}"
        );
    }
}

#[test]
fn en_and_uk_reference_the_same_placeholders_in_every_message() {
    let en = placeholders_by_key(&load("en"));
    let uk = placeholders_by_key(&load("uk"));

    assert_eq!(
        en.get("hotkeys_conflict_body")
            .map(|args| args.iter().cloned().collect::<Vec<_>>()),
        Some(vec!["holder".to_owned()]),
        "parser failed to find the anchor placeholder, making this test vacuous"
    );

    let mut diverging = Vec::new();
    for (key, en_args) in &en {
        let Some(uk_args) = uk.get(key) else {
            continue;
        };
        if en_args != uk_args {
            diverging.push(format!("{key}: en={en_args:?} uk={uk_args:?}"));
        }
    }

    assert!(
        diverging.is_empty(),
        "these messages reference different placeholders per locale:\n  {}",
        diverging.join("\n  ")
    );
}

fn tr_calls(root: &Path) -> BTreeMap<String, BTreeSet<String>> {
    let mut calls: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let Ok(content) = std::fs::read_to_string(&path) else {
                    continue;
                };
                collect_tr_calls(&content, &mut calls);
            }
        }
    }
    calls
}

fn collect_tr_calls(content: &str, calls: &mut BTreeMap<String, BTreeSet<String>>) {
    let bytes = content.as_bytes();
    for (index, _) in content.match_indices("tr!(") {
        if index > 0 && (bytes[index - 1].is_ascii_alphanumeric() || bytes[index - 1] == b'_') {
            continue;
        }
        let Some(body) = call_body(content, index + "tr!(".len()) else {
            continue;
        };
        let mut cursor = body.trim_start();
        let leading = body.len() - cursor.len();
        if !cursor.starts_with('"') {
            continue;
        }
        cursor = &cursor[1..];
        let Some(end) = cursor.find('"') else {
            continue;
        };
        let key = cursor[..end].to_owned();
        if key.is_empty() || !key.bytes().all(is_ident_byte) {
            continue;
        }
        let rest = &body[leading + 1 + end + 1..];
        let entry = calls.entry(key).or_default();
        for argument in argument_names(rest) {
            entry.insert(argument);
        }
    }
}

fn call_body(content: &str, start: usize) -> Option<&str> {
    let bytes = content.as_bytes();
    let mut cursor = start;
    let mut depth = 1usize;
    while cursor < bytes.len() {
        match bytes[cursor] {
            b'"' => {
                cursor += 1;
                while cursor < bytes.len() && bytes[cursor] != b'"' {
                    cursor += if bytes[cursor] == b'\\' { 2 } else { 1 };
                }
            }
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&content[start..cursor]);
                }
            }
            _ => {}
        }
        cursor += 1;
    }
    None
}

fn argument_names(rest: &str) -> Vec<String> {
    let bytes = rest.as_bytes();
    let mut names = Vec::new();
    let mut depth = 0usize;
    let mut cursor = 0usize;
    let mut at_argument_start = true;
    while cursor < bytes.len() {
        match bytes[cursor] {
            b'"' => {
                at_argument_start = false;
                cursor += 1;
                while cursor < bytes.len() && bytes[cursor] != b'"' {
                    cursor += if bytes[cursor] == b'\\' { 2 } else { 1 };
                }
            }
            b'(' | b'[' | b'{' => {
                at_argument_start = false;
                depth += 1;
            }
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => at_argument_start = true,
            b' ' | b'\n' | b'\r' | b'\t' => {}
            _ if at_argument_start => {
                at_argument_start = false;
                let start = cursor;
                while cursor < bytes.len()
                    && (bytes[cursor].is_ascii_alphanumeric() || bytes[cursor] == b'_')
                {
                    cursor += 1;
                }
                let name = &rest[start..cursor];
                let tail = rest[cursor..].trim_start();
                if !name.is_empty()
                    && tail.starts_with('=')
                    && !tail.starts_with("==")
                    && name.bytes().all(is_ident_byte)
                {
                    names.push(name.to_owned());
                }
                continue;
            }
            _ => {}
        }
        cursor += 1;
    }
    names
}

fn source_tr_calls() -> BTreeMap<String, BTreeSet<String>> {
    let crates = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut calls = tr_calls(&crates.join("forge-desktop").join("src"));
    for other in [
        "forge-ui-base",
        "forge-binding-capture",
        "forge-integration-presence",
        "forge-form-kit",
        "forge-server-console",
        "forge-run-kit",
        "forge-automation-data",
        "forge-maintenance",
        "forge-audio-screens",
        "forge-triggers",
        "forge-actions",
        "forge-audience-screens",
        "forge-overlay-designer",
        "forge-integration-screens",
        "forge-settings",
        "forge-components",
    ] {
        for (key, args) in tr_calls(&crates.join(other).join("src")) {
            calls.entry(key).or_default().extend(args);
        }
    }
    calls
}

#[test]
fn every_tr_key_used_in_the_source_tree_exists_in_the_catalogs() {
    let used: BTreeSet<String> = source_tr_calls().into_keys().collect();

    assert!(
        used.len() > 500,
        "expected the source tree to reference many keys, found {}",
        used.len()
    );

    let defined: BTreeSet<String> = message_keys(&load("en")).into_iter().collect();
    let missing: Vec<&String> = used.difference(&defined).collect();

    assert!(
        missing.is_empty(),
        "these keys are used in code but absent from the catalog: {missing:?}"
    );
}

#[test]
fn every_tr_call_site_passes_exactly_the_arguments_its_message_declares() {
    let calls = source_tr_calls();
    let declared = placeholders_by_key(&load("en"));

    let anchor = calls
        .get("overlays_icon_import_not_image")
        .map(|args| args.iter().cloned().collect::<Vec<_>>());
    assert_eq!(
        anchor,
        Some(vec!["file".to_owned(), "format".to_owned()]),
        "the parser failed to read a known multi-argument call, making this test vacuous"
    );

    let mut diverging = Vec::new();
    for (key, passed) in &calls {
        let Some(expected) = declared.get(key) else {
            continue;
        };
        if passed != expected {
            diverging.push(format!("{key}: code={passed:?} catalog={expected:?}"));
        }
    }

    assert!(
        diverging.is_empty(),
        "these messages are called with arguments they do not declare:\n  {}",
        diverging.join("\n  ")
    );
}

#[test]
fn rollback_messages_picked_by_data_outcome_take_the_same_arguments_in_both_locales() {
    let expected: BTreeSet<String> = ["failed", "reason", "restored"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    for locale in ["en", "uk"] {
        let declared = placeholders_by_key(&load(locale));
        for key in [
            "update_report_rolled_back",
            "update_report_rolled_back_data_restored",
            "update_report_rolled_back_data_failed",
        ] {
            assert_eq!(
                declared.get(key),
                Some(&expected),
                "{locale} {key} does not take the arguments the runtime-picked call passes"
            );
        }
    }
}

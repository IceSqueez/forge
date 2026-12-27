use std::collections::HashSet;
use std::ops::{Range, RangeInclusive};
use std::sync::LazyLock;

use forge_speech_types::LanguageCode;
use forge_types::is_bot_account;

mod language;
mod pattern;
mod spoken_words;
mod trace;

pub use language::{DetectionOutcome, LanguageDetector};
pub use pattern::{CompiledPattern, PatternError};
pub use spoken_words::spoken_words;
pub use trace::{AppliedReplacement, ReplacementOrigin};

use trace::{EditLog, Unlogged};

const CENSOR_TOKEN: &str = "[beep]";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PipelineResult {
    Speak(String),
    Skip { reason: SkipReason },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipRule {
    ContainsUrl,
    StartsWithPrefix,
    FromBotAccount,
    ExceedsMaxLength,
    RepeatsRecentMessage,
    EmoteOnly,
    MostlyNonLatin,
    CustomRegex,
}

impl SkipRule {
    pub const fn token(self) -> &'static str {
        match self {
            Self::ContainsUrl => "contains_url",
            Self::StartsWithPrefix => "starts_with_prefix",
            Self::FromBotAccount => "from_bot_account",
            Self::ExceedsMaxLength => "exceeds_max_length",
            Self::RepeatsRecentMessage => "repeats_recent_message",
            Self::EmoteOnly => "emote_only",
            Self::MostlyNonLatin => "mostly_non_latin",
            Self::CustomRegex => "custom_regex",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkipReason {
    MatchedSkipRule(SkipRule),
    BlockedByWordFilter,
    EmptyAfterProcessing,
}

#[derive(Debug, Clone)]
pub struct StageOutcome {
    pub stage: StageName,
    pub input: String,
    pub output: String,
    pub action: StageAction,
    pub replacements: Vec<AppliedReplacement>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageName {
    SkipRules,
    WordBlocklist,
    TextReplacements,
    Output,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageAction {
    PassedThrough,
    Transformed,
    Skipped { reason: SkipReason },
}

#[derive(Debug, Clone, Default)]
pub struct EmoteTokenSet {
    pub tokens: HashSet<String>,
}

impl EmoteTokenSet {
    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }

    fn merged_with(&self, other: &EmoteTokenSet) -> EmoteTokenSet {
        EmoteTokenSet {
            tokens: self.tokens.union(&other.tokens).cloned().collect(),
        }
    }
}

impl FromIterator<String> for EmoteTokenSet {
    fn from_iter<I: IntoIterator<Item = String>>(iter: I) -> Self {
        Self {
            tokens: iter.into_iter().collect(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum ReplacementRule {
    Text {
        pattern: String,
        replacement: String,
    },
    WholeWord {
        pattern: String,
        replacement: String,
    },
    Regex {
        compiled: CompiledPattern,
        replacement: String,
    },
    LinkWord {
        compiled: CompiledPattern,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlocklistMode {
    Censor,
    SkipMessage,
}

#[derive(Debug, Clone, Default)]
pub struct SkipRulesConfig {
    pub contains_url: bool,
    pub skip_prefix: Option<String>,
    pub from_bot_accounts: bool,
    pub bot_accounts: Vec<String>,
    pub max_chars: Option<usize>,
    pub repeat_of_recent: bool,
    pub emote_only: bool,
    pub mostly_non_latin: bool,
    pub custom_regexes: Vec<CompiledPattern>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmoteTreatment {
    Keep,
    StripTwitch,
    ToWord,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputConfig {
    pub read_display_name_first: bool,
    pub emote_treatment: EmoteTreatment,
    pub strip_emoji: bool,
    pub sanitize_punctuation: bool,
    pub max_duration_secs: Option<u32>,
    pub language_aware_voice: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct PipelineContext<'a> {
    pub viewer_name: &'a str,
    pub recent_messages: &'a [String],
    pub speech_language: Option<LanguageCode>,
}

#[derive(Debug, Clone)]
pub struct PipelineConfig {
    pub emote_tokens: EmoteTokenSet,
    pub skip_rules: SkipRulesConfig,
    pub replacement_rules: Vec<ReplacementRule>,
    pub word_blocklist: Vec<String>,
    pub blocklist_mode: BlocklistMode,
    pub output: OutputConfig,
    pub strip_reward_emotes: bool,
}

impl PipelineConfig {
    pub fn with_message_emotes(&self, message_emotes: &EmoteTokenSet) -> PipelineConfig {
        PipelineConfig {
            emote_tokens: self.emote_tokens.merged_with(message_emotes),
            ..self.clone()
        }
    }
}

const MISC_SYMBOLS_AND_DINGBATS: RangeInclusive<u32> = 0x2600..=0x27BF;
const PICTOGRAPH_PLANES: RangeInclusive<u32> = 0x1F000..=0x1FAFF;
const VARIATION_SELECTORS: RangeInclusive<u32> = 0xFE00..=0xFE0F;
const ZERO_WIDTH_JOINER: u32 = 0x200D;
const COMBINING_KEYCAP: u32 = 0x20E3;
const TAG_CHARACTERS: RangeInclusive<u32> = 0xE0020..=0xE007F;
const WATCH_AND_HOURGLASS: RangeInclusive<u32> = 0x231A..=0x231B;
const MEDIA_CONTROLS: RangeInclusive<u32> = 0x23E9..=0x23FA;
const DOUBLE_EXCLAMATION: u32 = 0x203C;
const EXCLAMATION_QUESTION: u32 = 0x2049;
const DIAGONAL_ARROWS: RangeInclusive<u32> = 0x2194..=0x2199;
const HOOKED_ARROWS: RangeInclusive<u32> = 0x21A9..=0x21AA;
const CURVED_ARROWS: RangeInclusive<u32> = 0x2934..=0x2935;
const ARROW_SHAPES: RangeInclusive<u32> = 0x2B05..=0x2B07;
const LARGE_SQUARES: RangeInclusive<u32> = 0x2B1B..=0x2B1C;
const STAR_AND_CIRCLE: [u32; 2] = [0x2B50, 0x2B55];
const WAVY_DASH_AND_ALTERNATION_MARK: [u32; 2] = [0x3030, 0x303D];
const CIRCLED_IDEOGRAPHS: [u32; 2] = [0x3297, 0x3299];

fn is_emoji_char(c: char) -> bool {
    let cp = c as u32;
    MISC_SYMBOLS_AND_DINGBATS.contains(&cp)
        || PICTOGRAPH_PLANES.contains(&cp)
        || VARIATION_SELECTORS.contains(&cp)
        || TAG_CHARACTERS.contains(&cp)
        || WATCH_AND_HOURGLASS.contains(&cp)
        || MEDIA_CONTROLS.contains(&cp)
        || DIAGONAL_ARROWS.contains(&cp)
        || HOOKED_ARROWS.contains(&cp)
        || CURVED_ARROWS.contains(&cp)
        || ARROW_SHAPES.contains(&cp)
        || LARGE_SQUARES.contains(&cp)
        || [
            ZERO_WIDTH_JOINER,
            COMBINING_KEYCAP,
            DOUBLE_EXCLAMATION,
            EXCLAMATION_QUESTION,
        ]
        .contains(&cp)
        || STAR_AND_CIRCLE.contains(&cp)
        || WAVY_DASH_AND_ALTERNATION_MARK.contains(&cp)
        || CIRCLED_IDEOGRAPHS.contains(&cp)
}

const SOFT_HYPHEN: RangeInclusive<u32> = 0x00AD..=0x00AD;
const COMBINING_GRAPHEME_JOINER: RangeInclusive<u32> = 0x034F..=0x034F;
const ARABIC_LETTER_MARK: RangeInclusive<u32> = 0x061C..=0x061C;
const HANGUL_JAMO_FILLERS: RangeInclusive<u32> = 0x115F..=0x1160;
const KHMER_INHERENT_VOWELS: RangeInclusive<u32> = 0x17B4..=0x17B5;
const MONGOLIAN_FORMAT_CONTROLS: RangeInclusive<u32> = 0x180B..=0x180F;
const ZERO_WIDTH_AND_DIRECTION_MARKS: RangeInclusive<u32> = 0x200B..=0x200F;
const BIDI_EMBEDDINGS: RangeInclusive<u32> = 0x202A..=0x202E;
const WORD_JOINER_AND_INVISIBLE_OPERATORS: RangeInclusive<u32> = 0x2060..=0x206F;
const BRAILLE_BLANK: RangeInclusive<u32> = 0x2800..=0x2800;
const HANGUL_FILLER: RangeInclusive<u32> = 0x3164..=0x3164;
const BYTE_ORDER_MARK: RangeInclusive<u32> = 0xFEFF..=0xFEFF;
const HALFWIDTH_HANGUL_FILLER: RangeInclusive<u32> = 0xFFA0..=0xFFA0;
const SPECIALS_RESERVED_AND_ANNOTATIONS: RangeInclusive<u32> = 0xFFF0..=0xFFFB;
const SHORTHAND_FORMAT_CONTROLS: RangeInclusive<u32> = 0x1BCA0..=0x1BCA3;
const MUSICAL_FORMAT_CONTROLS: RangeInclusive<u32> = 0x1D173..=0x1D17A;
const TAGS_AND_VARIATION_SELECTORS_SUPPLEMENT: RangeInclusive<u32> = 0xE0000..=0xE0FFF;

const INVISIBLE_CHARS: [RangeInclusive<u32>; 18] = [
    SOFT_HYPHEN,
    COMBINING_GRAPHEME_JOINER,
    ARABIC_LETTER_MARK,
    HANGUL_JAMO_FILLERS,
    KHMER_INHERENT_VOWELS,
    MONGOLIAN_FORMAT_CONTROLS,
    ZERO_WIDTH_AND_DIRECTION_MARKS,
    BIDI_EMBEDDINGS,
    WORD_JOINER_AND_INVISIBLE_OPERATORS,
    BRAILLE_BLANK,
    HANGUL_FILLER,
    VARIATION_SELECTORS,
    BYTE_ORDER_MARK,
    HALFWIDTH_HANGUL_FILLER,
    SPECIALS_RESERVED_AND_ANNOTATIONS,
    SHORTHAND_FORMAT_CONTROLS,
    MUSICAL_FORMAT_CONTROLS,
    TAGS_AND_VARIATION_SELECTORS_SUPPLEMENT,
];

fn is_invisible_char(c: char) -> bool {
    let cp = c as u32;
    (c.is_control() && !c.is_whitespace())
        || INVISIBLE_CHARS.iter().any(|range| range.contains(&cp))
}

#[derive(Debug, Clone, Copy)]
struct Unspoken {
    emoji: bool,
}

impl Unspoken {
    const INVISIBLE_ONLY: Unspoken = Unspoken { emoji: false };

    fn in_output(output: &OutputConfig) -> Unspoken {
        Unspoken {
            emoji: output.strip_emoji,
        }
    }

    fn contains(self, c: char) -> bool {
        is_invisible_char(c) || (self.emoji && is_emoji_char(c))
    }
}

fn spoken_text(text: &str, unspoken: Unspoken) -> String {
    let kept: String = text.chars().filter(|&c| !unspoken.contains(c)).collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn strip_emote_tokens(text: &str, tokens: &EmoteTokenSet) -> String {
    strip_emote_tokens_logged(text, tokens, &mut Unlogged)
}

fn strip_emote_tokens_logged(text: &str, tokens: &EmoteTokenSet, log: &mut impl EditLog) -> String {
    if tokens.tokens.is_empty() {
        return text.to_owned();
    }
    let mut result = String::with_capacity(text.len());
    let mut gap_start = 0usize;
    for word in word_ranges(text)
        .into_iter()
        .filter(|word| !tokens.tokens.contains(&text[word.clone()]))
    {
        let separator = if result.is_empty() { "" } else { " " };
        replace_gap(&text[gap_start..word.start], separator, &mut result, log);
        result.push_str(&text[word.clone()]);
        gap_start = word.end;
    }
    replace_gap(&text[gap_start..], "", &mut result, log);
    result
}

fn word_ranges(text: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut word_start: Option<usize> = None;
    for (at, c) in text.char_indices() {
        match (c.is_whitespace(), word_start) {
            (true, Some(start)) => {
                ranges.push(start..at);
                word_start = None;
            }
            (false, None) => word_start = Some(at),
            _ => {}
        }
    }
    if let Some(start) = word_start {
        ranges.push(start..text.len());
    }
    ranges
}

fn replace_gap(gap: &str, separator: &str, result: &mut String, log: &mut impl EditLog) {
    let replaced_from = result.len();
    result.push_str(separator);
    if gap != separator {
        log.record(replaced_from..result.len(), gap, separator);
    }
}

fn record_removal(removed: &str, result: &str, log: &mut impl EditLog) {
    let at = result.len();
    log.record(at..at, removed, "");
}

#[expect(clippy::expect_used, reason = "literal pattern is a valid regex")]
static URL_RE: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"(?:https?|ftp)://\S+").expect("static regex"));

#[expect(clippy::expect_used, reason = "literal pattern is a valid regex")]
static COLON_EMOTE_RE: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r":([A-Za-z0-9_]+):").expect("static regex"));

fn colon_tokens_to_words_logged(text: &str, log: &mut impl EditLog) -> String {
    let mut result = String::with_capacity(text.len());
    let mut copied_until = 0usize;
    for captures in COLON_EMOTE_RE.captures_iter(text) {
        let (Some(whole), Some(word)) = (captures.get(0), captures.get(1)) else {
            continue;
        };
        result.push_str(&text[copied_until..whole.start()]);
        record_removal(&text[whole.start()..word.start()], &result, log);
        result.push_str(word.as_str());
        record_removal(&text[word.end()..whole.end()], &result, log);
        copied_until = whole.end();
    }
    result.push_str(&text[copied_until..]);
    result
}

fn is_repeat_of_recent(text: &str, recent: &[String], config: &PipelineConfig) -> bool {
    let forms = spoken_forms(text, config);
    recent.iter().any(|message| {
        let seen = spoken_forms(message, config);
        forms
            .iter()
            .any(|form| !form.is_empty() && seen.contains(form))
    })
}

fn is_colon_emote_token(token: &str) -> bool {
    COLON_EMOTE_RE
        .find(token)
        .is_some_and(|m| m.start() == 0 && m.end() == token.len())
}

fn is_emote_only(text: &str, tokens: &EmoteTokenSet) -> bool {
    let mut saw_token = false;
    for word in text.split_whitespace() {
        saw_token = true;
        if !tokens.tokens.contains(word) && !is_colon_emote_token(word) {
            return false;
        }
    }
    saw_token
}

const LATIN_SUPPLEMENT_THROUGH_EXTENDED_B: RangeInclusive<u32> = 0x00C0..=0x024F;
const LATIN_EXTENDED_ADDITIONAL: RangeInclusive<u32> = 0x1E00..=0x1EFF;

fn is_latin_alpha(c: char) -> bool {
    let cp = c as u32;
    c.is_ascii_alphabetic()
        || LATIN_SUPPLEMENT_THROUGH_EXTENDED_B.contains(&cp)
        || LATIN_EXTENDED_ADDITIONAL.contains(&cp)
}

fn is_mostly_non_latin(text: &str) -> bool {
    let mut latin = 0usize;
    let mut non_latin = 0usize;
    for c in text.chars().filter(|c| c.is_alphabetic()) {
        if is_latin_alpha(c) {
            latin += 1;
        } else {
            non_latin += 1;
        }
    }
    non_latin > latin
}

fn stage_skip_rules(
    text: &str,
    config: &PipelineConfig,
    context: &PipelineContext,
) -> Option<SkipReason> {
    let skip_rules = &config.skip_rules;
    let [spoken, transformed] = spoken_forms(text, config);
    let forms = [text, spoken.as_str(), transformed.as_str()];
    if skip_rules.contains_url && forms.iter().any(|form| URL_RE.is_match(form)) {
        return Some(SkipReason::MatchedSkipRule(SkipRule::ContainsUrl));
    }
    if let Some(prefix) = skip_rules.skip_prefix.as_deref()
        && !prefix.is_empty()
        && forms.iter().any(|form| form.starts_with(prefix))
    {
        return Some(SkipReason::MatchedSkipRule(SkipRule::StartsWithPrefix));
    }
    if skip_rules.from_bot_accounts && is_bot_account(context.viewer_name, &skip_rules.bot_accounts)
    {
        return Some(SkipReason::MatchedSkipRule(SkipRule::FromBotAccount));
    }
    if let Some(max_chars) = skip_rules.max_chars
        && spoken.chars().count() > max_chars
    {
        return Some(SkipReason::MatchedSkipRule(SkipRule::ExceedsMaxLength));
    }
    if skip_rules.repeat_of_recent && is_repeat_of_recent(text, context.recent_messages, config) {
        return Some(SkipReason::MatchedSkipRule(SkipRule::RepeatsRecentMessage));
    }
    if skip_rules.emote_only
        && forms
            .iter()
            .any(|form| is_emote_only(form, &config.emote_tokens))
    {
        return Some(SkipReason::MatchedSkipRule(SkipRule::EmoteOnly));
    }
    if skip_rules.mostly_non_latin
        && (is_mostly_non_latin(&spoken) || is_mostly_non_latin(&transformed))
    {
        return Some(SkipReason::MatchedSkipRule(SkipRule::MostlyNonLatin));
    }
    if skip_rules
        .custom_regexes
        .iter()
        .any(|re| forms.iter().any(|form| re.is_match(form)))
    {
        return Some(SkipReason::MatchedSkipRule(SkipRule::CustomRegex));
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LiteralScope {
    AnywhereInText,
    WholeWords,
}

fn literal_replace_logged(
    text: &str,
    pattern: &str,
    replacement: &str,
    scope: LiteralScope,
    log: &mut impl EditLog,
) -> String {
    let pattern_chars: Vec<char> = pattern.chars().collect();
    let (Some(&first), Some(&last)) = (pattern_chars.first(), pattern_chars.last()) else {
        return text.to_owned();
    };
    let whole_words = scope == LiteralScope::WholeWords;
    let bounded_start = whole_words && is_word_char(first);
    let bounded_end = whole_words && is_word_char(last);
    let mut result = String::with_capacity(text.len());
    let mut copied_until = 0usize;
    let mut cursor = 0usize;
    while let Some(current) = text[cursor..].chars().next() {
        let starts_here = !bounded_start || follows_word_boundary(&text[..cursor]);
        let matched = starts_here
            .then(|| match_len_ignoring_case(&text[cursor..], &pattern_chars))
            .flatten()
            .filter(|&match_len| {
                !bounded_end || precedes_word_boundary(&text[cursor + match_len..])
            });
        match matched {
            Some(match_len) => {
                result.push_str(&text[copied_until..cursor]);
                let replaced_from = result.len();
                result.push_str(replacement);
                log.record(
                    replaced_from..result.len(),
                    &text[cursor..cursor + match_len],
                    replacement,
                );
                cursor += match_len;
                copied_until = cursor;
            }
            None => cursor += current.len_utf8(),
        }
    }
    result.push_str(&text[copied_until..]);
    result
}

fn match_len_ignoring_case(haystack: &str, pattern: &[char]) -> Option<usize> {
    let mut chars = haystack.char_indices();
    for &expected in pattern {
        let (_, actual) = chars.next()?;
        if !chars_equal_ignoring_case(actual, expected) {
            return None;
        }
    }
    Some(chars.offset())
}

fn chars_equal_ignoring_case(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

fn spoken_match_len(haystack: &str, pattern: &[char], unspoken: Unspoken) -> Option<usize> {
    let mut remaining = pattern.iter().copied();
    let mut expected = remaining.next();
    let mut previous: Option<char> = None;
    let mut matched_len = 0usize;
    for (at, actual) in haystack.char_indices() {
        let Some(wanted) = expected else {
            break;
        };
        if chars_equal_ignoring_case(actual, wanted)
            || (actual.is_whitespace() && wanted.is_whitespace())
        {
            previous = Some(wanted);
            matched_len = at + actual.len_utf8();
            expected = remaining.next();
            continue;
        }
        let extends_whitespace =
            actual.is_whitespace() && previous.is_some_and(char::is_whitespace);
        if previous.is_none() || !(unspoken.contains(actual) || extends_whitespace) {
            return None;
        }
    }
    expected.is_none().then_some(matched_len)
}

fn blocked_pattern(entry: &str) -> Vec<char> {
    spoken_text(entry, Unspoken::INVISIBLE_ONLY)
        .chars()
        .collect()
}

fn blocked_patterns(blocklist: &[String]) -> Vec<Vec<char>> {
    blocklist
        .iter()
        .map(|entry| blocked_pattern(entry))
        .filter(|entry| !entry.is_empty())
        .collect()
}

fn censor_blocked_words(
    text: &str,
    config: &PipelineConfig,
    own_tokens: &[Range<usize>],
    log: &mut impl EditLog,
) -> Result<String, SkipReason> {
    censor_blocked_text(
        text,
        &blocked_patterns(&config.word_blocklist),
        &config.blocklist_mode,
        Unspoken::in_output(&config.output),
        own_tokens,
        log,
    )
}

fn censor_blocked_text(
    word: &str,
    blocked: &[Vec<char>],
    mode: &BlocklistMode,
    unspoken: Unspoken,
    own_tokens: &[Range<usize>],
    log: &mut impl EditLog,
) -> Result<String, SkipReason> {
    let mut result = String::with_capacity(word.len());
    let mut copied_until = 0usize;
    let mut cursor = 0usize;
    while let Some(current) = word[cursor..].chars().next() {
        if let Some(own_token) = own_tokens.iter().find(|token| token.start == cursor) {
            cursor = own_token.end;
            continue;
        }
        let blocked_len =
            longest_blocked_match(&word[..cursor], &word[cursor..], blocked, unspoken)
                .filter(|&match_len| match_len > 0);
        match blocked_len {
            Some(match_len) => {
                if let BlocklistMode::SkipMessage = mode {
                    return Err(SkipReason::BlockedByWordFilter);
                }
                result.push_str(&word[copied_until..cursor]);
                let censored_from = result.len();
                result.push_str(CENSOR_TOKEN);
                log.record(
                    censored_from..result.len(),
                    &word[cursor..cursor + match_len],
                    CENSOR_TOKEN,
                );
                cursor += match_len;
                copied_until = cursor;
            }
            None => cursor += current.len_utf8(),
        }
    }
    result.push_str(&word[copied_until..]);
    Ok(result)
}

fn longest_blocked_match(
    before: &str,
    rest: &str,
    blocked: &[Vec<char>],
    unspoken: Unspoken,
) -> Option<usize> {
    let has_word_edge = |edge: Option<&char>| edge.is_some_and(|&c| is_word_char(c));
    blocked
        .iter()
        .filter(|entry| !has_word_edge(entry.first()) || follows_spoken_boundary(before, unspoken))
        .filter_map(|entry| {
            let match_len = spoken_match_len(rest, entry, unspoken)?;
            (!has_word_edge(entry.last()) || precedes_spoken_boundary(&rest[match_len..], unspoken))
                .then_some(match_len)
        })
        .max()
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric()
}

fn follows_word_boundary(before: &str) -> bool {
    before.chars().next_back().is_none_or(|c| !is_word_char(c))
}

fn precedes_word_boundary(after: &str) -> bool {
    after.chars().next().is_none_or(|c| !is_word_char(c))
}

fn follows_spoken_boundary(before: &str, unspoken: Unspoken) -> bool {
    before
        .chars()
        .rev()
        .find(|&c| !unspoken.contains(c))
        .is_none_or(|c| !is_word_char(c))
}

fn precedes_spoken_boundary(after: &str, unspoken: Unspoken) -> bool {
    after
        .chars()
        .find(|&c| !unspoken.contains(c))
        .is_none_or(|c| !is_word_char(c))
}

fn is_spoken_as_entry(text: &str, entry: &str, unspoken: Unspoken) -> bool {
    spoken_match_len(text, &blocked_pattern(entry), unspoken) == Some(text.len())
}

fn transform_emotes_logged(text: &str, config: &PipelineConfig, log: &mut impl EditLog) -> String {
    match config.output.emote_treatment {
        EmoteTreatment::ToWord => colon_tokens_to_words_logged(text, log),
        EmoteTreatment::StripTwitch => strip_emote_tokens_logged(text, &config.emote_tokens, log),
        EmoteTreatment::Keep => text.to_owned(),
    }
}

fn strip_emoji_logged(text: &str, log: &mut impl EditLog) -> String {
    let mut result = String::with_capacity(text.len());
    for (at, c) in text.char_indices() {
        if is_emoji_char(c) {
            record_removal(&text[at..at + c.len_utf8()], &result, log);
        } else {
            result.push(c);
        }
    }
    result
}

fn sanitize_punctuation_logged(text: &str, log: &mut impl EditLog) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let (run, after_run) = rest.split_at(rest.len() - rest.trim_start_matches(c).len());
        if c.is_ascii_punctuation() && run.len() > c.len_utf8() {
            let collapsed_to = result.len();
            result.push(c);
            log.record(collapsed_to..result.len(), run, &run[..c.len_utf8()]);
        } else {
            result.push_str(run);
        }
        rest = after_run;
    }
    result
}

fn output_transforms_logged(text: &str, config: &PipelineConfig, log: &mut impl EditLog) -> String {
    let emote_pass = transform_emotes_logged(text, config, log);
    log.end_pass();
    let emoji_pass = if config.output.strip_emoji {
        strip_emoji_logged(&emote_pass, log)
    } else {
        emote_pass
    };
    log.end_pass();
    let sanitized = if config.output.sanitize_punctuation {
        sanitize_punctuation_logged(&emoji_pass, log)
    } else {
        emoji_pass
    };
    log.end_pass();
    sanitized
}

fn spoken_forms(text: &str, config: &PipelineConfig) -> [String; 2] {
    let unspoken = Unspoken::in_output(&config.output);
    let transformed = output_transforms_logged(text, config, &mut Unlogged);
    [
        spoken_text(text, unspoken),
        spoken_text(&transformed, unspoken),
    ]
}

fn has_nothing_to_speak(text_before_output: &str, config: &PipelineConfig) -> bool {
    let [_, transformed] = spoken_forms(text_before_output, config);
    transformed.is_empty()
}

fn spoken_name_prefix(viewer_name: &str, says: &str) -> String {
    format!("{viewer_name} {says}: ")
}

fn name_prefix(config: &PipelineConfig, context: &PipelineContext) -> Option<String> {
    config.output.read_display_name_first.then(|| {
        spoken_name_prefix(
            context.viewer_name,
            spoken_words(context.speech_language).says,
        )
    })
}

fn stage_output_logged(
    text: &str,
    config: &PipelineConfig,
    name_prefix: Option<&str>,
    log: &mut impl EditLog,
) -> String {
    let emote_pass = transform_emotes_logged(text, config, log);
    log.end_pass();
    let emoji_pass = if config.output.strip_emoji {
        strip_emoji_logged(&emote_pass, log)
    } else {
        emote_pass
    };
    log.end_pass();
    let named = if let Some(prefix) = name_prefix {
        let mut named = prefix.to_owned();
        log.record(0..named.len(), "", &named);
        named.push_str(&emoji_pass);
        named
    } else {
        emoji_pass
    };
    log.end_pass();
    let sanitized = if config.output.sanitize_punctuation {
        sanitize_punctuation_logged(&named, log)
    } else {
        named
    };
    log.end_pass();
    sanitized
}

type StageOut = Result<String, SkipReason>;

const STAGES: [StageName; 4] = [
    StageName::SkipRules,
    StageName::WordBlocklist,
    StageName::TextReplacements,
    StageName::Output,
];

pub struct ProcessedSpeech {
    pub spoken: String,
    unprefixed: Option<String>,
}

impl ProcessedSpeech {
    pub fn language_sample(&self) -> &str {
        self.unprefixed.as_deref().unwrap_or(&self.spoken)
    }
}

pub fn process(text: &str, config: &PipelineConfig, context: &PipelineContext) -> PipelineResult {
    match process_speech(text, config, context) {
        Ok(processed) => PipelineResult::Speak(processed.spoken),
        Err(reason) => PipelineResult::Skip { reason },
    }
}

pub fn process_speech(
    text: &str,
    config: &PipelineConfig,
    context: &PipelineContext,
) -> Result<ProcessedSpeech, SkipReason> {
    let mut current = text.to_owned();
    for stage in STAGES {
        if stage == StageName::Output {
            break;
        }
        let (staged, _) = trace::run_stage_traced(stage, &current, config, context, &[]);
        current = staged?;
    }
    if has_nothing_to_speak(&current, config) {
        return Err(SkipReason::EmptyAfterProcessing);
    }
    let prefix = name_prefix(config, context);
    let spoken = stage_output_logged(&current, config, prefix.as_deref(), &mut Unlogged);
    let unprefixed = prefix
        .is_some()
        .then(|| stage_output_logged(&current, config, None, &mut Unlogged));
    Ok(ProcessedSpeech { spoken, unprefixed })
}

pub fn preview(
    text: &str,
    config: &PipelineConfig,
    context: &PipelineContext,
) -> (PipelineResult, Vec<StageOutcome>) {
    let mut outcomes = Vec::with_capacity(STAGES.len());
    let mut current = text.to_owned();
    let mut marks: Vec<AppliedReplacement> = Vec::new();
    let mut early_skip: Option<SkipReason> = None;

    for name in STAGES {
        let input = current.clone();
        let (output, action) = if let Some(ref reason) = early_skip {
            (
                input.clone(),
                StageAction::Skipped {
                    reason: reason.clone(),
                },
            )
        } else {
            let (stage_out, stage_marks) =
                trace::run_stage_traced(name, &input, config, context, &marks);
            match stage_out {
                Ok(out) => {
                    marks = stage_marks;
                    let action = if out == input {
                        StageAction::PassedThrough
                    } else {
                        StageAction::Transformed
                    };
                    (out, action)
                }
                Err(reason) => {
                    early_skip = Some(reason.clone());
                    (input.clone(), StageAction::Skipped { reason })
                }
            }
        };
        outcomes.push(StageOutcome {
            stage: name,
            input,
            output: output.clone(),
            action,
            replacements: marks.clone(),
        });
        current = output;
    }

    let final_result = if let Some(reason) = early_skip {
        PipelineResult::Skip { reason }
    } else if outcomes
        .last()
        .is_some_and(|output_stage| has_nothing_to_speak(&output_stage.input, config))
    {
        PipelineResult::Skip {
            reason: SkipReason::EmptyAfterProcessing,
        }
    } else {
        PipelineResult::Speak(current)
    };

    (final_result, outcomes)
}

pub use spoken_words::SpokenWords;

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    fn neutral_output() -> OutputConfig {
        OutputConfig {
            read_display_name_first: false,
            emote_treatment: EmoteTreatment::Keep,
            strip_emoji: false,
            sanitize_punctuation: false,
            max_duration_secs: None,
            language_aware_voice: false,
        }
    }

    fn neutral_config() -> PipelineConfig {
        PipelineConfig {
            emote_tokens: EmoteTokenSet::default(),
            skip_rules: SkipRulesConfig::default(),
            replacement_rules: Vec::new(),
            word_blocklist: Vec::new(),
            blocklist_mode: BlocklistMode::Censor,
            output: neutral_output(),
            strip_reward_emotes: false,
        }
    }

    fn ctx() -> PipelineContext<'static> {
        PipelineContext {
            viewer_name: "viewer",
            recent_messages: &[],
            speech_language: None,
        }
    }

    fn speak(text: &str) -> PipelineResult {
        PipelineResult::Speak(text.to_owned())
    }

    fn blocklist(words: &[&str], mode: BlocklistMode) -> PipelineConfig {
        PipelineConfig {
            word_blocklist: words.iter().map(|w| (*w).to_owned()).collect(),
            blocklist_mode: mode,
            ..neutral_config()
        }
    }

    const WORD_FILTER_SKIP: PipelineResult = PipelineResult::Skip {
        reason: SkipReason::BlockedByWordFilter,
    };

    #[test]
    fn neutral_config_speaks_text_unchanged() {
        assert_eq!(
            process("hello world", &neutral_config(), &ctx()),
            speak("hello world")
        );
    }

    mod emote_only {
        use super::*;

        fn kappa() -> EmoteTokenSet {
            EmoteTokenSet {
                tokens: ["Kappa".to_owned()].into_iter().collect(),
            }
        }

        #[rstest]
        #[case::known_token("Kappa")]
        #[case::tokens_beside_colon_emotes("Kappa :smile: :pog_2:")]
        fn holds_when_every_word_is_emote(#[case] text: &str) {
            assert!(is_emote_only(text, &kappa()));
        }

        #[rstest]
        #[case::empty("")]
        #[case::blank("   ")]
        #[case::plain_word_beside_token("Kappa hello")]
        #[case::word_glued_before_colon_emote("hi:smile:")]
        #[case::word_glued_after_colon_emote(":smile:hi")]
        #[case::unclosed_colon_emote(":smile")]
        #[case::bare_colons("::")]
        fn fails_when_any_word_is_not_emote(#[case] text: &str) {
            assert!(!is_emote_only(text, &kappa()));
        }
    }

    mod skip_rule {
        use super::*;

        #[test]
        fn tokens_are_distinct_snake_case_identifiers() {
            let tokens: Vec<&str> = [
                SkipRule::ContainsUrl,
                SkipRule::StartsWithPrefix,
                SkipRule::FromBotAccount,
                SkipRule::ExceedsMaxLength,
                SkipRule::RepeatsRecentMessage,
                SkipRule::EmoteOnly,
                SkipRule::MostlyNonLatin,
                SkipRule::CustomRegex,
            ]
            .into_iter()
            .map(SkipRule::token)
            .collect();
            let distinct: std::collections::BTreeSet<&str> = tokens.iter().copied().collect();
            assert_eq!(distinct.len(), tokens.len());
            assert!(
                tokens
                    .iter()
                    .all(|t| t.chars().all(|c| c.is_ascii_lowercase() || c == '_')),
                "{tokens:?}"
            );
        }
    }

    mod bot_accounts {
        use super::*;

        fn config() -> PipelineConfig {
            PipelineConfig {
                skip_rules: SkipRulesConfig {
                    from_bot_accounts: true,
                    bot_accounts: vec!["custombot".into()],
                    ..SkipRulesConfig::default()
                },
                ..neutral_config()
            }
        }

        #[rstest]
        #[case::builtin_bot("NightBot")]
        #[case::configured_bot_in_other_casing("CustomBot")]
        fn skips_message_from_bot(#[case] viewer_name: &str) {
            let context = PipelineContext {
                viewer_name,
                ..ctx()
            };
            assert_eq!(
                process("hi chat", &config(), &context),
                PipelineResult::Skip {
                    reason: SkipReason::MatchedSkipRule(SkipRule::FromBotAccount)
                }
            );
        }

        #[test]
        fn speaks_message_from_human() {
            let context = PipelineContext {
                viewer_name: "real_viewer",
                ..ctx()
            };
            assert_eq!(process("hi chat", &config(), &context), speak("hi chat"));
        }
    }

    mod with_message_emotes {
        use super::*;

        fn set(codes: &[&str]) -> EmoteTokenSet {
            codes.iter().map(|c| (*c).to_owned()).collect()
        }

        fn base() -> PipelineConfig {
            PipelineConfig {
                emote_tokens: set(&["Kappa"]),
                strip_reward_emotes: true,
                ..neutral_config()
            }
        }

        #[test]
        fn merged_copy_holds_union_of_codes() {
            let merged = base().with_message_emotes(&set(&["LUL", "Kappa"]));
            assert_eq!(merged.emote_tokens.tokens, set(&["Kappa", "LUL"]).tokens);
        }

        #[test]
        fn merged_copy_keeps_other_settings() {
            let merged = base().with_message_emotes(&set(&["LUL"]));
            assert!(merged.strip_reward_emotes);
        }

        #[test]
        fn original_config_keeps_its_own_codes() {
            let base = base();
            let _merged = base.with_message_emotes(&set(&["LUL"]));
            assert_eq!(base.emote_tokens.tokens, set(&["Kappa"]).tokens);
        }
    }

    mod output {
        use super::*;

        #[test]
        fn strip_twitch_removes_known_emote_tokens() {
            let mut config = neutral_config();
            config.output.emote_treatment = EmoteTreatment::StripTwitch;
            config.emote_tokens.tokens.insert("LUL".into());
            config.emote_tokens.tokens.insert("Pog".into());
            assert_eq!(
                process("hello LUL world Pog nice", &config, &ctx()),
                speak("hello world nice")
            );
        }

        fn to_word(known: &[&str]) -> PipelineConfig {
            let mut config = neutral_config();
            config.output.emote_treatment = EmoteTreatment::ToWord;
            config.emote_tokens = known.iter().map(|c| (*c).to_owned()).collect();
            config
        }

        #[test]
        fn to_word_turns_colon_emote_into_bare_word() {
            assert_eq!(
                process("hello :pog: world", &to_word(&[]), &ctx()),
                speak("hello pog world")
            );
        }

        #[test]
        fn to_word_keeps_known_emote_tokens() {
            assert_eq!(
                process("hello LUL world", &to_word(&["LUL"]), &ctx()),
                speak("hello LUL world")
            );
        }

        #[test]
        fn read_display_name_first_prefixes_name_with_voice_language_says_word() {
            let mut config = neutral_config();
            config.output.read_display_name_first = true;
            let context = PipelineContext {
                viewer_name: "koval_dev",
                recent_messages: &[],
                speech_language: LanguageCode::from_locale("uk-UA"),
            };
            assert_eq!(
                process("hi chat", &config, &context),
                speak("koval_dev каже: hi chat")
            );
        }
    }

    mod strip_emoji {
        use super::*;

        fn stripping() -> PipelineConfig {
            let mut config = neutral_config();
            config.output.strip_emoji = true;
            config
        }

        #[test]
        fn keeps_words_around_removed_emoji() {
            assert_eq!(
                process("hello 🎉 world", &stripping(), &ctx()),
                speak("hello  world")
            );
        }

        #[rstest]
        fn removes_symbol_outside_main_pictograph_blocks(
            #[values(
                '\u{231A}',
                '\u{23E9}',
                '\u{23FA}',
                '\u{203C}',
                '\u{2049}',
                '\u{2194}',
                '\u{2199}',
                '\u{21A9}',
                '\u{21AA}',
                '\u{2934}',
                '\u{2935}',
                '\u{2B05}',
                '\u{2B07}',
                '\u{2B1B}',
                '\u{2B1C}',
                '\u{2B50}',
                '\u{2B55}',
                '\u{3030}',
                '\u{303D}',
                '\u{3297}',
                '\u{3299}',
                '\u{E0067}'
            )]
            emoji: char,
        ) {
            assert_eq!(
                process(&format!("a{emoji}b"), &stripping(), &ctx()),
                speak("ab")
            );
        }

        #[rstest]
        fn keeps_neighbour_of_emoji_range_boundary(
            #[values(
                '\u{2193}', '\u{219A}', '\u{23E8}', '\u{23FB}', '\u{2933}', '\u{2936}', '\u{2B04}',
                '\u{2B08}', '\u{2B1A}', '\u{2B1D}', '\u{2B4F}', '\u{2B51}', '\u{2192}', '\u{00A9}',
                '!', '?'
            )]
            neighbour: char,
        ) {
            let input = format!("a{neighbour}b");
            assert_eq!(process(&input, &stripping(), &ctx()), speak(&input));
        }

        #[rstest]
        #[case::zwj_family_sequence("x \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467} y", "x  y")]
        #[case::keycap_keeps_its_digit("x 1\u{FE0F}\u{20E3} y", "x 1 y")]
        fn removes_whole_emoji_sequence(#[case] input: &str, #[case] expected: &str) {
            assert_eq!(process(input, &stripping(), &ctx()), speak(expected));
        }
    }

    mod link_word_rule {
        use super::*;

        fn config() -> PipelineConfig {
            PipelineConfig {
                replacement_rules: vec![ReplacementRule::LinkWord {
                    compiled: CompiledPattern::new(r"https?://\S+").unwrap(),
                }],
                ..neutral_config()
            }
        }

        fn ukrainian_voice() -> PipelineContext<'static> {
            PipelineContext {
                speech_language: LanguageCode::from_locale("uk"),
                ..ctx()
            }
        }

        #[test]
        fn process_speaks_voice_language_link_word() {
            assert_eq!(
                process("see https://example.com now", &config(), &ukrainian_voice()),
                speak("see посилання now")
            );
        }

        #[test]
        fn preview_speaks_voice_language_link_word() {
            let (result, _) = preview("see https://example.com now", &config(), &ukrainian_voice());
            assert_eq!(result, speak("see посилання now"));
        }
    }

    mod case_insensitive_replace {
        use super::*;

        #[rstest]
        #[case::kelvin_sign_before("\u{212A} hello", "hello", "\u{212A} X")]
        #[case::dotted_capital_i_before("\u{130}stanbul hello", "hello", "\u{130}stanbul X")]
        #[case::capital_a_with_stroke_before("\u{23A} hello", "hello", "\u{23A} X")]
        #[case::kelvin_sign_after("hello \u{212A}", "hello", "X \u{212A}")]
        #[case::dotted_capital_i_after("hello \u{130}", "hello", "X \u{130}")]
        #[case::capital_a_with_stroke_after("hello \u{23A}", "hello", "X \u{23A}")]
        #[case::kelvin_sign_folds_to_k_inside("a \u{212A}elvin b", "kelvin", "a X b")]
        #[case::capital_a_with_stroke_folds_inside("a \u{23A}b c", "\u{2C65}b", "a X c")]
        #[case::dotted_capital_i_matches_itself("go \u{130}stanbul", "\u{130}stanbul", "go X")]
        #[case::dotted_capital_i_does_not_fold_to_single_i(
            "go \u{130}stanbul",
            "istanbul",
            "go \u{130}stanbul"
        )]
        #[case::every_ascii_casing("LOL lol LoL", "lol", "X X X")]
        #[case::matches_do_not_overlap("aaa", "aa", "Xa")]
        #[case::pattern_longer_than_text("hel", "hello", "hel")]
        #[case::pattern_at_end("say hello", "HELLO", "say X")]
        #[case::empty_text("", "hello", "")]
        #[case::empty_pattern("hello", "", "hello")]
        fn replaces_every_casing_on_char_boundaries(
            #[case] text: &str,
            #[case] pattern: &str,
            #[case] expected: &str,
        ) {
            assert_eq!(
                literal_replace_logged(
                    text,
                    pattern,
                    "X",
                    LiteralScope::AnywhereInText,
                    &mut Unlogged,
                ),
                expected
            );
        }
    }

    mod whole_word_replace {
        use super::*;

        #[rstest]
        #[case::inside_longer_word("POGGERS GG", "GG", "POGGERS X")]
        #[case::followed_by_punctuation("GG!", "GG", "X!")]
        #[case::wrapped_in_brackets("(GG)", "GG", "(X)")]
        #[case::every_casing("gg Gg gG GG", "GG", "X X X X")]
        #[case::repeated_without_gap("GGGG", "GG", "GGGG")]
        #[case::adjacent_words("GG GG", "GG", "X X")]
        #[case::digits_are_word_characters("GG2 2GG", "GG", "GG2 2GG")]
        #[case::cyrillic_letter_after_latin_pattern("GGі", "GG", "GGі")]
        #[case::cyrillic_pattern("ДЯКУЮ, дякуюю", "дякую", "X, дякуюю")]
        #[case::pattern_spanning_two_words("good gamer, good game!", "good game", "good gamer, X!")]
        #[case::symbol_pattern_inside_word("@user", "@", "Xuser")]
        #[case::symbol_pattern_between_letters("rock&roll", "&", "rockXroll")]
        #[case::symbol_pattern_before_digit("#1", "#", "X1")]
        #[case::symbol_start_letter_end("hi@user @username", "@user", "hiX @username")]
        #[case::letter_start_symbol_end("abc++ c++x", "c++", "abc++ Xx")]
        #[case::empty_text("", "GG", "")]
        #[case::empty_pattern("GG", "", "GG")]
        fn needs_boundary_only_on_alphanumeric_pattern_edges(
            #[case] text: &str,
            #[case] pattern: &str,
            #[case] expected: &str,
        ) {
            assert_eq!(
                literal_replace_logged(text, pattern, "X", LiteralScope::WholeWords, &mut Unlogged,),
                expected
            );
        }
    }

    mod replacement_rule {
        use super::*;

        #[rstest]
        #[case::text_rule_replaces_inside_words(
            ReplacementRule::Text { pattern: "gg".into(), replacement: "X".into() },
            "POXERS X!"
        )]
        #[case::whole_word_rule_skips_hits_inside_words(
            ReplacementRule::WholeWord { pattern: "gg".into(), replacement: "X".into() },
            "POGGERS X!"
        )]
        fn literal_scope_decides_whether_hit_inside_word_is_replaced(
            #[case] rule: ReplacementRule,
            #[case] expected: &str,
        ) {
            let config = PipelineConfig {
                replacement_rules: vec![rule],
                ..neutral_config()
            };
            assert_eq!(process("POGGERS GG!", &config, &ctx()), speak(expected));
        }

        #[test]
        fn regex_rule_replaces_every_match() {
            let config = PipelineConfig {
                replacement_rules: vec![ReplacementRule::Regex {
                    compiled: CompiledPattern::new(r"\d+").unwrap(),
                    replacement: "#".into(),
                }],
                ..neutral_config()
            };
            assert_eq!(
                process("I have 42 cats and 7 dogs", &config, &ctx()),
                speak("I have # cats and # dogs")
            );
        }
    }

    mod censor_loop {
        use super::*;

        struct RefusesEdits;

        impl EditLog for RefusesEdits {
            fn record(&mut self, _output: Range<usize>, _original: &str, _replacement: &str) {
                unreachable!("an empty pattern must not censor");
            }
        }

        #[rstest]
        fn empty_pattern_matches_nothing(
            #[values(BlocklistMode::Censor, BlocklistMode::SkipMessage)] mode: BlocklistMode,
            #[values("hello", "\u{200B}", "")] text: &str,
        ) {
            assert_eq!(
                censor_blocked_text(
                    text,
                    &[Vec::new()],
                    &mode,
                    Unspoken::INVISIBLE_ONLY,
                    &[],
                    &mut RefusesEdits,
                ),
                Ok(text.to_owned())
            );
        }
    }

    mod censor {
        use super::*;

        fn config() -> PipelineConfig {
            blocklist(&["gtfo", "дурень", "ass", "a$$!"], BlocklistMode::Censor)
        }

        #[rstest]
        #[case::between_words("this is gtfo here", "this is [beep] here")]
        #[case::upper_case_before_punctuation("GG GTFO!!!", "GG [beep]!!!")]
        #[case::in_quotes("\"gtfo\"", "\"[beep]\"")]
        #[case::before_comma("gtfo, then", "[beep], then")]
        #[case::mixed_case_in_brackets("(GtFo)", "([beep])")]
        #[case::cyrillic_upper_case("ДУРЕНЬ!", "[beep]!")]
        #[case::comma_joined_pair("gtfo,gtfo", "[beep],[beep]")]
        #[case::before_apostrophe("gtfo's", "[beep]'s")]
        #[case::entry_with_symbols("a$$!", "[beep]")]
        #[case::entry_with_symbols_in_brackets("(A$$!)", "([beep])")]
        fn replaces_whole_blocked_word_keeping_punctuation(
            #[case] input: &str,
            #[case] expected: &str,
        ) {
            assert_eq!(process(input, &config(), &ctx()), speak(expected));
        }

        #[rstest]
        #[case::entry_inside_word("classic")]
        #[case::entry_at_word_start("assist")]
        #[case::entry_at_word_end("badass")]
        #[case::entry_doubled_without_gap("gtfogtfo")]
        #[case::cyrillic_entry_at_word_start("дурненький")]
        #[case::cyrillic_entry_stem("дуренька")]
        fn keeps_word_merely_containing_entry(#[case] input: &str) {
            assert_eq!(process(input, &config(), &ctx()), speak(input));
        }

        #[test]
        fn prefers_longest_entry_ending_on_word_boundary() {
            let config = blocklist(&["go", "go-away"], BlocklistMode::Censor);
            assert_eq!(process("go-away now", &config, &ctx()), speak("[beep] now"));
        }

        #[test]
        fn keeps_whitespace_around_blocked_word() {
            let config = blocklist(&["gtfo"], BlocklistMode::Censor);
            assert_eq!(
                process("  a   gtfo\n\tb  ", &config, &ctx()),
                speak("  a   [beep]\n\tb  ")
            );
        }

        #[rstest]
        fn keeps_whitespace_it_does_not_censor(
            #[values(BlocklistMode::Censor, BlocklistMode::SkipMessage)] mode: BlocklistMode,
            #[values(
                "a   b",
                "line one\nline two",
                "tab\tseparated",
                "  padded  ",
                "trail "
            )]
            input: &str,
        ) {
            assert_eq!(
                process(input, &blocklist(&["gtfo"], mode), &ctx()),
                speak(input)
            );
        }
    }

    mod phrase_entry {
        use super::*;

        #[rstest]
        #[case::inside_sentence("a bad word here", "a [beep] here")]
        #[case::upper_case_before_punctuation("BAD WORD!", "[beep]!")]
        #[case::entry_with_capitals("say go away now", "say [beep] now")]
        #[case::repeated("bad word bad word", "[beep] [beep]")]
        #[case::double_space_between_words("bad  word", "[beep]")]
        fn censor_replaces_phrase_as_one_unit(#[case] input: &str, #[case] expected: &str) {
            let config = blocklist(&["bad word", "Go Away"], BlocklistMode::Censor);
            assert_eq!(process(input, &config, &ctx()), speak(expected));
        }

        #[rstest]
        #[case::inside_sentence("this is a bad word indeed")]
        #[case::title_case("Bad Word")]
        #[case::double_space_between_words("bad  word")]
        fn skip_message_mode_skips_on_phrase(#[case] input: &str) {
            let config = blocklist(&["bad word"], BlocklistMode::SkipMessage);
            assert_eq!(process(input, &config, &ctx()), WORD_FILTER_SKIP);
        }

        #[rstest]
        fn keeps_message_without_whole_separated_phrase(
            #[values(BlocklistMode::Censor, BlocklistMode::SkipMessage)] mode: BlocklistMode,
            #[values(
                "bad words",
                "abad word",
                "badword",
                "bad\u{200B}word",
                "a bad",
                "word bad",
                "bad then word"
            )]
            input: &str,
        ) {
            assert_eq!(
                process(input, &blocklist(&["bad word"], mode), &ctx()),
                speak(input)
            );
        }
    }

    mod skip_message_mode {
        use super::*;

        fn config() -> PipelineConfig {
            blocklist(&["gtfo", "ass"], BlocklistMode::SkipMessage)
        }

        #[rstest]
        #[case::before_punctuation("gtfo!")]
        #[case::upper_case_in_quotes("well \"GTFO\"")]
        fn skips_on_whole_blocked_word(#[case] input: &str) {
            assert_eq!(process(input, &config(), &ctx()), WORD_FILTER_SKIP);
        }

        #[test]
        fn speaks_when_entry_only_appears_inside_words() {
            assert_eq!(
                process("classic assist", &config(), &ctx()),
                speak("classic assist")
            );
        }
    }

    mod strip_emote_tokens {
        use super::*;

        #[rstest]
        #[case::tokens_between_words("hello LUL world PogChamp", "hello world")]
        #[case::single_token("LUL", "")]
        #[case::no_tokens("no emotes here", "no emotes here")]
        #[case::tokens_inside_words("LULzy aPogChamp", "LULzy aPogChamp")]
        #[case::only_tokens("PogChamp LUL PogChamp", "")]
        fn removes_whole_word_matches_only(#[case] input: &str, #[case] expected: &str) {
            let set: EmoteTokenSet = ["LUL", "PogChamp"].into_iter().map(str::to_owned).collect();
            assert_eq!(super::super::strip_emote_tokens(input, &set), expected);
        }

        #[test]
        fn keeps_original_spacing_when_set_is_empty() {
            assert_eq!(
                super::super::strip_emote_tokens("keep  all   spaces", &EmoteTokenSet::default()),
                "keep  all   spaces"
            );
        }
    }

    mod process_speech {
        use super::*;

        #[test]
        fn language_sample_omits_display_name_prefix() {
            let mut config = neutral_config();
            config.output.read_display_name_first = true;
            let context = PipelineContext {
                viewer_name: "koval_dev",
                ..ctx()
            };
            assert_eq!(
                super::super::process_speech("hi chat", &config, &context)
                    .map(|processed| processed.language_sample().to_owned()),
                Ok("hi chat".to_owned())
            );
        }

        #[test]
        fn reports_skip_reason_of_skipped_message() {
            let config = PipelineConfig {
                skip_rules: SkipRulesConfig {
                    contains_url: true,
                    ..SkipRulesConfig::default()
                },
                ..neutral_config()
            };
            assert_eq!(
                super::super::process_speech("see https://example.com", &config, &ctx()).err(),
                Some(SkipReason::MatchedSkipRule(SkipRule::ContainsUrl))
            );
        }
    }
}

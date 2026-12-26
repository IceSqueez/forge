mod analyzer;
mod category;
mod chain;
mod chat_author_look;
mod chat_event;
mod command_phrase;
mod component_template;
mod condition_messages;
mod config_choice;
mod config_ext;
mod config_messages;
mod config_problem;
mod declared_composite_fields;
mod declared_config;
mod declared_encoded_text;
mod declared_fields;
mod declared_fields_extra;
mod declared_fields_more;
mod descriptor;
mod duration_bounds;
mod error;
mod event_filter;
mod event_role;
mod event_trigger;
mod file_sandbox;
mod first_chatter;
mod flow_kinds;
mod form;
mod integration_references;
mod json_template;
mod kind_platform_contract;
#[cfg(any(test, feature = "test-support"))]
mod leaf_context;
mod merge;
mod message_emotes;
mod option_sources;
mod os_ports;
#[cfg(any(test, feature = "test-support"))]
mod owned_stubs;
mod references;
mod refinement;
mod registry;
mod run_context;
mod runner;
mod scope;
mod scope_io;
mod step_card;
mod step_kinds;
#[cfg(any(test, feature = "test-support"))]
mod step_problem_fixtures;
mod step_tree;
#[cfg(any(test, feature = "test-support"))]
mod stub_trigger;
mod synthesis;
mod telemetry;
mod trigger_seed;
mod variables;
mod vocabulary;

pub use analyzer::{Finding, HealthSeverity, StepHealth, analyze, flag_failed, flag_switched_off};
pub use category::{StepExposure, SubActionCategory, TriggerCategory};
pub use chain::{
    CancelSignal, ChainExecutor, ChainSignal, ChildChainOutcome, ControlCell, ControlSignal,
    RunningAction, StopMark, TelemetrySink,
};
pub use chat_author_look::{
    USER_AVATAR_VARIABLE, USER_BADGE_IMAGES_VARIABLE, USER_BADGES_VARIABLE, USER_COLOR_VARIABLE,
    message_badge_images,
};
pub use chat_event::{CHAT_EVENT_VARIABLE, ChatEventKind};
pub use command_phrase::{COMMAND_CASE_SENSITIVE_KEY, COMMAND_PHRASE_KEY, command_phrase_matches};
pub use condition_messages::{
    CONDITION_MESSAGES, any_condition, chat_command_condition, joined_condition,
};
pub use config_choice::ConfigChoice;
pub use config_ext::{SubActionConfigExt, interpolated_text};
pub use config_messages::{CONFIG_MESSAGES, invalid_id};
pub use config_problem::{ConfigProblem, ConfigReason, ValueBounds};
pub use declared_composite_fields::UnitAmountField;
pub use declared_config::{ConfigSpec, DeclaredField, FieldLiteral, Interpolation, TypedField};
pub use declared_encoded_text::{EncodedTextField, TemplateEncoding};
pub use declared_fields::{
    BlankableSelectField, ChainLayout, ChoiceField, CodeField, DateTimeField, DependentSelectField,
    DurationField, DynamicSelectField, IntegerEditor, IntegerField, JsonObjectField, LinesField,
    ListedChoiceField, NumberField, StepChainField, StoredNumber, TemplateField, TextEditor,
    TextField, ToggleField, ValueField, VariableField,
};
pub use declared_fields_extra::{OptionalField, OptionalSwitch, PickedTextField, TextPicker};
pub use declared_fields_more::{BoundedTextField, SeparatedListField};
pub use descriptor::{
    ChatTriggerFamily, IGNORE_BOT_MESSAGES_KEY, TriggerCatalogEntry, TriggerKindDescriptor,
    ignores_bot_messages,
};
pub use duration_bounds::{
    DURATION_UNIT_DAYS, DURATION_UNIT_HOURS, DURATION_UNIT_MILLISECONDS, DURATION_UNIT_MINUTES,
    DURATION_UNIT_SECONDS, DurationBounds, SECONDS_PER_DAY, SECONDS_PER_HOUR, SECONDS_PER_MINUTE,
};
pub use error::RegistryError;
pub use event_filter::{EventFilter, kind_matches_prefix};
pub use event_role::EventRole;
pub use event_trigger::{
    EventTriggerSpec, EventVariable, TriggerCondition, TriggerMatcher, event_variables,
    no_config_fields,
};
pub use file_sandbox::{SandboxRefusal, resolve_sandboxed};
pub use first_chatter::{
    FIRST_CHATTERS_ONLY, admits_chatter, chat_message_condition, first_chatters_only_field,
};
pub use flow_kinds::{
    BREAK_LOOP_KIND_ID, CONTINUE_LOOP_KIND_ID, DEFAULT_CHAIN_KEY, ELSE_CHAIN_KEY, LOOP_BODY_KEY,
    LOOP_KIND_ID, STOP_KIND_ID, THEN_CHAIN_KEY,
};
pub use form::{AmountUnit, CodeKind, CodeLanguage, FormField, UnitAmountBounds};
pub use integration_references::{IntegrationReferences, ReferencingAction, tally_references};
pub use kind_platform_contract::KindPlatformContract;
pub use merge::effective_config;
pub use message_emotes::{chat_emote_codes, message_emote_codes, message_emote_ids};
pub use option_sources::{CHAT_TARGET_OPTIONS_KEY, DONATION_PROVIDER_OPTIONS_KEY};
pub use os_ports::{ClipboardPort, DesktopNotice, NotifyPort, NotifyUrgency, OsPorts, UrlOpenPort};
pub use references::{
    ConfigReference, InternalNamespace, ReferenceCatalog, ReferenceField, ReferenceListing,
    ReferenceNamespace, ReferenceRemap, ReferenceScope, UnknownKind,
};
pub use refinement::{FormRefinement, FormSchemaSource, refined_fields};
pub use registry::{SubActionRegistry, TriggerRegistry};
pub use run_context::RunContext;
pub use runner::{StepCatalogEntry, SubActionRunner, validate_declared_config};
pub use scope::{ScopeLevel, ScopeOrigin, ScopedVariable, variables_in_scope};
pub use scope_io::{ProducedVariable, SubActionIo};
pub use step_card::{StepCardDetail, card_int, card_scalar, card_text, card_variable};
pub use step_kinds::{
    CHAT_SEND_KIND_ID, FILE_READ_KIND_ID, GLOBAL_INCREMENT_KIND_ID, GLOBAL_SET_KIND_ID,
    RANDOM_INT_KIND_ID,
};
pub use step_tree::{
    CASE_CHAIN_KEY, CASE_MATCH_KEY, ChainEntry, STEP_CONFIG_KEY, STEP_KIND_KEY, StepNode,
    StepReach, UndecodableReason, UndecodableStep, decode_chain, decode_step, decode_steps,
    encode_chain, encode_step, encode_step_onto, nested_chains, rename_step_kinds, rewrite_steps,
    walk_steps,
};
pub use synthesis::{SynthesisSample, synthesize_args};
pub use telemetry::StepTimer;
pub use trigger_seed::{SeedVariable, TriggerCoverage, TriggerSeed};
pub use variables::{
    ActorBlock, ActorIdentity, LoginSlot, SourcedActor, TriggerVariable, TriggerVariables,
    declared_variables, money_value,
};
pub use vocabulary::{
    ActorRole, ActorSlot, CanonicalCount, CanonicalVariable, MoneySlot, VariableStanding,
};

pub use duration_bounds::DurationBase;
#[cfg(any(test, feature = "test-support"))]
pub use owned_stubs::{owned_sub_actions, owned_triggers};
pub use references::ExternalNamespace;
pub use references::LocationSegment;
pub use references::ReferenceLocation;
pub use references::{
    ACTION_OPTIONS_KEY, CLIP_REFERENCE_PREFIX, GLOBAL_OPTIONS_KEY, IMAGE_REFERENCE_PREFIX,
    LOCAL_FILE_NAMESPACE, MANAGED_MEDIA_NAMESPACE, OVERLAY_ICON_OPTIONS_KEY, OVERLAY_OPTIONS_KEY,
    OVERLAY_SOUND_OPTIONS_KEY, QUEUE_OPTIONS_KEY, SCRIPT_OPTIONS_KEY, SOUNDBOARD_CLIP_OPTIONS_KEY,
    TRIGGER_INSTANCE_OPTIONS_KEY,
};
pub use registry::OwnedSubActionRegistration;
pub use registry::OwnedTriggerRegistration;
#[cfg(any(test, feature = "test-support"))]
pub use step_problem_fixtures::{plain_field_problem, step_problem};
pub use step_tree::DecodedChain;
#[cfg(any(test, feature = "test-support"))]
pub use stub_trigger::{Declares, StubTrigger, trigger_registry};

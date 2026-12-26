use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use forge_registry::{
    ChoiceField, ConfigChoice, ConfigProblem, ConfigReason, ConfigSpec, DurationBounds,
    DurationField, EncodedTextField, JsonObjectField, RunContext, StepCatalogEntry, StepTimer,
    SubActionCategory, SubActionIo, SubActionRunner, TemplateEncoding, TextEditor, ToggleField,
    TypedField,
};
use forge_storage::{SettingsRepo, read_setting_or_default};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry, Variant};

use crate::egress::{EgressClient, EgressRequest, EgressResponse, HttpMethod};
use crate::step_messages;
use crate::step_settings;

const TIMEOUT_MIN_MS: i64 = 100;
const TIMEOUT_MAX_MS: i64 = 60_000;
const DEFAULT_TIMEOUT_MS: i64 = 10_000;
const EMPTY_JSON_OBJECT: &str = "{}";
const CONTENT_TYPE_HEADER: &str = "content-type";

const HTTP_STATUS_CODE_VAR: &str = "http.status_code";
const HTTP_HEADERS_VAR: &str = "http.headers";
const HTTP_BODY_VAR: &str = "http.body";
const HTTP_TRUNCATED_VAR: &str = "http.truncated";

#[derive(Clone, Copy)]
enum ContentType {
    Json,
    FormUrlEncoded,
    PlainText,
}

impl ConfigChoice for ContentType {
    const ALL: &'static [Self] = &[Self::Json, Self::FormUrlEncoded, Self::PlainText];
    const WIRE_NAMES: &'static [&'static str] = &[
        "application/json",
        "application/x-www-form-urlencoded",
        "text/plain",
    ];

    fn wire_name(self) -> &'static str {
        match self {
            Self::Json => "application/json",
            Self::FormUrlEncoded => "application/x-www-form-urlencoded",
            Self::PlainText => "text/plain",
        }
    }
}

impl ContentType {
    const fn body_encoding(self) -> TemplateEncoding {
        match self {
            Self::Json => TemplateEncoding::Json,
            Self::FormUrlEncoded => TemplateEncoding::FormValues,
            Self::PlainText => TemplateEncoding::Verbatim,
        }
    }
}

#[derive(Clone, Copy)]
enum ParseResponseAs {
    Text,
    Json,
    Ignore,
}

impl ConfigChoice for ParseResponseAs {
    const ALL: &'static [Self] = &[Self::Text, Self::Json, Self::Ignore];
    const WIRE_NAMES: &'static [&'static str] = &["text", "json", "ignore"];

    fn wire_name(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Json => "json",
            Self::Ignore => "ignore",
        }
    }
}

const URL: EncodedTextField = EncodedTextField {
    key: "url",
    label: "URL",
    editor: TextEditor::Line {
        placeholder: "https://api.example.com/endpoint",
    },
    default: "",
    required: true,
    encoding: TemplateEncoding::Url,
};

const BODY: EncodedTextField = EncodedTextField {
    key: "body",
    label: "Body",
    editor: TextEditor::Area,
    default: "",
    required: false,
    encoding: TemplateEncoding::Verbatim,
};

const CONTENT_TYPE: ChoiceField<ContentType> = ChoiceField {
    key: "content_type",
    label: "Content Type",
    default: ContentType::Json,
};

const HEADERS: JsonObjectField = JsonObjectField {
    key: "headers",
    label: "Headers (JSON object)",
    default: EMPTY_JSON_OBJECT,
};

const QUERY_PARAMS: JsonObjectField = JsonObjectField {
    key: "query_params",
    label: "Query Parameters (JSON object)",
    default: EMPTY_JSON_OBJECT,
};

const TIMEOUT: DurationField = DurationField {
    key: "timeout_ms",
    label: "Timeout",
    default: DEFAULT_TIMEOUT_MS,
    bounds: DurationBounds::in_millis(TIMEOUT_MIN_MS, TIMEOUT_MAX_MS),
};

const FOLLOW_REDIRECTS: ToggleField = ToggleField {
    key: "follow_redirects",
    label: "Follow Redirects",
    default: true,
};

const PARSE_RESPONSE_AS: ChoiceField<ParseResponseAs> = ChoiceField {
    key: "parse_response_as",
    label: "Parse Response As",
    default: ParseResponseAs::Json,
};

const WITHOUT_BODY: ConfigSpec = ConfigSpec::new(&[
    &URL,
    &HEADERS,
    &QUERY_PARAMS,
    &TIMEOUT,
    &FOLLOW_REDIRECTS,
    &PARSE_RESPONSE_AS,
]);

const WITH_BODY: ConfigSpec = ConfigSpec::new(&[
    &URL,
    &BODY,
    &CONTENT_TYPE,
    &HEADERS,
    &QUERY_PARAMS,
    &TIMEOUT,
    &FOLLOW_REDIRECTS,
    &PARSE_RESPONSE_AS,
]);

struct HttpCall {
    url: String,
    headers: BTreeMap<String, String>,
    query_params: BTreeMap<String, String>,
    payload: Option<(String, ContentType)>,
    timeout: Duration,
    follow_redirects: bool,
    parse_as: ParseResponseAs,
}

fn read_call(
    config: &SubActionConfig,
    args: &ArgStack,
    has_body: bool,
) -> Result<HttpCall, ConfigProblem> {
    let payload = if has_body {
        let content_type = CONTENT_TYPE.read(config, args)?;
        let body = BODY
            .encoded_as(content_type.body_encoding())
            .read(config, args)?;
        Some((body, content_type))
    } else {
        None
    };
    Ok(HttpCall {
        url: URL.read(config, args)?,
        headers: string_entries(&HEADERS, HEADERS.read(config, args)?)?,
        query_params: string_entries(&QUERY_PARAMS, QUERY_PARAMS.read(config, args)?)?,
        payload,
        timeout: TIMEOUT.read(config, args)?,
        follow_redirects: FOLLOW_REDIRECTS.read(config, args)?,
        parse_as: PARSE_RESPONSE_AS.read(config, args)?,
    })
}

pub(crate) struct CoreHttpRunner {
    method: HttpMethod,
    settings: Arc<dyn SettingsRepo>,
    client: Arc<EgressClient>,
}

impl CoreHttpRunner {
    pub(crate) fn new(
        method: HttpMethod,
        settings: Arc<dyn SettingsRepo>,
        client: Arc<EgressClient>,
    ) -> Self {
        Self {
            method,
            settings,
            client,
        }
    }

    fn descriptor(&self) -> HttpDescriptor {
        match self.method {
            HttpMethod::Get => HttpDescriptor {
                id: "core.http.get",
                label: "HTTP GET",
                summary: "Fetch a URL; stores status, body and headers in `http.*`",
                search_text: "http get fetch request url api webhook rest download",
                has_body: false,
            },
            HttpMethod::Post => HttpDescriptor {
                id: "core.http.post",
                label: "HTTP POST",
                summary: "Send a POST request with a body; stores response in `http.*`",
                search_text: "http post request url api webhook rest send body",
                has_body: true,
            },
            HttpMethod::Put => HttpDescriptor {
                id: "core.http.put",
                label: "HTTP PUT",
                summary: "Send a PUT request with a body; stores response in `http.*`",
                search_text: "http put request url api webhook rest send body update",
                has_body: true,
            },
            HttpMethod::Patch => HttpDescriptor {
                id: "core.http.patch",
                label: "HTTP PATCH",
                summary: "Send a PATCH request with a body; stores response in `http.*`",
                search_text: "http patch request url api webhook rest send body modify",
                has_body: true,
            },
            HttpMethod::Delete => HttpDescriptor {
                id: "core.http.delete",
                label: "HTTP DELETE",
                summary: "Send a DELETE request; stores response in `http.*`",
                search_text: "http delete request url api webhook rest remove",
                has_body: true,
            },
        }
    }

    async fn allow_local(&self) -> bool {
        read_setting_or_default(
            self.settings.as_ref(),
            &step_settings::CORE_HTTP_ALLOW_LOCAL,
        )
        .await
    }

    async fn request(&self, call: HttpCall) -> EgressRequest {
        let HttpCall {
            url,
            mut headers,
            query_params,
            payload,
            timeout,
            follow_redirects,
            ..
        } = call;
        let has_explicit_content_type = headers
            .keys()
            .any(|key| key.eq_ignore_ascii_case(CONTENT_TYPE_HEADER));
        let (body, content_type) = match payload {
            Some((body, content_type)) => (
                Some(body),
                (!has_explicit_content_type).then(|| content_type.wire_name().to_owned()),
            ),
            None => (None, None),
        };
        if content_type.is_some() {
            headers.retain(|key, _| !key.eq_ignore_ascii_case(CONTENT_TYPE_HEADER));
        }
        EgressRequest {
            method: self.method,
            url,
            headers,
            query_params,
            body,
            content_type,
            timeout,
            follow_redirects,
            allow_local: self.allow_local().await,
        }
    }
}

struct HttpDescriptor {
    id: &'static str,
    label: &'static str,
    summary: &'static str,
    search_text: &'static str,
    has_body: bool,
}

impl StepCatalogEntry for CoreHttpRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Http
    }
    fn label(&self) -> &str {
        self.descriptor().label
    }
    fn summary(&self) -> &str {
        self.descriptor().summary
    }
    fn search_text(&self) -> &str {
        self.descriptor().search_text
    }
    fn icon_name(&self) -> &str {
        "globe"
    }
}

#[async_trait]
impl SubActionRunner for CoreHttpRunner {
    fn id(&self) -> &str {
        self.descriptor().id
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        if self.descriptor().has_body {
            Some(WITH_BODY)
        } else {
            Some(WITHOUT_BODY)
        }
    }

    fn scope_io(&self) -> SubActionIo {
        SubActionIo {
            fixed_outputs: vec![
                HTTP_STATUS_CODE_VAR.to_owned(),
                HTTP_HEADERS_VAR.to_owned(),
                HTTP_BODY_VAR.to_owned(),
                HTTP_TRUNCATED_VAR.to_owned(),
            ],
            ..SubActionIo::default()
        }
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let descriptor = self.descriptor();
        let timer = StepTimer::start(ctx, descriptor.id);
        let call = match read_call(config, ctx.arg_stack, descriptor.has_body) {
            Ok(call) => call,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let parse_as = call.parse_as;
        let request = self.request(call).await;

        let (outcome, updated_stack) = match self.client.send(request).await {
            Ok(response) => {
                let stack = apply_response(ctx.arg_stack, response, parse_as);
                (SubActionOutcome::Success, Some(stack))
            }
            Err(e) => (
                SubActionOutcome::Failed(step_messages::http_failed(e).into()),
                None,
            ),
        };

        (timer.finish(outcome), updated_stack)
    }
}

fn string_entries(
    field: &JsonObjectField,
    map: serde_json::Map<String, serde_json::Value>,
) -> Result<BTreeMap<String, String>, ConfigProblem> {
    map.into_iter()
        .map(|(key, value)| {
            let text = match value {
                serde_json::Value::String(text) => text,
                serde_json::Value::Null => {
                    return Err(ConfigProblem::field(
                        field.key,
                        ConfigReason::Coded(step_messages::entry_without_value(&key)),
                    ));
                }
                other => other.to_string(),
            };
            Ok((key, text))
        })
        .collect()
}

fn apply_response(
    arg_stack: &ArgStack,
    response: EgressResponse,
    parse_as: ParseResponseAs,
) -> ArgStack {
    let header_map = response
        .headers
        .into_iter()
        .map(|(k, v)| (k, Variant::String(v)))
        .collect();

    let stack = arg_stack
        .clone()
        .set(
            HTTP_STATUS_CODE_VAR.to_owned(),
            Variant::Int(i64::from(response.status)),
        )
        .set(HTTP_HEADERS_VAR.to_owned(), Variant::Object(header_map))
        .set(
            HTTP_TRUNCATED_VAR.to_owned(),
            Variant::Bool(response.truncated),
        );

    match parse_as {
        ParseResponseAs::Ignore => stack,
        ParseResponseAs::Json => {
            let parsed = serde_json::from_str::<serde_json::Value>(&response.body)
                .ok()
                .and_then(|v| Variant::from_plain_json(v).ok());
            let body = parsed.unwrap_or(Variant::String(response.body));
            stack.set(HTTP_BODY_VAR.to_owned(), body)
        }
        ParseResponseAs::Text => {
            stack.set(HTTP_BODY_VAR.to_owned(), Variant::String(response.body))
        }
    }
}

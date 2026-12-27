use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use forge_engine::CORE_HTTP_ALLOW_LOCAL;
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
        read_setting_or_default(self.settings.as_ref(), &CORE_HTTP_ALLOW_LOCAL).await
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Sandboxed, sandboxed_backend};
    use forge_events::test_support::NullPublisher;
    use forge_storage::DataProvider;
    use rstest::rstest;

    use forge_registry::ConfigProblem;
    use forge_storage::write_setting;
    use forge_storage_sqlite::SqliteBackend;
    use forge_types::EventId;
    use wiremock::matchers::{body_string, header, method, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    async fn backend() -> Sandboxed<Arc<SqliteBackend>> {
        sandboxed_backend().await.map(Arc::new)
    }

    async fn local_backend() -> Sandboxed<Arc<SqliteBackend>> {
        let dp = backend().await;
        write_setting(dp.settings_repo().as_ref(), &CORE_HTTP_ALLOW_LOCAL, &true)
            .await
            .unwrap();
        dp
    }

    fn runner(method: HttpMethod, dp: &Arc<SqliteBackend>) -> CoreHttpRunner {
        CoreHttpRunner::new(
            method,
            dp.settings_repo(),
            Arc::new(EgressClient::new().unwrap()),
        )
    }

    async fn run(
        runner: &CoreHttpRunner,
        cfg: &SubActionConfig,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let stack = ArgStack::new();
        let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);
        runner.execute(cfg, &ctx).await
    }

    async fn ok_server() -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
            .mount(&server)
            .await;
        server
    }

    fn url_cfg(url: String) -> SubActionConfig {
        let mut cfg = SubActionConfig::new();
        cfg.insert("url".to_owned(), Variant::String(url));
        cfg.insert(
            "parse_response_as".to_owned(),
            Variant::String("ignore".to_owned()),
        );
        cfg
    }

    fn chat_args(value: &str) -> ArgStack {
        ArgStack::new()
            .set("msg".to_owned(), Variant::String(value.to_owned()))
            .set("count".to_owned(), Variant::Int(3))
    }

    mod response {
        use super::*;

        fn response(body: &str, truncated: bool) -> EgressResponse {
            EgressResponse {
                status: 200,
                body: body.to_owned(),
                headers: std::collections::BTreeMap::new(),
                truncated,
            }
        }

        #[rstest]
        fn truncated_flag_reports_whether_body_was_cut(
            #[values(ParseResponseAs::Ignore, ParseResponseAs::Text, ParseResponseAs::Json)]
            parse_as: ParseResponseAs,
            #[values(false, true)] truncated: bool,
        ) {
            let stack = apply_response(&ArgStack::new(), response("{}", truncated), parse_as);

            assert_eq!(
                stack.get(HTTP_TRUNCATED_VAR),
                Some(&Variant::Bool(truncated))
            );
        }

        #[test]
        fn json_type_value_pair_stays_plain_object() {
            let stack = apply_response(
                &ArgStack::new(),
                response(r#"{"type": "int", "value": 3}"#, false),
                ParseResponseAs::Json,
            );

            assert_eq!(
                stack.get(HTTP_BODY_VAR),
                Some(&Variant::Object(std::collections::BTreeMap::from([
                    ("type".to_owned(), Variant::String("int".to_owned())),
                    ("value".to_owned(), Variant::Int(3)),
                ])))
            );
        }

        #[test]
        fn json_cut_by_size_limit_is_kept_as_text() {
            let stack = apply_response(
                &ArgStack::new(),
                response(r#"{"cut": "of"#, true),
                ParseResponseAs::Json,
            );

            assert_eq!(
                stack.get(HTTP_BODY_VAR).and_then(Variant::as_str),
                Some(r#"{"cut": "of"#)
            );
        }
    }

    mod request {
        use super::*;

        #[tokio::test]
        async fn stored_multipart_content_type_fails_naming_field() {
            let dp = backend().await;
            let mut cfg = url_cfg("https://192.0.2.1/".to_owned());
            cfg.insert(
                "content_type".to_owned(),
                Variant::String("multipart/form-data".to_owned()),
            );

            let (tel, stack) = run(&runner(HttpMethod::Post, &dp), &cfg).await;

            assert!(
                matches!(&tel.outcome, SubActionOutcome::Failed(reason) if forge_test_support::rejected_field(reason) == Some("content_type")),
                "{:?}",
                tel.outcome
            );
            assert!(stack.is_none());
        }

        #[tokio::test]
        async fn get_writes_status_body_headers_into_outputs() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK)
                        .insert_header("x-trace", "abc")
                        .set_body_string("body-text"),
                )
                .mount(&server)
                .await;
            let dp = local_backend().await;
            let mut cfg = SubActionConfig::new();
            cfg.insert("url".to_owned(), Variant::String(server.uri()));
            cfg.insert(
                "parse_response_as".to_owned(),
                Variant::String("text".to_owned()),
            );

            let (tel, stack) = run(&runner(HttpMethod::Get, &dp), &cfg).await;

            assert_eq!(tel.outcome, SubActionOutcome::Success);
            let stack = stack.unwrap();
            assert_eq!(
                stack.get("http.status_code").and_then(|v| v.as_int()),
                Some(200)
            );
            assert_eq!(
                stack.get("http.body").and_then(|v| v.as_str()),
                Some("body-text")
            );
            match stack.get("http.headers") {
                Some(Variant::Object(h)) => {
                    assert_eq!(h.get("x-trace").and_then(|v| v.as_str()), Some("abc"));
                }
                other => panic!("expected http.headers object, got {other:?}"),
            }
        }

        #[tokio::test]
        async fn post_sends_body_writing_status() {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(body_string("the-payload"))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::CREATED))
                .mount(&server)
                .await;
            let dp = local_backend().await;
            let mut cfg = url_cfg(server.uri());
            cfg.insert("body".to_owned(), Variant::String("the-payload".to_owned()));

            let (tel, stack) = run(&runner(HttpMethod::Post, &dp), &cfg).await;

            assert_eq!(tel.outcome, SubActionOutcome::Success);
            assert_eq!(
                stack
                    .unwrap()
                    .get("http.status_code")
                    .and_then(|v| v.as_int()),
                Some(201)
            );
        }

        #[tokio::test]
        async fn error_status_succeeds_writing_status_parsed_body_headers() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::NOT_FOUND)
                        .insert_header("x-trace", "missing-1")
                        .set_body_string(r#"{"error":"not found"}"#),
                )
                .mount(&server)
                .await;
            let dp = local_backend().await;
            let mut cfg = SubActionConfig::new();
            cfg.insert("url".to_owned(), Variant::String(server.uri()));

            let (tel, stack) = run(&runner(HttpMethod::Get, &dp), &cfg).await;

            assert_eq!(tel.outcome, SubActionOutcome::Success);
            let stack = stack.unwrap();
            assert_eq!(
                stack.get(HTTP_STATUS_CODE_VAR).and_then(|v| v.as_int()),
                Some(404)
            );
            match stack.get(HTTP_BODY_VAR) {
                Some(Variant::Object(body)) => {
                    assert_eq!(
                        body.get("error").and_then(|v| v.as_str()),
                        Some("not found")
                    );
                }
                other => panic!("expected a parsed json body, got {other:?}"),
            }
            match stack.get(HTTP_HEADERS_VAR) {
                Some(Variant::Object(headers)) => {
                    assert_eq!(
                        headers.get("x-trace").and_then(|v| v.as_str()),
                        Some("missing-1")
                    );
                }
                other => panic!("expected http.headers object, got {other:?}"),
            }
        }

        #[rstest]
        #[case::get(HttpMethod::Get, None)]
        #[case::delete(HttpMethod::Delete, Some("text/plain"))]
        #[case::post(HttpMethod::Post, Some("text/plain"))]
        #[case::put(HttpMethod::Put, Some("text/plain"))]
        #[tokio::test]
        async fn configured_content_type_is_sent_only_by_body_methods(
            #[case] http_method: HttpMethod,
            #[case] expected: Option<&str>,
        ) {
            let server = MockServer::start().await;
            Mock::given(wiremock::matchers::any())
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
                .mount(&server)
                .await;
            let dp = local_backend().await;
            let mut cfg = url_cfg(server.uri());
            cfg.insert(
                "content_type".to_owned(),
                Variant::String("text/plain".to_owned()),
            );
            cfg.insert("body".to_owned(), Variant::String("<a/>".to_owned()));

            let (tel, _) = run(&runner(http_method, &dp), &cfg).await;

            assert_eq!(tel.outcome, SubActionOutcome::Success);
            let seen = server.received_requests().await.unwrap();
            let sent = seen[0]
                .headers
                .get("content-type")
                .map(|value| value.to_str().unwrap().to_owned());
            assert_eq!(sent.as_deref(), expected);
        }

        #[tokio::test]
        async fn egress_refusal_fails_without_outputs() {
            let dp = backend().await;
            let mut cfg = SubActionConfig::new();
            cfg.insert(
                "url".to_owned(),
                Variant::String("http://169.254.169.254/latest/meta-data/".to_owned()),
            );

            let (tel, stack) = run(&runner(HttpMethod::Get, &dp), &cfg).await;

            assert!(matches!(tel.outcome, SubActionOutcome::Failed(_)));
            assert!(stack.is_none());
        }

        #[tokio::test]
        async fn failure_reason_hides_token_header_query_host() {
            let dp = backend().await;
            let mut headers = BTreeMap::new();
            headers.insert(
                "Authorization".to_owned(),
                Variant::String("Bearer SECRET-TOKEN-XYZ".to_owned()),
            );
            let mut cfg = SubActionConfig::new();
            cfg.insert(
                "url".to_owned(),
                Variant::String(
                    "http://192.0.2.1/v1/resource?access_token=QUERY-SECRET".to_owned(),
                ),
            );
            cfg.insert("headers".to_owned(), Variant::Object(headers));
            cfg.insert("timeout_ms".to_owned(), Variant::Int(100));

            let (tel, stack) = run(&runner(HttpMethod::Get, &dp), &cfg).await;

            let SubActionOutcome::Failed(msg) = tel.outcome else {
                panic!("expected Failed, got {:?}", tel.outcome);
            };
            assert!(stack.is_none());
            for secret in ["SECRET-TOKEN-XYZ", "QUERY-SECRET", "192.0.2.1"] {
                assert!(
                    !msg.code_or_text().contains(secret),
                    "leaked {secret}: {msg:?}"
                );
            }
        }
    }

    mod headers_and_query {
        use super::*;

        #[tokio::test]
        async fn string_json_objects_reach_request() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(header("x-key", "v1"))
                .and(query_param("q", "2"))
                .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
                .mount(&server)
                .await;
            let dp = local_backend().await;
            let mut cfg = url_cfg(server.uri());
            cfg.insert(
                HEADERS.key.to_owned(),
                Variant::String(r#"{"x-key": "v1"}"#.to_owned()),
            );
            cfg.insert(
                QUERY_PARAMS.key.to_owned(),
                Variant::String(r#"{"q": 2}"#.to_owned()),
            );

            let (_, stack) = run(&runner(HttpMethod::Get, &dp), &cfg).await;

            assert_eq!(
                stack.and_then(|s| s.get(HTTP_STATUS_CODE_VAR).and_then(|v| v.as_int())),
                Some(200)
            );
        }

        #[rstest]
        #[case::headers_not_json(HEADERS.key, "object{0}")]
        #[case::headers_null(HEADERS.key, "null")]
        #[case::query_params_array(QUERY_PARAMS.key, "[1]")]
        #[case::headers_null_value(HEADERS.key, r#"{"a": null}"#)]
        #[case::query_params_null_value(QUERY_PARAMS.key, r#"{"a": null}"#)]
        #[tokio::test]
        async fn invalid_value_fails_unsent_naming_field(
            #[case] key: &'static str,
            #[case] value: &str,
        ) {
            let server = ok_server().await;
            let dp = local_backend().await;
            let mut cfg = url_cfg(server.uri());
            cfg.insert(key.to_owned(), Variant::String(value.to_owned()));

            let (tel, stack) = run(&runner(HttpMethod::Get, &dp), &cfg).await;

            assert!(
                matches!(&tel.outcome, SubActionOutcome::Failed(m) if forge_test_support::rejected_field(m) == Some(key)),
                "{:?}",
                tel.outcome
            );
            assert!(stack.is_none());
            assert!(server.received_requests().await.unwrap().is_empty());
        }

        #[rstest]
        #[case::headers(HEADERS.key)]
        #[case::query_params(QUERY_PARAMS.key)]
        fn reference_inside_value_is_substituted_once(#[case] key: &str) {
            let args = ArgStack::new()
                .set("pasted".to_owned(), Variant::String("%secret%".to_owned()))
                .set("secret".to_owned(), Variant::String("expanded".to_owned()));
            let mut cfg = url_cfg("https://example.com".to_owned());
            cfg.insert(
                key.to_owned(),
                Variant::String(r#"{"x": "%pasted%"}"#.to_owned()),
            );

            let call = read_call(&cfg, &args, false).unwrap();

            let sent = if key == HEADERS.key {
                call.headers
            } else {
                call.query_params
            };
            assert_eq!(
                sent,
                BTreeMap::from([("x".to_owned(), "%secret%".to_owned())])
            );
        }
    }

    mod body {
        use super::*;

        const AWKWARD_CHAT_TEXT: &str = "say \"hi\" \\ now\nbye";

        fn body_cfg(content_type: &str, body: &str) -> SubActionConfig {
            let mut cfg = url_cfg("https://192.0.2.1/".to_owned());
            cfg.insert(
                CONTENT_TYPE.key.to_owned(),
                Variant::String(content_type.to_owned()),
            );
            cfg.insert(BODY.key.to_owned(), Variant::String(body.to_owned()));
            cfg
        }

        fn sent_body(cfg: &SubActionConfig, args: &ArgStack) -> String {
            match read_call(cfg, args, true) {
                Ok(HttpCall {
                    payload: Some((body, _)),
                    ..
                }) => body,
                Ok(_) => panic!("no body was read"),
                Err(problem) => panic!("{problem:?}"),
            }
        }

        #[test]
        fn json_keeps_awkward_chat_value_inside_its_string() {
            let cfg = body_cfg("application/json", r#"{"text": "%msg%"}"#);

            let body: serde_json::Value =
                serde_json::from_str(&sent_body(&cfg, &chat_args(AWKWARD_CHAT_TEXT))).unwrap();

            assert_eq!(body, serde_json::json!({ "text": AWKWARD_CHAT_TEXT }));
        }

        #[test]
        fn form_percent_encodes_ampersands_equals_from_chat_value() {
            let cfg = body_cfg("application/x-www-form-urlencoded", "text=%msg%&lang=en");

            assert_eq!(
                sent_body(&cfg, &chat_args("a&admin=1")),
                "text=a%26admin%3D1&lang=en"
            );
        }

        #[test]
        fn plain_text_keeps_chat_value_verbatim() {
            let cfg = body_cfg("text/plain", "say %msg%");

            assert_eq!(
                sent_body(&cfg, &chat_args(r#""a&b=c" \ %20"#)),
                r#"say "a&b=c" \ %20"#
            );
        }
    }

    mod url {
        use super::*;

        fn sent_url(url: &str, args: &ArgStack) -> Result<String, ConfigProblem> {
            read_call(&url_cfg(url.to_owned()), args, false).map(|call| call.url)
        }

        #[test]
        fn encodes_chat_value_after_authority() {
            assert_eq!(
                sent_url("https://h.example/s?q=%msg%", &chat_args("a&admin=1#x")),
                Ok("https://h.example/s?q=a%26admin%3D1%23x".to_owned())
            );
        }

        #[tokio::test]
        async fn refused_value_fails_unsent_without_echoing_it() {
            let server = ok_server().await;
            let dp = local_backend().await;
            let runner = runner(HttpMethod::Get, &dp);
            let stack = ArgStack::new().set("v".to_owned(), Variant::String("..".to_owned()));
            let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);

            let (tel, out) = runner
                .execute(&url_cfg(format!("{}/p/%v%/q", server.uri())), &ctx)
                .await;

            let SubActionOutcome::Failed(reason) = &tel.outcome else {
                panic!("not refused: {:?}", tel.outcome);
            };
            assert_eq!(forge_test_support::rejected_field(reason), Some(URL.key));
            assert!(!format!("{reason:?}").contains(".."), "{reason:?}");
            assert!(out.is_none());
            assert!(server.received_requests().await.unwrap().is_empty());
        }
    }
}

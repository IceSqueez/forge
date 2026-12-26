use std::collections::BTreeMap;
use std::time::Duration;

use forge_net::{
    Gateway, GatewayFailure, GatewayRequest, GatewayResponse, HostRejection, InvalidRequest,
    Method, RedirectRefusal, RequestBody, ResolvedTarget, TransportKind,
};
use tokio::sync::Semaphore;

const MAX_RESPONSE_BYTES: u64 = 1_048_576;
const MAX_CONCURRENT_REQUESTS: usize = 16;
const ALLOWED_SCHEMES: [&str; 2] = ["http", "https"];
const CONTENT_TYPE_HEADER: &str = "content-type";

#[derive(Debug, thiserror::Error)]
pub(crate) enum EgressError {
    #[error("invalid url")]
    InvalidUrl,

    #[error("only http and https urls are allowed")]
    SchemeNotAllowed,

    #[error("blocked: target resolves to a private or local address")]
    BlockedAddress,

    #[error("host did not resolve")]
    UnresolvableHost,

    #[error("too many redirects")]
    TooManyRedirects,

    #[error("request timed out")]
    Timeout,

    #[error("network error: {0}")]
    Network(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HttpMethod {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

pub(crate) struct EgressRequest {
    pub method: HttpMethod,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub(crate) query_params: BTreeMap<String, String>,
    pub body: Option<String>,
    pub content_type: Option<String>,
    pub timeout: Duration,
    pub follow_redirects: bool,
    pub allow_local: bool,
}

pub(crate) struct EgressResponse {
    pub status: u16,
    pub body: String,
    pub headers: BTreeMap<String, String>,
    pub truncated: bool,
}

pub(crate) struct EgressClient {
    public_only: Gateway,
    local_allowed: Gateway,
    concurrency: Semaphore,
}

impl EgressClient {
    pub(crate) fn new() -> Result<Self, EgressError> {
        let build = |allow_local| {
            Gateway::user_directed(allow_local)
                .map_err(|error| EgressError::Network(error.to_string()))
        };
        Ok(Self {
            public_only: build(false)?,
            local_allowed: build(true)?,
            concurrency: Semaphore::new(MAX_CONCURRENT_REQUESTS),
        })
    }

    pub(crate) async fn send(&self, req: EgressRequest) -> Result<EgressResponse, EgressError> {
        let _permit = self
            .concurrency
            .acquire()
            .await
            .map_err(|_| EgressError::Network("egress pool closed".to_owned()))?;

        let target = ResolvedTarget::absolute(&req.url).map_err(invalid_request_error)?;
        if !ALLOWED_SCHEMES.contains(&target.scheme()) {
            return Err(EgressError::SchemeNotAllowed);
        }
        let gateway = if req.allow_local {
            &self.local_allowed
        } else {
            &self.public_only
        };
        let response = gateway
            .send(gateway_request(req))
            .await
            .map_err(failure_error)?;
        Ok(egress_response(response))
    }
}

fn gateway_request(req: EgressRequest) -> GatewayRequest {
    let EgressRequest {
        method,
        url,
        mut headers,
        query_params,
        body,
        content_type,
        timeout,
        follow_redirects,
        allow_local: _,
    } = req;
    let mut request = GatewayRequest::absolute(gateway_method(method), url)
        .any_status_as_data()
        .truncate_body_at_cap()
        .body_cap(MAX_RESPONSE_BYTES)
        .total_budget(timeout)
        .follow_redirects(follow_redirects);
    if let Some(body) = body {
        let content_type = content_type.or_else(|| take_content_type(&mut headers));
        request = request.body(match content_type {
            Some(content_type) => RequestBody::raw(content_type, body),
            None => RequestBody::untyped(body),
        });
    } else if let Some(content_type) = content_type {
        headers.insert(CONTENT_TYPE_HEADER.to_owned(), content_type);
    }
    for (name, value) in headers {
        request = request.user_header(name, value);
    }
    for (name, value) in query_params {
        request = request.query(name, value);
    }
    request
}

fn take_content_type(headers: &mut BTreeMap<String, String>) -> Option<String> {
    let name = headers
        .keys()
        .find(|name| name.eq_ignore_ascii_case(CONTENT_TYPE_HEADER))
        .cloned()?;
    headers.remove(&name)
}

fn egress_response(response: GatewayResponse) -> EgressResponse {
    let headers = response.headers().iter().cloned().collect();
    EgressResponse {
        status: response.status(),
        truncated: response.truncated(),
        headers,
        body: String::from_utf8_lossy(response.body()).into_owned(),
    }
}

fn failure_error(failure: GatewayFailure) -> EgressError {
    match failure {
        GatewayFailure::InvalidRequest(reason) => invalid_request_error(reason),
        GatewayFailure::AddressRefused(HostRejection::PrivateOrSpecial) => {
            EgressError::BlockedAddress
        }
        GatewayFailure::AddressRefused(HostRejection::Unresolvable) => {
            EgressError::UnresolvableHost
        }
        GatewayFailure::Transport(transport) => match transport.redirect_refusal() {
            Some(RedirectRefusal::TooManyHops) => EgressError::TooManyRedirects,
            Some(RedirectRefusal::UnsupportedScheme) => EgressError::SchemeNotAllowed,
            Some(RedirectRefusal::MalformedTarget | RedirectRefusal::EmbeddedCredentials) => {
                EgressError::InvalidUrl
            }
            None if transport.kind() == TransportKind::Timeout => EgressError::Timeout,
            None => EgressError::Network(transport.cause().to_owned()),
        },
        other => EgressError::Network(other.to_string()),
    }
}

fn invalid_request_error(reason: InvalidRequest) -> EgressError {
    match reason {
        InvalidRequest::MalformedUrl | InvalidRequest::EmbeddedCredentials => {
            EgressError::InvalidUrl
        }
        InvalidRequest::UnsupportedScheme => EgressError::SchemeNotAllowed,
        other => EgressError::Network(other.to_string()),
    }
}

fn gateway_method(method: HttpMethod) -> Method {
    match method {
        HttpMethod::Get => Method::Get,
        HttpMethod::Post => Method::Post,
        HttpMethod::Put => Method::Put,
        HttpMethod::Patch => Method::Patch,
        HttpMethod::Delete => Method::Delete,
    }
}

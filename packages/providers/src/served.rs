//! What every answer request shares about LiteLLM and how an answer was served: the
//! `x-litellm-tags` header Copilot sends, the request for the cost on a streamed answer an own
//! server gets, and the fixed allow-list of response headers it reads back
//! (<https://docs.litellm.ai/docs/proxy/response_headers>), on successful answers and on refused
//! ones alike. No other response header is read, and nothing here is ever logged.
//!
//! A LiteLLM proxy may leave `x-litellm-response-cost` out of a streamed answer, and its
//! `x-litellm-response-duration-ms` may then cover only the time until the stream started. The
//! stream's usage carries `cost` when the proxy's `include_cost_in_streaming_usage` setting is on
//! or the request sends `x-litellm-include-cost-in-streaming-usage: true`, which every answer
//! request to an own server (the `custom` preset) does; a hosted provider never gets it.

use copilot_core::{
    DomainError, DomainResult, LlmEvent, ModelTarget, Preset, ProviderTarget, Routing, Served,
    TAGS_HEADER, Usage,
};
use futures_util::stream::{self, BoxStream, StreamExt};
use reqwest::header::{HeaderMap, HeaderValue};
use reqwest::{RequestBuilder, Response, Url};
use serde_json::Value;

use crate::http::{PROVIDER_HEADER_INVALID, deliver, refusal};

/// The events of one answer.
pub(crate) type Events = BoxStream<'static, DomainResult<LlmEvent>>;

/// LiteLLM's id of the request.
const CALL_ID: &str = "x-litellm-call-id";
/// The deployment that served it (`model_info.id`).
const MODEL_ID: &str = "x-litellm-model-id";
/// The upstream API base, without a query string (only its origin is kept).
const MODEL_API_BASE: &str = "x-litellm-model-api-base";
/// The model name the proxy routed.
const MODEL_GROUP: &str = "x-litellm-model-group";
const ATTEMPTED_FALLBACKS: &str = "x-litellm-attempted-fallbacks";
const ATTEMPTED_RETRIES: &str = "x-litellm-attempted-retries";
/// Why the proxy left the requested model (sent after a local rate limit).
const FALLBACK_REASON: &str = "x-litellm-fallback-reason";
/// LiteLLM's own processing time, in milliseconds.
const OVERHEAD_MS: &str = "x-litellm-overhead-duration-ms";
/// The proxy's time for the call, in milliseconds.
const DURATION_MS: &str = "x-litellm-response-duration-ms";
/// The cost of the call, in US dollars.
const RESPONSE_COST: &str = "x-litellm-response-cost";

/// Asks a LiteLLM proxy to put the call's `cost` in a streamed answer's usage (LiteLLM's
/// `stream_cost_injection_requested` reads it, and takes only `true`). Reserved:
/// `ProviderHeaders::reserved` refuses a custom header of this name.
pub(crate) const STREAM_COST: &str = "x-litellm-include-cost-in-streaming-usage";

/// Adds what an answer request tells a LiteLLM proxy: the turn's tags ([`tag`]), and on an own
/// server (the `custom` preset, OpenAI-compatible or Anthropic-compatible) [`STREAM_COST`], so a
/// streamed answer reports its cost. A hosted provider never gets that header.
pub(crate) fn prepare(
    target: &ModelTarget,
    request: RequestBuilder,
) -> DomainResult<RequestBuilder> {
    let request = tag(target, request)?;
    Ok(if target.provider.preset == Preset::Custom {
        request.header(STREAM_COST, HeaderValue::from_static("true"))
    } else {
        request
    })
}

/// Adds the turn's LiteLLM tags to an answer request as `x-litellm-tags: a,b,c`; without tags
/// the request is unchanged.
fn tag(target: &ModelTarget, request: RequestBuilder) -> DomainResult<RequestBuilder> {
    let Some(value) = target.tags.header() else {
        return Ok(request);
    };
    let value = HeaderValue::from_str(&value).map_err(|_| {
        DomainError::upstream(
            "The LiteLLM tags of this answer cannot be sent. Enter the tags again.",
            PROVIDER_HEADER_INVALID,
        )
    })?;
    Ok(request.header(TAGS_HEADER, value))
}

/// Sends an answer request (with the connection's custom headers) and returns a successful
/// response. A refused one fails as `http::send` fails, unless its headers report how the proxy
/// handled it (a LiteLLM call id, retries, fallbacks): then the answer is those events, that
/// report and the error, so the failed answer keeps them.
pub(crate) async fn send(
    target: &ProviderTarget,
    request: RequestBuilder,
) -> DomainResult<Result<Response, Events>> {
    let response = deliver(target, request).await?;
    let Some(error) = refusal(target, &response) else {
        return Ok(Ok(response));
    };
    match headers(response.headers()) {
        Some(served) => Ok(Err(stream::iter([
            Ok(LlmEvent::Served(Box::new(served))),
            Err(error),
        ])
        .boxed())),
        None => Err(error),
    }
}

/// What the allow-listed response headers report, `None` when there are none (a server that is
/// not a LiteLLM proxy).
pub(crate) fn headers(headers: &HeaderMap) -> Option<Served> {
    let text = |name: &str| {
        headers
            .get(name)?
            .to_str()
            .ok()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    let number = |name: &str| text(name)?.parse::<f64>().ok();
    let count = |name: &str| text(name)?.parse::<u32>().ok();
    let served = Served {
        model: None,
        cost: number(RESPONSE_COST),
        routing: Routing {
            call_id: text(CALL_ID),
            model_id: text(MODEL_ID),
            api_base: text(MODEL_API_BASE).and_then(|base| api_base(&base)),
            model_group: text(MODEL_GROUP),
            // Looked up afterwards, from the model id (`DeploymentService`).
            routed_to: None,
            attempted_fallbacks: count(ATTEMPTED_FALLBACKS),
            attempted_retries: count(ATTEMPTED_RETRIES),
            fallback_reason: text(FALLBACK_REASON),
            overhead_ms: number(OVERHEAD_MS),
            duration_ms: number(DURATION_MS),
        },
    };
    (served != Served::default()).then_some(served)
}

/// The model a response names.
pub(crate) fn model(model: &str) -> Served {
    Served {
        model: Some(model.to_owned()),
        ..Served::default()
    }
}

/// The token counts of a `usage` as the Responses and Images APIs report it.
pub(crate) fn usage(usage: &Value) -> Usage {
    let count = |value: Option<&Value>| {
        value
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok())
    };
    let input = usage.get("input_tokens_details");
    let output = usage.get("output_tokens_details");
    Usage {
        input_tokens: count(usage.get("input_tokens")),
        output_tokens: count(usage.get("output_tokens")),
        reasoning_tokens: count(output.and_then(|details| details.get("reasoning_tokens"))),
        cache_read_tokens: count(input.and_then(|details| details.get("cached_tokens"))),
        cache_write_tokens: count(input.and_then(|details| details.get("cache_write_tokens"))),
    }
}

/// A body's `usage.cost` (LiteLLM with cost in its usage, OpenRouter), as a report.
pub(crate) fn cost(usage: &Value) -> Option<Served> {
    let cost = usage.get("cost")?.as_f64()?;
    Some(Served {
        cost: Some(cost),
        ..Served::default()
    })
}

/// The changes of the model a stream names: each chunk may repeat it, so only a new name is
/// reported.
#[derive(Debug, Default)]
pub(crate) struct ModelName(Option<String>);

impl ModelName {
    /// The report for `name` when it differs from the last one.
    pub(crate) fn see(&mut self, name: Option<&str>) -> Option<Served> {
        let name = name.map(str::trim).filter(|name| !name.is_empty())?;
        if self.0.as_deref() == Some(name) {
            return None;
        }
        self.0 = Some(name.to_owned());
        Some(model(name))
    }
}

/// The origin (`scheme://host[:port]`) of an API base: its path may carry a credential.
/// `None` when it is not an `http` or `https` URL.
fn api_base(text: &str) -> Option<String> {
    let url = Url::parse(text).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    Some(url.origin().ascii_serialization())
}

#[cfg(test)]
mod tests {
    use copilot_core::{
        BaseUrl, Dialect, NetworkScope, Preset, ProviderId, ProviderKind, ProviderTarget, Tags,
    };
    use reqwest::header::HeaderName;
    use serde_json::json;

    use super::*;

    fn map(pairs: &[(&str, &str)]) -> HeaderMap {
        pairs
            .iter()
            .map(|(name, value)| {
                (
                    HeaderName::from_bytes(name.as_bytes()).expect("a name"),
                    HeaderValue::from_str(value).expect("a value"),
                )
            })
            .collect()
    }

    #[test]
    fn reads_the_litellm_headers() {
        let served = headers(&map(&[
            ("x-litellm-call-id", "c0ffee"),
            ("x-litellm-model-id", "deploy-1"),
            (
                "x-litellm-model-api-base",
                "https://user:pass@api.openai.com/v1/key-in-path?api-key=secret#frag",
            ),
            ("x-litellm-model-group", "gpt-5"),
            ("x-litellm-attempted-fallbacks", "1"),
            ("x-litellm-attempted-retries", "2"),
            ("x-litellm-fallback-reason", "rate limited"),
            ("x-litellm-overhead-duration-ms", "12.5"),
            ("x-litellm-response-duration-ms", "830.25"),
            ("x-litellm-response-cost", "0.00042"),
        ]))
        .expect("a report");
        assert_eq!(served.model, None);
        assert_eq!(served.cost, Some(0.00042));
        assert_eq!(
            served.routing,
            Routing {
                call_id: Some("c0ffee".to_owned()),
                model_id: Some("deploy-1".to_owned()),
                api_base: Some("https://api.openai.com".to_owned()),
                model_group: Some("gpt-5".to_owned()),
                routed_to: None,
                attempted_fallbacks: Some(1),
                attempted_retries: Some(2),
                fallback_reason: Some("rate limited".to_owned()),
                overhead_ms: Some(12.5),
                duration_ms: Some(830.25),
            }
        );
    }

    #[test]
    fn reads_nothing_but_the_allow_list() {
        assert_eq!(
            headers(&map(&[
                ("x-request-id", "req-1"),
                ("x-litellm-key-spend", "12.0"),
                ("x-litellm-version", "1.80.0"),
                ("set-cookie", "session=secret"),
                ("llm_provider-openai-organization", "org-secret"),
            ])),
            None
        );
        let served = headers(&map(&[
            ("x-litellm-attempted-retries", "many"),
            ("x-litellm-response-cost", "free"),
            ("x-litellm-model-api-base", "not a url"),
            ("x-litellm-call-id", "  "),
            ("x-litellm-model-group", "gpt-5"),
        ]))
        .expect("the group");
        assert_eq!(
            served,
            Served {
                routing: Routing {
                    model_group: Some("gpt-5".to_owned()),
                    ..Routing::default()
                },
                ..Served::default()
            }
        );
    }

    #[test]
    fn reports_each_new_model_name_once() {
        let mut name = ModelName::default();
        assert_eq!(name.see(None), None);
        assert_eq!(name.see(Some("")), None);
        assert_eq!(name.see(Some("gpt-5")), Some(model("gpt-5")));
        assert_eq!(name.see(Some("gpt-5")), None);
        assert_eq!(name.see(Some("gpt-5-mini")), Some(model("gpt-5-mini")));
    }

    #[test]
    fn reads_a_cost_from_usage() {
        assert_eq!(
            cost(&json!({"cost": 0.25})).and_then(|s| s.cost),
            Some(0.25)
        );
        assert_eq!(cost(&json!({"cost": "0.25"})), None);
        assert_eq!(cost(&json!({})), None);
    }

    fn target(tags: &[&str]) -> ModelTarget {
        hosted(Preset::Custom, tags)
    }

    fn hosted(preset: Preset, tags: &[&str]) -> ModelTarget {
        ModelTarget {
            provider: ProviderTarget {
                provider_id: ProviderId::of_key("test"),
                kind: ProviderKind::OpenAi,
                preset,
                api: None,
                base_url: BaseUrl::parse("https://litellm.example.com/v1", NetworkScope::Public)
                    .expect("valid"),
                api_key: None,
                headers: Vec::new(),
                network: NetworkScope::Public,
            },
            remote_id: "gpt-5".to_owned(),
            dialect: Dialect::new(ProviderKind::OpenAi, preset),
            tags: Tags::parse(&tags.iter().map(|tag| (*tag).to_owned()).collect::<Vec<_>>())
                .expect("valid tags"),
        }
    }

    #[test]
    fn sends_the_tags_only_when_there_are_some() {
        let clients =
            copilot_security::clients(copilot_security::Purpose::Providers).expect("clients build");
        let request = |target: &ModelTarget| {
            let client = crate::http::client(&clients, &target.provider).expect("a client");
            prepare(
                target,
                client.post("https://litellm.example.com/v1/chat/completions"),
            )
            .expect("valid")
            .build()
            .expect("a request")
        };
        let tagged = request(&target(&["restricted", "team:a"]));
        assert_eq!(tagged.headers()["x-litellm-tags"], "restricted,team:a");
        assert!(
            !request(&target(&[]))
                .headers()
                .contains_key("x-litellm-tags")
        );
    }

    #[test]
    fn asks_only_an_own_server_for_the_streamed_cost() {
        let clients =
            copilot_security::clients(copilot_security::Purpose::Providers).expect("clients build");
        let sent = |target: &ModelTarget| {
            let client = crate::http::client(&clients, &target.provider).expect("a client");
            prepare(
                target,
                client.post("https://litellm.example.com/v1/messages"),
            )
            .expect("valid")
            .build()
            .expect("a request")
            .headers()
            .get(STREAM_COST)
            .map(|value| value.to_str().expect("ascii").to_owned())
        };
        assert_eq!(sent(&target(&[])).as_deref(), Some("true"));
        for preset in [
            Preset::OpenAi,
            Preset::Anthropic,
            Preset::Gemini,
            Preset::OpenRouter,
            Preset::Ollama,
        ] {
            assert_eq!(sent(&hosted(preset, &["restricted"])), None, "{preset:?}");
        }
        assert!(
            copilot_core::ProviderHeaders::reserved(STREAM_COST),
            "a custom header never replaces it"
        );
    }
}

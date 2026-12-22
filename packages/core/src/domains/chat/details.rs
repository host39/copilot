//! How an answer was served, stored with its assistant message (`messages.details`): what
//! Copilot asked for and measured, and what the provider reported about the call (the model
//! that answered, the cost, and a LiteLLM proxy's routing headers). Token counts stay in the
//! message's `usage`.
//!
//! Each assistant message is one provider call (a turn with tool calls saves one assistant
//! message per round), so details are per call and never aggregated.

use url::Url;

use crate::domains::chat::message::Usage;
use crate::domains::provider::Price;
use crate::shared::ids::{FileId, MemoryId};
use crate::shared::tags::Tags;
use crate::shared::text;

/// Reported text values (model names, ids, an API base) are cut to this many characters.
pub const DETAIL_MAX_CHARS: usize = 256;

/// What a LiteLLM proxy reported in its response headers
/// (<https://docs.litellm.ai/docs/proxy/response_headers>): a fixed allow-list, never other
/// headers. Every field is missing unless the proxy sent it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Routing {
    /// `x-litellm-call-id`: LiteLLM's id of the request, for its logs.
    pub call_id: Option<String>,
    /// `x-litellm-model-id`: the deployment that served it (`model_info.id`).
    pub model_id: Option<String>,
    /// `x-litellm-model-api-base`: the upstream's origin (`scheme://host[:port]`); its path,
    /// which may carry a credential, is never kept.
    pub api_base: Option<String>,
    /// `x-litellm-model-group`: the model name the proxy routed (what Copilot asked for).
    pub model_group: Option<String>,
    /// The model name of the deployment in `model_id`, which Copilot looks up in the proxy's
    /// model list (`DeploymentService`); no header carries it. With a router such as an
    /// auto-router it is the model the request was sent to, where `model_group` is the router's.
    pub routed_to: Option<String>,
    /// `x-litellm-attempted-fallbacks`.
    pub attempted_fallbacks: Option<u32>,
    /// `x-litellm-attempted-retries`.
    pub attempted_retries: Option<u32>,
    /// `x-litellm-fallback-reason`.
    pub fallback_reason: Option<String>,
    /// `x-litellm-overhead-duration-ms`: LiteLLM's own processing time.
    pub overhead_ms: Option<f64>,
    /// `x-litellm-response-duration-ms`: the proxy's time for the call. On a streamed answer it
    /// may cover only the time until the stream started.
    pub duration_ms: Option<f64>,
}

impl Routing {
    /// The proxy reported nothing.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Takes every value `later` reports; keeps the rest.
    pub fn merge(&mut self, later: Self) {
        keep_text(&mut self.call_id, later.call_id);
        keep_text(&mut self.model_id, later.model_id);
        keep(
            &mut self.api_base,
            later.api_base.as_deref().and_then(origin),
        );
        keep_text(&mut self.model_group, later.model_group);
        keep_text(&mut self.routed_to, later.routed_to);
        keep(&mut self.attempted_fallbacks, later.attempted_fallbacks);
        keep(&mut self.attempted_retries, later.attempted_retries);
        keep_text(&mut self.fallback_reason, later.fallback_reason);
        keep(&mut self.overhead_ms, finite(later.overhead_ms));
        keep(&mut self.duration_ms, finite(later.duration_ms));
    }
}

/// What a provider reported about how it served an answer, as an adapter read it: the model the
/// response names (Chat Completions chunks' `model`, Responses `response.model`, Anthropic
/// `message.model`), the cost when the provider charged one (`usage.cost` in the body, LiteLLM's
/// `x-litellm-response-cost` header), and LiteLLM's routing headers. A LiteLLM proxy may leave the
/// cost header out of a streamed answer; it puts `usage.cost` in the stream's usage only with its
/// `include_cost_in_streaming_usage` setting (`litellm_settings`) or when the request sends
/// `x-litellm-include-cost-in-streaming-usage: true` (the adapters do for own servers).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Served {
    pub model: Option<String>,
    /// In the provider's currency (US dollars for LiteLLM and OpenRouter).
    pub cost: Option<f64>,
    pub routing: Routing,
}

/// A passage an answer names as what supports it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Source {
    /// As the text has it between `[[` and `]]`.
    pub reference: String,
    pub file_id: FileId,
    pub name: String,
    /// The passage's place in the file, from 1.
    pub part: u32,
    /// The page of a PDF.
    pub page: Option<u32>,
    /// The heading of a Word file it stands under.
    pub heading: Option<String>,
    /// A vision model read it from a scan, so it can be wrong.
    pub scanned: bool,
}

/// The details of one answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AnswerDetails {
    /// The remote model id Copilot asked for.
    pub requested_model: Option<String>,
    /// The model the response reports, which a gateway may have changed.
    pub served_model: Option<String>,
    /// The origin (`scheme://host[:port]`) of the connection's base URL when the answer was
    /// requested; its path, which may carry a credential, is never kept.
    pub api_base: Option<String>,
    /// The LiteLLM tags the request carried (`x-litellm-tags`); empty when none.
    pub tags: Vec<String>,
    /// The memories the request carried.
    pub memories: Vec<MemoryId>,
    /// The passages the text names, in order. A reference in the text that is not here is not
    /// one Copilot gave, and is not shown.
    pub sources: Vec<Source>,
    /// From sending the request to the first streamed text, reasoning, audio, or tool call, as
    /// Copilot measured it.
    pub first_token_ms: Option<u32>,
    /// From sending the request to the end of the answer (or its failure).
    pub total_ms: Option<u32>,
    /// What the provider said the call cost, else Copilot's estimate
    /// ([`AnswerDetails::estimate`]).
    pub cost: Option<f64>,
    /// `cost` is Copilot's estimate: the answer's tokens at the providers file's price.
    pub cost_estimated: bool,
    pub routing: Routing,
}

impl AnswerDetails {
    /// The details Copilot knows before sending: the model it asks for, the origin of the
    /// connection's base URL (`api_base` may be the whole URL), the tags it sends, and the
    /// memories in its system text.
    pub fn request(
        requested_model: &str,
        api_base: &str,
        tags: &Tags,
        memories: &[MemoryId],
    ) -> Self {
        let mut details = Self {
            api_base: origin(api_base),
            tags: tags.to_vec(),
            memories: memories.to_vec(),
            ..Self::default()
        };
        keep_text(
            &mut details.requested_model,
            Some(requested_model.to_owned()),
        );
        details
    }

    /// Leaves out what belongs to the connection: its API base, the upstream's
    /// (`routing.api_base`), and the tags sent unless they are the chat's own (`own_tags`; a
    /// chat that names none sends the connection's default tags). Answers of another user's
    /// shared connection are saved so.
    pub fn hide_connection(&mut self, own_tags: bool) {
        self.api_base = None;
        self.routing.api_base = None;
        if !own_tags {
            self.tags.clear();
        }
    }

    /// Estimates the cost from the answer's tokens when the provider reported none and the model
    /// has a price.
    pub fn estimate(&mut self, price: Option<&Price>, usage: Option<&Usage>) {
        if self.cost.is_some() {
            return;
        }
        self.cost = price
            .zip(usage)
            .and_then(|(price, usage)| price.cost(usage));
        self.cost_estimated = self.cost.is_some();
    }

    /// Records the model name the deployment in `routing.model_id` has.
    pub fn route(&mut self, name: Option<String>) {
        keep_text(&mut self.routing.routed_to, name);
    }

    /// Takes every value `served` reports (a later report replaces an earlier one, so a cost in
    /// the body wins over the header's); text loses control and format characters and is cut to
    /// [`DETAIL_MAX_CHARS`], an API base keeps only its origin, and a cost or duration that is
    /// negative or not a number is ignored.
    pub fn merge(&mut self, served: Served) {
        keep_text(&mut self.served_model, served.model);
        keep(&mut self.cost, finite(served.cost));
        self.routing.merge(served.routing);
    }
}

fn keep<T>(current: &mut Option<T>, new: Option<T>) {
    if new.is_some() {
        *current = new;
    }
}

/// Keeps a non-blank value without control or format characters, cut to [`DETAIL_MAX_CHARS`]
/// characters.
fn keep_text(current: &mut Option<String>, new: Option<String>) {
    let new = new
        .map(|value| {
            text::visible(&value)
                .trim()
                .chars()
                .take(DETAIL_MAX_CHARS)
                .collect::<String>()
        })
        .filter(|value| !value.is_empty());
    keep(current, new);
}

/// The `scheme://host[:port]` of an `http` or `https` URL; `None` for anything else.
fn origin(value: &str) -> Option<String> {
    let url = Url::parse(value.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let origin = url.origin();
    origin
        .is_tuple()
        .then(|| origin.ascii_serialization())
        .filter(|origin| origin.len() <= DETAIL_MAX_CHARS)
}

/// A finite, non-negative number.
fn finite(value: Option<f64>) -> Option<f64> {
    value.filter(|value| value.is_finite() && *value >= 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_of_a_shared_connection_hide_where_they_came_from() {
        let mut details =
            AnswerDetails::request("gpt-5", "http://10.0.0.5:4000/v1", &Tags::default(), &[]);
        details.tags = vec!["team-a".to_owned()];
        details.routing.api_base = Some("https://upstream.example.com".to_owned());
        details.routing.model_group = Some("gpt-5".to_owned());
        assert_eq!(details.api_base.as_deref(), Some("http://10.0.0.5:4000"));
        let mut own = details.clone();
        details.hide_connection(false);
        assert_eq!(details.api_base, None);
        assert_eq!(details.routing.api_base, None);
        assert!(details.tags.is_empty(), "the connection's default tags");
        own.tags = vec!["mine".to_owned()];
        own.hide_connection(true);
        assert_eq!(own.tags, ["mine"], "the chat's own tags stay");
        assert_eq!(own.api_base, None);
        assert_eq!(
            details.routing.model_group.as_deref(),
            Some("gpt-5"),
            "everything else stays"
        );
    }

    #[test]
    fn estimates_a_cost_only_when_none_was_reported() {
        let price = Price {
            input: 2.0,
            output: 10.0,
            cache_read: None,
            cache_write: None,
        };
        let usage = Usage {
            input_tokens: Some(500_000),
            output_tokens: Some(100_000),
            ..Usage::default()
        };
        let mut details = AnswerDetails::default();
        details.estimate(None, Some(&usage));
        details.estimate(Some(&price), None);
        assert_eq!((details.cost, details.cost_estimated), (None, false));
        details.estimate(Some(&price), Some(&usage));
        assert_eq!((details.cost, details.cost_estimated), (Some(2.0), true));

        let mut reported = AnswerDetails {
            cost: Some(0.0),
            ..AnswerDetails::default()
        };
        reported.estimate(Some(&price), Some(&usage));
        assert_eq!((reported.cost, reported.cost_estimated), (Some(0.0), false));
    }

    #[test]
    fn starts_with_what_copilot_sends() {
        let tags = Tags::parse(&["restricted".to_owned()]).unwrap();
        let details = AnswerDetails::request(
            "gpt-5",
            "https://litellm.example.com:8443/secret-token/v1",
            &tags,
            &[],
        );
        assert_eq!(details.requested_model.as_deref(), Some("gpt-5"));
        assert_eq!(
            details.api_base.as_deref(),
            Some("https://litellm.example.com:8443"),
            "the path may carry a credential"
        );
        assert_eq!(details.tags, ["restricted"]);
        assert_eq!(details.served_model, None);
        assert!(details.routing.is_empty());
    }

    #[test]
    fn later_reports_replace_earlier_ones() {
        let mut details = AnswerDetails::default();
        details.merge(Served {
            cost: Some(0.5),
            routing: Routing {
                call_id: Some("call-1".to_owned()),
                attempted_retries: Some(0),
                ..Routing::default()
            },
            ..Served::default()
        });
        details.merge(Served {
            model: Some("gpt-5-mini".to_owned()),
            cost: Some(0.25),
            routing: Routing {
                attempted_retries: Some(2),
                ..Routing::default()
            },
        });
        assert_eq!(details.served_model.as_deref(), Some("gpt-5-mini"));
        assert_eq!(details.cost, Some(0.25));
        assert_eq!(details.routing.call_id.as_deref(), Some("call-1"));
        assert_eq!(details.routing.attempted_retries, Some(2));
    }

    #[test]
    fn ignores_odd_numbers_and_cuts_long_text() {
        let mut details = AnswerDetails {
            cost: Some(1.0),
            ..AnswerDetails::default()
        };
        details.merge(Served {
            model: Some(format!("  {}  ", "m".repeat(DETAIL_MAX_CHARS + 10))),
            cost: Some(f64::NAN),
            routing: Routing {
                overhead_ms: Some(-1.0),
                duration_ms: Some(f64::INFINITY),
                model_id: Some("   ".to_owned()),
                ..Routing::default()
            },
        });
        assert_eq!(details.cost, Some(1.0));
        assert_eq!(
            details.served_model.map(|model| model.chars().count()),
            Some(DETAIL_MAX_CHARS)
        );
        assert!(details.routing.is_empty());
    }

    #[test]
    fn drops_characters_that_do_not_show_and_keeps_only_origins() {
        let mut details = AnswerDetails::default();
        details.merge(Served {
            model: Some("gpt\u{0}-5\u{202E}lmth.exe\u{200B}".to_owned()),
            routing: Routing {
                call_id: Some("\u{0}\u{1}".to_owned()),
                fallback_reason: Some("rate\nlimited".to_owned()),
                api_base: Some("https://user:pass@api.openai.com/v1/key-in-path?x=1".to_owned()),
                ..Routing::default()
            },
            ..Served::default()
        });
        assert_eq!(details.served_model.as_deref(), Some("gpt-5lmth.exe"));
        assert_eq!(details.routing.call_id, None, "nothing visible is left");
        assert_eq!(
            details.routing.fallback_reason.as_deref(),
            Some("ratelimited")
        );
        assert_eq!(
            details.routing.api_base.as_deref(),
            Some("https://api.openai.com")
        );
        details.merge(Served {
            routing: Routing {
                api_base: Some("not a url".to_owned()),
                ..Routing::default()
            },
            ..Served::default()
        });
        assert_eq!(
            details.routing.api_base.as_deref(),
            Some("https://api.openai.com"),
            "an unreadable base is no report"
        );
        let requested = AnswerDetails::request(
            "m\u{0}odel",
            "ftp://files.example.com",
            &Tags::default(),
            &[],
        );
        assert_eq!(requested.requested_model.as_deref(), Some("model"));
        assert_eq!(requested.api_base, None);
    }
}

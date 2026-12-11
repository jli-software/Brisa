//! The ChatGPT subscription as second AI provider (0.10), through the
//! sign-in of the Codex CLI ([`auth`]). **Unofficial:** OpenAI documents the
//! ChatGPT sign-in for Codex itself, not this backend for other programs; it
//! may change or go away (plan, „Stand Etappe 10“).
//!
//! `POST https://chatgpt.com/backend-api/codex/responses` (the Responses
//! API as Codex uses it, source `openai/codex` `codex-rs/codex-api`,
//! 11.12.2026) with `Authorization: Bearer <access token>`,
//! `chatgpt-account-id` and `originator`. The body: the rules as a
//! `developer` message, the articles as `user` message, no tools,
//! `store: false`, `reasoning.effort: low`, and the schema as
//! `text.format` (`json_schema`, strict) – the same schema as for Claude
//! ([`super::prompt::schema`]), so the answer goes through the same check.
//! The backend answers only as a stream (server-sent events); Brisa reads
//! it whole (bounded) and takes the text of `response.output_text.delta`
//! and the usage of `response.completed`.
//!
//! Errors: 401 renews the token once and asks again; 429
//! `usage_limit_reached` is the subscription's limit (with the time it is
//! free again), `usage_not_included` a plan without Codex; 400 with
//! `cyber_policy`/`bio_policy`/`invalid_prompt` is a refusal like Claude's
//! (the packet is halved). Costs nothing per request: usage is counted
//! apart, without francs ([`super::usage_month`]).

pub mod auth;

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

pub use auth::LoginProblem;

use super::{AiError, AiProvider, Answer, Provider, Reply, Task, Usage};

pub const RESPONSES_URL: &str = "https://chatgpt.com/backend-api/codex/responses";
/// How Codex names itself to the backend.
const ORIGINATOR: &str = "codex_cli_rs";
/// A whole request, as for Claude.
pub const TIMEOUT: Duration = Duration::from_secs(180);
/// Largest stream Brisa reads (the events repeat the text: about twice the
/// answer).
const MAX_RESPONSE_BYTES: u64 = 4 * 1024 * 1024;
/// Codes of a 400 or a failed response that decline the content.
const REFUSALS: [&str; 3] = ["cyber_policy", "bio_policy", "invalid_prompt"];

/// The request body for `task` with `model`.
pub fn request_body(task: &Task, model: &str) -> Value {
    let message = |role: &str, text: &str| {
        json!({
            "type": "message",
            "role": role,
            "content": [{ "type": "input_text", "text": text }]
        })
    };
    let mut body = json!({
        "model": model,
        "stream": true,
        "input": [message("developer", &task.system), message("user", &task.user)],
        "tools": [],
        "tool_choice": "auto",
        "parallel_tool_calls": false,
        "reasoning": { "effort": "low" },
        "store": false,
        "include": []
    });
    if let Some(schema) = super::prompt::schema(task.kind, task.style, task.translate) {
        body["text"] = json!({
            "format": {
                "type": "json_schema",
                "name": "brisa",
                "strict": true,
                "schema": schema
            }
        });
    }
    body
}

/// Reads a whole answer: HTTP status, `retry-after`, body (the event
/// stream, or a JSON error).
pub fn parse_response(
    status: u16,
    retry_after: Option<&str>,
    body: &[u8],
    model: &str,
    now: i64,
) -> Result<Reply, AiError> {
    if !(200..300).contains(&status) {
        return error_for(status, retry_after, body, model, now);
    }
    let mut text = String::new();
    let mut refusal = String::new();
    let mut usage = Usage::default();
    let mut end: Option<&str> = None;
    let mut incomplete = String::new();
    let mut fallback: Option<String> = None;
    for line in String::from_utf8_lossy(body).lines() {
        let Some(data) = line.strip_prefix("data:") else {
            continue;
        };
        let data = data.trim();
        if data.is_empty() || data == "[DONE]" {
            continue;
        }
        let Ok(event) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        match event["type"].as_str().unwrap_or_default() {
            "response.output_text.delta" => text.push_str(event["delta"].as_str().unwrap_or("")),
            "response.refusal.delta" => refusal.push_str(event["delta"].as_str().unwrap_or("")),
            "response.completed" => {
                usage = usage_of(&event["response"]["usage"]);
                fallback = output_text(&event["response"]);
                end = Some("completed");
                break;
            }
            "response.incomplete" => {
                usage = usage_of(&event["response"]["usage"]);
                incomplete = event["response"]["incomplete_details"]["reason"]
                    .as_str()
                    .unwrap_or("unknown")
                    .to_string();
                end = Some("incomplete");
                break;
            }
            "response.failed" => {
                return failed(&event["response"]["error"], model, now);
            }
            "error" => {
                let error = if event["error"].is_object() {
                    &event["error"]
                } else {
                    &event
                };
                return failed(error, model, now);
            }
            _ => {}
        }
    }
    let answer = match end {
        Some("completed") => {
            if text.is_empty()
                && let Some(t) = fallback
            {
                text = t;
            }
            if !text.is_empty() {
                Answer::Text(text)
            } else if !refusal.is_empty() {
                Answer::Refused(None)
            } else {
                return Err(AiError::BadResponse(crate::t!(
                    "ai.no_text",
                    reason = "completed"
                )));
            }
        }
        Some(_) if incomplete == "content_filter" => Answer::Refused(Some(incomplete)),
        Some(_) => Answer::Truncated((!text.is_empty()).then_some(text)),
        // The stream broke off before its end.
        None => {
            return Err(AiError::Network(crate::t!("codex.stream_cut").into()));
        }
    };
    Ok(Reply { usage, answer })
}

/// The text of `response.output` (if the deltas were missing).
fn output_text(response: &Value) -> Option<String> {
    let text: String = response["output"]
        .as_array()?
        .iter()
        .filter(|item| item["type"] == "message")
        .flat_map(|item| item["content"].as_array().into_iter().flatten())
        .filter(|part| part["type"] == "output_text")
        .filter_map(|part| part["text"].as_str())
        .collect();
    (!text.is_empty()).then_some(text)
}

/// `usage`: `input_tokens` holds the cached ones; Brisa counts them apart.
fn usage_of(usage: &Value) -> Usage {
    let n = |v: &Value| v.as_u64().unwrap_or(0);
    let input = n(&usage["input_tokens"]);
    let cached = n(&usage["input_tokens_details"]["cached_tokens"]).min(input);
    Usage {
        input_tokens: input - cached,
        output_tokens: n(&usage["output_tokens"]),
        cache_read_tokens: cached,
        cache_write_tokens: 0,
    }
}

/// A response that failed in the stream (`response.failed`, `error`).
fn failed(error: &Value, model: &str, now: i64) -> Result<Reply, AiError> {
    let code = error["code"].as_str().unwrap_or_default();
    let kind = error["type"].as_str().unwrap_or_default();
    if REFUSALS.contains(&code) {
        return Ok(Reply {
            usage: Usage::default(),
            answer: Answer::Refused(Some(code.to_string())),
        });
    }
    if kind == "usage_limit_reached" || code == "usage_limit_reached" {
        return Err(AiError::UsageLimit {
            resets_at: resets_at(error, now),
        });
    }
    if kind == "usage_not_included" || code == "usage_not_included" {
        return Err(AiError::NotIncluded);
    }
    match code {
        "rate_limit_exceeded" | "slow_down" => Err(AiError::RateLimited { retry_after: None }),
        "server_is_overloaded" | "server_error" | "internal_error" => Err(AiError::Busy {
            status: 503,
            retry_after: None,
        }),
        "model_not_found" | "unsupported_model" => {
            Err(AiError::ModelUnsupported(model.to_string()))
        }
        _ => Err(AiError::BadResponse(message_of(error))),
    }
}

/// When the limit is free again: `resets_at` (Unix seconds) or
/// `resets_in_seconds`.
fn resets_at(error: &Value, now: i64) -> Option<i64> {
    error["resets_at"]
        .as_i64()
        .or_else(|| error["resets_in_seconds"].as_i64().map(|s| now + s))
        .filter(|t| *t > 0)
}

/// The backend's own message, short (it never holds a token).
fn message_of(error: &Value) -> String {
    let message = error["message"]
        .as_str()
        .or_else(|| error.as_str())
        .unwrap_or(crate::t!("ai.no_message"));
    message.chars().take(200).collect()
}

/// An answer that is not 2xx: `{"error": {...}}` or `{"detail": "..."}`.
fn error_for(
    status: u16,
    retry_after: Option<&str>,
    body: &[u8],
    model: &str,
    now: i64,
) -> Result<Reply, AiError> {
    let value: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let error = if value["error"].is_object() {
        &value["error"]
    } else if !value["detail"].is_null() {
        &value["detail"]
    } else {
        &value["error"]
    };
    let code = error["code"].as_str().unwrap_or_default();
    let kind = error["type"].as_str().unwrap_or_default();
    let retry_after = retry_after
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|s| s.is_finite() && *s >= 0.0)
        .map(|s| Duration::from_secs_f64(s.min(3600.0)));
    match status {
        401 => Err(AiError::CodexLogin(LoginProblem::Expired)),
        403 if kind == "usage_not_included" || code == "usage_not_included" => {
            Err(AiError::NotIncluded)
        }
        429 if kind == "usage_limit_reached" || code == "usage_limit_reached" => {
            Err(AiError::UsageLimit {
                resets_at: resets_at(error, now),
            })
        }
        429 if kind == "usage_not_included" || code == "usage_not_included" => {
            Err(AiError::NotIncluded)
        }
        429 => Err(AiError::RateLimited { retry_after }),
        400 if REFUSALS.contains(&code) => Ok(Reply {
            usage: Usage::default(),
            answer: Answer::Refused(Some(code.to_string())),
        }),
        400 | 404 if is_model_problem(&message_of(error), code) => {
            Err(AiError::ModelUnsupported(model.to_string()))
        }
        500..=599 => Err(AiError::Busy {
            status,
            retry_after,
        }),
        _ => Err(AiError::Rejected {
            status,
            message: message_of(error),
        }),
    }
}

/// „The 'x' model is not supported when using Codex with a ChatGPT
/// account“ and the like.
fn is_model_problem(message: &str, code: &str) -> bool {
    let m = message.to_lowercase();
    code.contains("model")
        || (m.contains("model")
            && (m.contains("not supported")
                || m.contains("does not exist")
                || m.contains("not found")))
}

/// A model of the subscription, as Codex lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    pub slug: String,
    pub name: String,
}

/// The models Codex offers in its list, smallest work first as Codex sorts
/// them (`priority`), from `models_cache.json` (Codex writes it when it
/// starts). Without the file: only the default. The chosen one stays in the
/// list even if Codex no longer names it (the request then says so).
pub fn models(home: &Path, chosen: &str) -> Vec<Model> {
    let mut list: Vec<(i64, Model)> = std::fs::File::open(home.join("models_cache.json"))
        .ok()
        .and_then(|f| crate::fetch::read_limited(f, 8 * 1024 * 1024).ok())
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|v| v["models"].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter(|m| m["visibility"].as_str().unwrap_or("list") == "list")
        .filter_map(|m| {
            let slug = crate::settings::clean_model(m["slug"].as_str()?);
            if slug.is_empty() {
                return None;
            }
            let name = m["display_name"]
                .as_str()
                .map(|n| n.chars().take(40).collect())
                .unwrap_or_else(|| slug.clone());
            Some((
                m["priority"].as_i64().unwrap_or(i64::MAX),
                Model { slug, name },
            ))
        })
        .collect();
    list.sort_by_key(|(p, _)| *p);
    let mut out: Vec<Model> = list.into_iter().map(|(_, m)| m).collect();
    for wanted in [crate::settings::DEFAULT_CODEX_MODEL, chosen] {
        if !wanted.is_empty() && !out.iter().any(|m| m.slug == wanted) {
            out.push(Model {
                slug: wanted.to_string(),
                name: wanted.to_string(),
            });
        }
    }
    out
}

/// The provider: the Codex home (sign-in read for every request) and the
/// model.
pub struct Codex {
    client: reqwest::blocking::Client,
    auth: auth::Auth,
    model: String,
    responses_url: String,
}

impl std::fmt::Debug for Codex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Codex {{ model: {} }}", self.model)
    }
}

impl Codex {
    pub fn new(home: PathBuf, model: &str) -> Result<Self, String> {
        Self::with_urls(home, model, RESPONSES_URL, auth::TOKEN_URL, true)
    }

    /// With other addresses: tests against a local server (`https_only`
    /// off only there).
    pub fn with_urls(
        home: PathBuf,
        model: &str,
        responses_url: &str,
        token_url: &str,
        https_only: bool,
    ) -> Result<Self, String> {
        let client = reqwest::blocking::Client::builder()
            .user_agent(crate::user_agent())
            .timeout(TIMEOUT)
            .connect_timeout(crate::fetch::CONNECT_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .https_only(https_only)
            .build()
            .map_err(|e| format!("HTTP-Client: {e}"))?;
        Ok(Self {
            auth: auth::Auth::new(home, token_url, client.clone()),
            client,
            model: model.to_string(),
            responses_url: responses_url.to_string(),
        })
    }

    fn send(
        &self,
        task: &Task,
        tokens: &auth::Tokens,
    ) -> Result<(u16, Option<String>, Vec<u8>), AiError> {
        let mut bearer =
            reqwest::header::HeaderValue::from_str(&format!("Bearer {}", tokens.access))
                .map_err(|_| AiError::CodexLogin(LoginProblem::Broken))?;
        bearer.set_sensitive(true);
        let mut request = self
            .client
            .post(&self.responses_url)
            .header(reqwest::header::AUTHORIZATION, bearer)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header(reqwest::header::ACCEPT, "text/event-stream")
            .header("originator", ORIGINATOR);
        if let Some(account) = &tokens.account
            && let Ok(mut value) = reqwest::header::HeaderValue::from_str(account)
        {
            value.set_sensitive(true);
            request = request.header("chatgpt-account-id", value);
        }
        let response = request
            .body(request_body(task, &self.model).to_string())
            .send()
            .map_err(network)?;
        let status = response.status().as_u16();
        let retry_after = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let body =
            crate::fetch::read_limited(response, MAX_RESPONSE_BYTES).map_err(AiError::Network)?;
        Ok((status, retry_after, body))
    }
}

impl Provider for Codex {
    fn kind(&self) -> AiProvider {
        AiProvider::Codex
    }

    fn complete(&self, task: &Task) -> Result<Reply, AiError> {
        let now = crate::now();
        let mut tokens = self.auth.tokens(now)?;
        let (mut status, mut retry_after, mut body) = self.send(task, &tokens)?;
        if status == 401 {
            // The token was refused before its time: renew once.
            tokens = self.auth.renew(&tokens, auth::Reason::Unauthorized, now)?;
            (status, retry_after, body) = self.send(task, &tokens)?;
        }
        parse_response(status, retry_after.as_deref(), &body, &self.model, now)
    }
}

/// A network error without URL and headers.
fn network(e: reqwest::Error) -> AiError {
    AiError::Network(if e.is_timeout() {
        crate::t!("fetch.timeout").into()
    } else if e.is_connect() {
        crate::t!("fetch.no_connection").into()
    } else {
        e.without_url().to_string()
    })
}

#[cfg(test)]
mod tests;

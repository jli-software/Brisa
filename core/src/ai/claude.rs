//! Claude Haiku 5.5 over the Messages API, by plain HTTP (there is no
//! official Rust SDK).
//!
//! `POST https://api.anthropic.com/v1/messages` with `x-api-key` and
//! `anthropic-version: 2026-10-21`. The answer format is fixed by a JSON
//! schema (`output_config.format`), effort is `low`, `thinking` stays
//! unset (Haiku 5.5 thinks adaptively, and a thinking block may come
//! first: the answer is the first block of `type == "text"`). No
//! `temperature`/`top_p`/`top_k` and no prefill (both 400). `stop_reason`
//! is checked before the text: `refusal` (safety filter, no server-side
//! fallback for Haiku) is no answer; `max_tokens` (cut off) keeps the text
//! so far, from which [`super::check::salvage`] may save the part before
//! the reading version.
//!
//! The key goes only into the request header; [`Claude`] never prints it.

use std::time::Duration;

use serde_json::{Value, json};

use super::{AiError, Answer, Provider, Reply, Task, TaskKind, Usage};

pub const ENDPOINT: &str = "https://api.anthropic.com/v1/messages";
pub const API_VERSION: &str = "2026-10-21";
/// A whole request; an overview of 25 articles takes some seconds, a
/// reading version of a long article up to a minute or two.
pub const TIMEOUT: Duration = Duration::from_secs(180);
/// Largest answer Brisa reads.
const MAX_RESPONSE_BYTES: u64 = 2 * 1024 * 1024;

/// Room for the answer, thinking included. A reading version of 15 000
/// characters is about 5000 tokens in German; non-streaming requests stay
/// below ~16 000 (HTTP timeouts).
pub fn max_tokens(kind: TaskKind, translate: bool) -> u32 {
    match (kind, translate) {
        (TaskKind::Overview, _) => 8_000,
        (TaskKind::Reading, true) => 12_000,
        (TaskKind::Reading, false) => 3_000,
        (TaskKind::Full, true) => 13_000,
        (TaskKind::Full, false) => 4_000,
        (TaskKind::Ping, _) => 400,
        (TaskKind::GithubRepos, _) => 6_000,
        (TaskKind::GithubReleases, _) => 5_000,
        (TaskKind::DevEntries, _) => 3_000,
    }
}

/// The request body for `task`.
pub fn request_body(task: &Task) -> Value {
    let mut output_config = json!({ "effort": "low" });
    if let Some(schema) =
        super::prompt::schema(task.kind, task.style, task.translate, &task.categories)
    {
        output_config["format"] = json!({ "type": "json_schema", "schema": schema });
    }
    json!({
        "model": super::MODEL,
        "max_tokens": max_tokens(task.kind, task.translate),
        // The stable part as one cached block (rules + profile).
        "system": [{
            "type": "text",
            "text": task.system,
            "cache_control": { "type": "ephemeral" }
        }],
        "messages": [{ "role": "user", "content": task.user }],
        "output_config": output_config
    })
}

/// Reads an answer: HTTP status, `retry-after` header, body.
pub fn parse_response(
    status: u16,
    retry_after: Option<&str>,
    body: &[u8],
) -> Result<Reply, AiError> {
    if !(200..300).contains(&status) {
        return Err(error_for(status, retry_after, body));
    }
    let value: Value = serde_json::from_slice(body)
        .map_err(|_| AiError::BadResponse(crate::t!("ai.no_json").into()))?;
    let usage = usage_of(&value["usage"]);
    let stop = value["stop_reason"].as_str().unwrap_or_default();
    let text = value["content"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|block| block["type"] == "text")
        .and_then(|block| block["text"].as_str());
    let answer = match stop {
        "refusal" => Answer::Refused(
            value["stop_details"]["category"]
                .as_str()
                .map(str::to_string),
        ),
        "max_tokens" => Answer::Truncated(text.map(str::to_string)),
        _ => match text {
            Some(text) => Answer::Text(text.to_string()),
            None => return Err(AiError::BadResponse(crate::t!("ai.no_text", reason = stop))),
        },
    };
    Ok(Reply { usage, answer })
}

fn usage_of(usage: &Value) -> Usage {
    let n = |key: &str| usage[key].as_u64().unwrap_or(0);
    Usage {
        input_tokens: n("input_tokens"),
        output_tokens: n("output_tokens"),
        cache_read_tokens: n("cache_read_input_tokens"),
        cache_write_tokens: n("cache_creation_input_tokens"),
    }
}

/// The `retry-after` header (seconds), at most an hour.
pub(super) fn wait_of(retry_after: Option<&str>) -> Option<Duration> {
    retry_after
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|s| s.is_finite() && *s >= 0.0)
        .map(|s| Duration::from_secs_f64(s.min(3600.0)))
}

/// An error answer: `{"type": "error", "error": {"type", "message",
/// "details": {"error_code"}}}`.
fn error_for(status: u16, retry_after: Option<&str>, body: &[u8]) -> AiError {
    let value: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let error = &value["error"];
    let code = error["details"]["error_code"].as_str().unwrap_or_default();
    let retry_after = wait_of(retry_after);
    match status {
        401 => AiError::Unauthorized,
        402 => AiError::NoCredit,
        403 => AiError::Forbidden,
        429 if code == "enforced_spend_limit_reached" => AiError::SpendLimit,
        429 => AiError::RateLimited { retry_after },
        500..=599 => AiError::Busy {
            status,
            retry_after,
        },
        _ => {
            // The API's own message helps with a 400; it never holds the key.
            let message: String = error["message"]
                .as_str()
                .unwrap_or(crate::t!("ai.no_message"))
                .chars()
                .take(200)
                .collect();
            AiError::Rejected { status, message }
        }
    }
}

/// The provider: an HTTP client and the key.
pub struct Claude {
    client: reqwest::blocking::Client,
    key: String,
}

impl std::fmt::Debug for Claude {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Claude { key: *** }")
    }
}

impl Claude {
    pub fn new(key: &str) -> Result<Self, String> {
        let client = crate::net::builder(TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .https_only(true)
            .build()
            .map_err(|e| format!("HTTP-Client: {e}"))?;
        Ok(Self {
            client,
            key: key.trim().to_string(),
        })
    }
}

impl Provider for Claude {
    fn complete(&self, task: &Task) -> Result<Reply, AiError> {
        let mut key =
            reqwest::header::HeaderValue::from_str(&self.key).map_err(|_| AiError::Unauthorized)?;
        key.set_sensitive(true);
        let response = self
            .client
            .post(ENDPOINT)
            .header("x-api-key", key)
            .header("anthropic-version", API_VERSION)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(request_body(task).to_string())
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
        parse_response(status, retry_after.as_deref(), &body)
    }
}

pub(super) fn network(e: reqwest::Error) -> AiError {
    AiError::Network(if e.is_timeout() {
        crate::t!("fetch.timeout").into()
    } else if e.is_connect() {
        crate::t!("fetch.no_connection").into()
    } else {
        // Without the URL and without headers.
        e.without_url().to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn testdaten(name: &str) -> Vec<u8> {
        std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../testdaten/ki")
                .join(name),
        )
        .unwrap()
    }

    fn task(kind: TaskKind) -> Task {
        Task {
            kind,
            system: "Regeln".into(),
            user: "<article id=\"1\">…</article>".into(),
            ids: vec![1],
            translate: false,
            style: super::super::Style::Security,
            categories: vec!["Security".into()],
        }
    }

    #[test]
    fn anfrage_wie_dokumentiert() {
        let body = request_body(&task(TaskKind::Overview));
        assert_eq!(body["model"], "claude-haiku-5-5");
        assert_eq!(body["max_tokens"], 8000);
        assert_eq!(body["output_config"]["effort"], "low");
        assert_eq!(body["output_config"]["format"]["type"], "json_schema");
        assert_eq!(body["system"][0]["cache_control"]["type"], "ephemeral");
        assert_eq!(body["messages"][0]["role"], "user");
        // Verboten bzw. nicht gewollt: Sampling, thinking, Prefill, fallbacks.
        for key in [
            "temperature",
            "top_p",
            "top_k",
            "thinking",
            "fallbacks",
            "tools",
        ] {
            assert!(body.get(key).is_none(), "{key}");
        }
        assert_eq!(body["messages"].as_array().unwrap().len(), 1);
        // Ping ohne Schema.
        let ping = request_body(&task(TaskKind::Ping));
        assert!(ping["output_config"].get("format").is_none());
        // Lesehilfe: mit Lesefassung viel Raum, sonst wenig.
        let mut reading = task(TaskKind::Reading);
        assert_eq!(request_body(&reading)["max_tokens"], 3000);
        let schema = &request_body(&reading)["output_config"]["format"]["schema"];
        assert!(schema["properties"].get("reading_de").is_none());
        reading.translate = true;
        let body = request_body(&reading);
        assert_eq!(body["max_tokens"], 12000);
        let schema = &body["output_config"]["format"]["schema"];
        assert_eq!(schema["required"][2], "reading_de");
        // Reihenfolge bleibt im gesendeten Text (Lesefassung zuletzt).
        let sent = body.to_string();
        assert!(sent.find("\"assessment_de\"").unwrap() < sent.find("\"reading_de\"").unwrap());
        let mut full = task(TaskKind::Full);
        full.translate = true;
        let sent = request_body(&full).to_string();
        assert!(sent.find("\"topic\"").unwrap() < sent.find("\"assessment_de\"").unwrap());
    }

    #[test]
    fn antwort_ok() {
        let reply = parse_response(200, None, &testdaten("ok.json")).unwrap();
        let Answer::Text(text) = &reply.answer else {
            panic!("{reply:?}")
        };
        assert!(text.contains("\"articles\""));
        assert_eq!(reply.usage.input_tokens, 1200);
        assert_eq!(reply.usage.output_tokens, 300);
        assert_eq!(reply.usage.cache_read_tokens, 900);
    }

    #[test]
    fn denkblock_vorne_wird_uebersprungen() {
        let reply = parse_response(200, None, &testdaten("thinking.json")).unwrap();
        assert_eq!(
            reply.answer,
            Answer::Text("{\"summary_de\":\"Kurz und klar.\"}".into())
        );
        let reply = parse_response(200, None, &testdaten("lesehilfe.json")).unwrap();
        assert!(matches!(&reply.answer, Answer::Text(t) if t.starts_with("{\"assessment_de\"")));
    }

    #[test]
    fn ablehnung_und_abgeschnitten() {
        let reply = parse_response(200, None, &testdaten("refusal.json")).unwrap();
        assert_eq!(reply.answer, Answer::Refused(Some("cyber".into())));
        assert!(reply.usage.input_tokens > 0, "auch Ablehnungen kosten");
        let reply = parse_response(200, None, &testdaten("max_tokens.json")).unwrap();
        assert_eq!(
            reply.answer,
            Answer::Truncated(Some("{\"articles\":[{\"id\":1,\"title_de\":\"Exch".into()))
        );
    }

    #[test]
    fn fehler_der_api() {
        assert_eq!(
            parse_response(401, None, &testdaten("401.json")).unwrap_err(),
            AiError::Unauthorized
        );
        assert_eq!(
            parse_response(429, Some("7"), &testdaten("429.json")).unwrap_err(),
            AiError::RateLimited {
                retry_after: Some(Duration::from_secs(7))
            }
        );
        assert_eq!(
            parse_response(429, None, &testdaten("429-limit.json")).unwrap_err(),
            AiError::SpendLimit
        );
        assert!(matches!(
            parse_response(529, None, b"{}").unwrap_err(),
            AiError::Busy { status: 529, .. }
        ));
        assert_eq!(
            parse_response(402, None, b"").unwrap_err(),
            AiError::NoCredit
        );
        let AiError::Rejected { status, message } =
            parse_response(400, None, &testdaten("400.json")).unwrap_err()
        else {
            panic!()
        };
        assert_eq!(status, 400);
        assert!(message.contains("temperature"), "{message}");
        assert!(matches!(
            parse_response(200, None, b"<html>").unwrap_err(),
            AiError::BadResponse(_)
        ));
    }

    #[test]
    fn schluessel_bleibt_geheim() {
        let claude = Claude::new("sk-ant-api03-geheim-geheim-geheim").unwrap();
        let shown = format!("{claude:?}");
        assert!(!shown.contains("geheim"), "{shown}");
    }
}

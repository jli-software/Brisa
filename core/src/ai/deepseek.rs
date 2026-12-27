//! DeepSeek Flash over its own Chat Completions API, by plain HTTP (the
//! third provider, 0.26).
//!
//! `POST https://api.deepseek.com/chat/completions` with a bearer key.
//! Thinking is switched off (it is on by default): sorting and shortening
//! news needs none, and the answer comes at once. The API guarantees valid
//! JSON (`response_format: json_object`) but takes no schema, so the schema
//! and an example stand at the end of the system text ([`format_rule`]);
//! [`super::check`] checks the answer as it does for every provider. The
//! API caches the start of a prompt by itself: rules and profile stand
//! first and stay the same.
//!
//! `finish_reason` is checked before the text: `content_filter` is no
//! answer, `length` a cut-off one. The API may send an empty text now and
//! then; that counts as an unusable answer and is asked again.
//!
//! The key goes only into the request header; [`DeepSeek`] never prints it.

use std::time::Duration;

use serde_json::{Value, json};

use super::claude::max_tokens;
use super::{AiError, AiProvider, Answer, Provider, Reply, Task, Usage};

pub const ENDPOINT: &str = "https://api.deepseek.com/chat/completions";
/// The small, fast model (V4.1 Flash since December 2026; the API names it
/// without a version).
pub const MODEL: &str = "deepseek-flash";
pub const TIMEOUT: Duration = Duration::from_secs(180);
const MAX_RESPONSE_BYTES: u64 = 2 * 1024 * 1024;

/// US dollars per million tokens (list of 27.12.2026).
pub const PRICE_INPUT_USD: f64 = 0.15;
pub const PRICE_CACHED_USD: f64 = 0.003;
pub const PRICE_OUTPUT_USD: f64 = 0.60;
/// At peak hours everything costs this many times as much.
pub const PEAK_FACTOR: f64 = 2.0;

/// Peak hours: 01–04 and 06–10 UTC from Monday to Friday. Chinese holidays
/// are cheaper; Brisa does not know them and counts too much rather than
/// too little.
pub fn is_peak(now: i64) -> bool {
    use chrono::{Datelike as _, TimeZone as _, Timelike as _};
    chrono::Utc.timestamp_opt(now, 0).single().is_some_and(|t| {
        t.weekday().num_days_from_monday() < 5 && matches!(t.hour(), 1..=3 | 6..=9)
    })
}

/// What `usage` costs at `now`, in Swiss francs.
pub fn cost_chf(usage: Usage, now: i64) -> f64 {
    let usd = ((usage.input_tokens + usage.cache_write_tokens) as f64 * PRICE_INPUT_USD
        + usage.cache_read_tokens as f64 * PRICE_CACHED_USD
        + usage.output_tokens as f64 * PRICE_OUTPUT_USD)
        / 1_000_000.0;
    let factor = if is_peak(now) { PEAK_FACTOR } else { 1.0 };
    usd * factor * super::CHF_PER_USD
}

/// The end of the system text: the answer's schema and an example (the API
/// asks for the word „json“ and an example).
fn format_rule(schema: &Value) -> String {
    format!(
        "\n\nANTWORTFORMAT / ANSWER FORMAT\nAntworte mit genau einem json-Objekt nach diesem \
         JSON-Schema, alle Felder, kein Text davor oder danach. Answer with exactly one json \
         object of this JSON schema, all fields, no text around it.\nSchema: {schema}\n\
         Aufbau / shape: {}",
        example(schema)
    )
}

/// The smallest value of `schema`: what an answer looks like.
fn example(schema: &Value) -> Value {
    if let Some(first) = schema["enum"].as_array().and_then(|e| e.first()) {
        return first.clone();
    }
    match schema["type"].as_str() {
        Some("object") => Value::Object(
            schema["properties"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(key, field)| (key.clone(), example(field)))
                .collect(),
        ),
        Some("array") => json!([example(&schema["items"])]),
        Some("integer") => json!(1),
        Some("boolean") => json!(false),
        _ => json!("…"),
    }
}

/// The request body for `task`.
pub fn request_body(task: &Task) -> Value {
    let schema = super::prompt::schema(task.kind, task.style, task.translate, &task.categories);
    let mut system = task.system.clone();
    if let Some(schema) = &schema {
        system.push_str(&format_rule(schema));
    }
    let mut body = json!({
        "model": MODEL,
        "max_tokens": max_tokens(task.kind, task.translate),
        "thinking": { "type": "disabled" },
        "messages": [
            { "role": "system", "content": system },
            { "role": "user", "content": task.user }
        ],
        "stream": false
    });
    if schema.is_some() {
        body["response_format"] = json!({ "type": "json_object" });
    }
    body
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
    let n = |v: &Value| v.as_u64().unwrap_or(0);
    let usage = &value["usage"];
    let hit = n(&usage["prompt_cache_hit_tokens"]);
    let usage = Usage {
        // Without the split everything counts as not cached.
        input_tokens: usage["prompt_cache_miss_tokens"]
            .as_u64()
            .unwrap_or_else(|| n(&usage["prompt_tokens"]).saturating_sub(hit)),
        output_tokens: n(&usage["completion_tokens"]),
        cache_read_tokens: hit,
        cache_write_tokens: 0,
    };
    let choice = &value["choices"][0];
    let text = choice["message"]["content"].as_str();
    let answer = match choice["finish_reason"].as_str().unwrap_or_default() {
        "content_filter" => Answer::Refused(Some("content_filter".into())),
        "length" => Answer::Truncated(text.map(str::to_string)),
        // Broken off by the server: like an overload, wait and try again.
        "insufficient_system_resource" | "aborted" => {
            return Err(AiError::Busy {
                status: 503,
                retry_after: None,
            });
        }
        reason => match text {
            Some(text) => Answer::Text(text.trim().to_string()),
            None => {
                return Err(AiError::BadResponse(crate::t!(
                    "ai.no_text",
                    reason = reason
                )));
            }
        },
    };
    Ok(Reply { usage, answer })
}

/// An error answer: `{"error": {"message": …}}`.
fn error_for(status: u16, retry_after: Option<&str>, body: &[u8]) -> AiError {
    let retry_after = super::claude::wait_of(retry_after);
    match status {
        401 => AiError::Unauthorized,
        402 => AiError::NoCredit,
        403 => AiError::Forbidden,
        429 => AiError::RateLimited { retry_after },
        500..=599 => AiError::Busy {
            status,
            retry_after,
        },
        _ => {
            let value: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
            let message = value["error"]["message"]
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
pub struct DeepSeek {
    client: reqwest::blocking::Client,
    key: String,
}

impl std::fmt::Debug for DeepSeek {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DeepSeek { key: *** }")
    }
}

impl DeepSeek {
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

impl Provider for DeepSeek {
    fn kind(&self) -> AiProvider {
        AiProvider::DeepSeek
    }

    fn complete(&self, task: &Task) -> Result<Reply, AiError> {
        let mut key = reqwest::header::HeaderValue::from_str(&format!("Bearer {}", self.key))
            .map_err(|_| AiError::Unauthorized)?;
        key.set_sensitive(true);
        let response = self
            .client
            .post(ENDPOINT)
            .header(reqwest::header::AUTHORIZATION, key)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(request_body(task).to_string())
            .send()
            .map_err(super::claude::network)?;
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

#[cfg(test)]
mod tests {
    use super::super::{Style, TaskKind};
    use super::*;

    fn task(kind: TaskKind) -> Task {
        Task {
            kind,
            system: "Regeln".into(),
            user: "<article id=\"1\">…</article>".into(),
            ids: vec![1],
            translate: false,
            style: Style::Security,
            categories: vec!["Security".into()],
        }
    }

    fn answer(content: &str, reason: &str) -> Vec<u8> {
        json!({
            "choices": [{
                "index": 0,
                "message": { "role": "assistant", "content": content },
                "finish_reason": reason
            }],
            "usage": {
                "prompt_tokens": 1000, "completion_tokens": 50,
                "prompt_cache_hit_tokens": 800, "prompt_cache_miss_tokens": 200
            }
        })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn anfrage_wie_dokumentiert() {
        let body = request_body(&task(TaskKind::Overview));
        assert_eq!(body["model"], "deepseek-flash");
        assert_eq!(body["thinking"]["type"], "disabled");
        assert_eq!(body["response_format"]["type"], "json_object");
        let system = body["messages"][0]["content"].as_str().unwrap();
        // Das Gleichbleibende zuerst (Cache), dann Schema und Beispiel.
        assert!(system.starts_with("Regeln\n\nANTWORTFORMAT"), "{system}");
        assert!(system.contains("json"));
        assert!(system.contains("\"significance\":1"), "{system}");
        assert_eq!(body["messages"].as_array().unwrap().len(), 2);
        // Ping: reiner Text.
        let ping = request_body(&task(TaskKind::Ping));
        assert!(ping.get("response_format").is_none());
        assert_eq!(ping["messages"][0]["content"], "Regeln");
    }

    /// The example in the prompt passes Brisa's own check.
    #[test]
    fn beispiel_ist_eine_gueltige_antwort() {
        let categories = vec!["Security".to_string()];
        let schema =
            super::super::prompt::schema(TaskKind::Overview, Style::Security, false, &categories)
                .unwrap();
        let items = super::super::check::overview(
            &example(&schema).to_string(),
            &[1],
            Style::Security,
            &[("Security".to_string(), Style::Security)],
        )
        .unwrap();
        assert_eq!(items.len(), 1);
    }

    #[test]
    fn antwort_und_verbrauch() {
        let reply = parse_response(200, None, &answer(" {\"a\":1}\n", "stop")).unwrap();
        assert_eq!(reply.answer, Answer::Text("{\"a\":1}".into()));
        assert_eq!(reply.usage.input_tokens, 200);
        assert_eq!(reply.usage.cache_read_tokens, 800);
        assert_eq!(reply.usage.output_tokens, 50);
        assert_eq!(
            parse_response(200, None, &answer("{\"a\"", "length"))
                .unwrap()
                .answer,
            Answer::Truncated(Some("{\"a\"".into()))
        );
        assert!(matches!(
            parse_response(200, None, &answer("", "content_filter"))
                .unwrap()
                .answer,
            Answer::Refused(_)
        ));
        // Leerer Text: unbrauchbar, aber kein Abbruch.
        assert_eq!(
            parse_response(200, None, &answer("", "stop"))
                .unwrap()
                .answer,
            Answer::Text(String::new())
        );
        assert!(
            parse_response(200, None, &answer("", "aborted"))
                .unwrap_err()
                .is_transient()
        );
    }

    #[test]
    fn fehler_der_api() {
        let error = |status| parse_response(status, Some("7"), b"{}").unwrap_err();
        assert_eq!(error(401), AiError::Unauthorized);
        assert_eq!(error(402), AiError::NoCredit);
        assert_eq!(
            error(429),
            AiError::RateLimited {
                retry_after: Some(Duration::from_secs(7))
            }
        );
        assert!(error(503).is_transient());
        let body = br#"{"error":{"message":"Invalid max_tokens","type":"invalid_request_error"}}"#;
        assert_eq!(
            parse_response(422, None, body).unwrap_err(),
            AiError::Rejected {
                status: 422,
                message: "Invalid max_tokens".into()
            }
        );
    }

    #[test]
    fn kosten_zur_spitzenzeit_doppelt() {
        use chrono::TimeZone as _;
        let at = |d, h| {
            chrono::Utc
                .with_ymd_and_hms(2026, 12, d, h, 30, 0)
                .unwrap()
                .timestamp()
        };
        // 28.12.2026 ist ein Montag, der 27. ein Sonntag.
        assert!(is_peak(at(28, 6)) && is_peak(at(28, 9)) && is_peak(at(28, 1)));
        assert!(!is_peak(at(28, 10)) && !is_peak(at(28, 5)) && !is_peak(at(28, 4)));
        assert!(!is_peak(at(27, 7)));
        let usage = Usage {
            input_tokens: 1_000_000,
            output_tokens: 1_000_000,
            cache_read_tokens: 1_000_000,
            cache_write_tokens: 0,
        };
        assert!((cost_chf(usage, at(27, 7)) - 0.753 * 0.9).abs() < 1e-9);
        assert!((cost_chf(usage, at(28, 7)) - 1.506 * 0.9).abs() < 1e-9);
    }

    #[test]
    fn schluessel_bleibt_geheim() {
        let shown = format!("{:?}", DeepSeek::new("sk-geheim-geheim-geheim").unwrap());
        assert!(!shown.contains("geheim"), "{shown}");
    }
}

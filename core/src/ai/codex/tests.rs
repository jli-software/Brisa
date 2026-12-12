//! Codex without network: a local server stands in for the backend and the
//! sign-in server, `auth.json` lives in a temporary Codex home.

use std::collections::{HashMap, VecDeque};
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;
use crate::ai::{Style, TaskKind, check, prompt};

const NOW: i64 = 1_800_000_000;
const MODEL: &str = "gpt-6-luna";

/// One request as the server saw it.
#[derive(Debug, Clone)]
struct Seen {
    path: String,
    /// Header lines, names in lower case.
    headers: Vec<(String, String)>,
    body: String,
}

impl Seen {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap()
    }
}

type Answer3 = (u16, Vec<(&'static str, String)>, String);

/// Answers queued by path, in order; notes every request.
struct Server {
    base: String,
    answers: Arc<Mutex<HashMap<String, VecDeque<Answer3>>>>,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Server {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let answers: Arc<Mutex<HashMap<String, VecDeque<Answer3>>>> = Arc::default();
        let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
        let (queued, noted) = (answers.clone(), seen.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut request = Vec::new();
                let mut buf = [0u8; 4096];
                let head_end = loop {
                    if let Some(i) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                        break i + 4;
                    }
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => break request.len(),
                        Ok(n) => request.extend_from_slice(&buf[..n]),
                    }
                };
                let head = String::from_utf8_lossy(&request[..head_end]).to_string();
                let mut lines = head.lines();
                let path = lines
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/")
                    .to_string();
                let headers: Vec<(String, String)> = lines
                    .filter_map(|l| l.split_once(':'))
                    .map(|(n, v)| (n.trim().to_ascii_lowercase(), v.trim().to_string()))
                    .collect();
                let length: usize = headers
                    .iter()
                    .find(|(n, _)| n == "content-length")
                    .and_then(|(_, v)| v.parse().ok())
                    .unwrap_or(0);
                while request.len() < head_end + length {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => request.extend_from_slice(&buf[..n]),
                    }
                }
                let body = String::from_utf8_lossy(&request[head_end..]).to_string();
                noted.lock().unwrap().push(Seen {
                    path: path.clone(),
                    headers,
                    body,
                });
                let (status, extra, body) = queued
                    .lock()
                    .unwrap()
                    .get_mut(&path)
                    .and_then(VecDeque::pop_front)
                    .unwrap_or((500, Vec::new(), "keine Antwort vorbereitet".into()));
                let mut head = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n",
                    body.len()
                );
                for (name, value) in extra {
                    head.push_str(&format!("{name}: {value}\r\n"));
                }
                head.push_str("\r\n");
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body.as_bytes());
            }
        });
        Self {
            base,
            answers,
            seen,
        }
    }

    fn answer(&self, path: &str, status: u16, body: impl Into<String>) {
        self.answer_with(path, status, Vec::new(), body);
    }

    fn answer_with(
        &self,
        path: &str,
        status: u16,
        headers: Vec<(&'static str, String)>,
        body: impl Into<String>,
    ) {
        self.answers
            .lock()
            .unwrap()
            .entry(path.into())
            .or_default()
            .push_back((status, headers, body.into()));
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    fn codex(&self, home: &Path) -> Codex {
        Codex::with_urls(
            home.to_path_buf(),
            MODEL,
            &format!("{}/responses", self.base),
            &format!("{}/token", self.base),
            false,
        )
        .unwrap()
    }
}

fn b64url(bytes: &[u8]) -> String {
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..=chunk.len() {
            out.push(ABC[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

/// A JWT that runs out at `exp` (signature not checked by Brisa).
fn jwt(exp: i64, marker: &str) -> String {
    format!(
        "{}.{}.sig-{marker}",
        b64url(br#"{"alg":"RS256"}"#),
        b64url(json!({ "exp": exp, "m": marker }).to_string().as_bytes())
    )
}

/// `auth.json` as Codex writes it, with a field Brisa must keep.
fn write_auth(home: &Path, access: &str, refresh: &str) {
    let data = json!({
        "auth_mode": "chatgpt",
        "OPENAI_API_KEY": null,
        "tokens": {
            "id_token": "id-alt",
            "access_token": access,
            "refresh_token": refresh,
            "account_id": "konto-1"
        },
        "last_refresh": "2026-01-01T00:00:00Z",
        "agent_identity": { "bleibt": true }
    });
    let path = auth::auth_file(home);
    std::fs::write(&path, serde_json::to_string_pretty(&data).unwrap()).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
}

fn read_auth(home: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(auth::auth_file(home)).unwrap()).unwrap()
}

fn signed_in(access: &str) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    write_auth(home.path(), access, "refresh-1");
    home
}

fn task(kind: TaskKind, style: Style) -> Task {
    Task {
        kind,
        system: "Regeln".into(),
        user: "<article id=\"1\">…</article>".into(),
        ids: vec![1],
        translate: false,
        style,
        categories: vec!["Security".into(), "KI".into()],
    }
}

/// An event stream: one `data:` line per event, as the backend sends it.
fn sse(events: &[Value]) -> String {
    events
        .iter()
        .map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap()))
        .collect()
}

fn completed_stream(parts: &[&str]) -> String {
    let mut events: Vec<Value> = vec![json!({ "type": "response.created", "response": {} })];
    for part in parts {
        events.push(json!({ "type": "response.output_text.delta", "delta": part }));
    }
    events.push(json!({
        "type": "response.completed",
        "response": {
            "usage": {
                "input_tokens": 1500,
                "input_tokens_details": { "cached_tokens": 1000 },
                "output_tokens": 200
            }
        }
    }));
    sse(&events)
}

const OVERVIEW: &str = r#"{"articles":[{"id":1,"title_de":"Lücke in Exchange","rating":"critical","reason_de":"Betrifft dich.","topic":"vulnerability"}]}"#;

#[test]
fn anfrage_wie_codex() {
    let body = request_body(&task(TaskKind::Overview, Style::Security), MODEL);
    assert_eq!(body["model"], MODEL);
    assert_eq!(body["stream"], true);
    assert_eq!(body["store"], false);
    assert_eq!(body["tools"], json!([]));
    assert_eq!(body["reasoning"]["effort"], "low");
    assert!(body.get("instructions").is_none(), "Regeln als developer");
    assert_eq!(body["input"][0]["role"], "developer");
    assert_eq!(body["input"][0]["content"][0]["text"], "Regeln");
    assert_eq!(body["input"][1]["role"], "user");
    assert_eq!(body["input"].as_array().unwrap().len(), 2);
    let format = &body["text"]["format"];
    assert_eq!(format["type"], "json_schema");
    assert_eq!(format["strict"], true);
    assert_eq!(
        format["schema"],
        prompt::schema(
            TaskKind::Overview,
            Style::Security,
            false,
            &["Security".into(), "KI".into()]
        )
        .unwrap()
    );
    // Ping ohne Schema.
    let ping = request_body(&task(TaskKind::Ping, Style::Security), MODEL);
    assert!(ping.get("text").is_none());
}

/// Strict: every object lists all its properties as required and allows no
/// others – for every task, style and with or without reading version.
#[test]
fn schemas_sind_strict_tauglich() {
    fn check_object(v: &Value, at: &str) {
        match v {
            Value::Object(map) => {
                if map.get("type") == Some(&json!("object")) {
                    assert_eq!(map["additionalProperties"], false, "{at}");
                    let props: Vec<&String> =
                        map["properties"].as_object().unwrap().keys().collect();
                    let required: Vec<&str> = map["required"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|r| r.as_str().unwrap())
                        .collect();
                    for p in &props {
                        assert!(required.contains(&p.as_str()), "{at}: {p} nicht required");
                    }
                    assert_eq!(props.len(), required.len(), "{at}");
                }
                for (k, child) in map {
                    check_object(child, &format!("{at}.{k}"));
                }
            }
            Value::Array(items) => items.iter().for_each(|i| check_object(i, at)),
            _ => {}
        }
    }
    let categories: Vec<String> = vec!["Security".into(), "Microsoft".into(), "KI".into()];
    let mut checked = 0;
    for kind in [TaskKind::Overview, TaskKind::Reading, TaskKind::Full] {
        for style in [Style::Security, Style::News] {
            for translate in [false, true] {
                for cats in [&categories[..], &[]] {
                    let schema = prompt::schema(kind, style, translate, cats).unwrap();
                    check_object(&schema, &format!("{kind:?}/{style:?}/{translate}"));
                    checked += 1;
                }
            }
        }
    }
    assert_eq!(checked, 24);
    // Kategorie pro Artikel (Etappe 20): Pflichtfeld mit den eigenen Namen als
    // enum, nie ein leeres enum; Bedeutung 1–3 als Pflichtfeld.
    for kind in [TaskKind::Overview, TaskKind::Full] {
        let schema = prompt::schema(kind, Style::News, false, &categories).unwrap();
        let item = if kind == TaskKind::Overview {
            &schema["properties"]["articles"]["items"]
        } else {
            &schema
        };
        assert_eq!(item["properties"]["category"]["enum"], json!(categories));
        assert_eq!(item["properties"]["significance"]["enum"], json!([1, 2, 3]));
        let required = item["required"].as_array().unwrap();
        for key in ["category", "significance", "rating", "importance", "marks"] {
            assert!(required.contains(&json!(key)), "{kind:?}: {key}");
        }
        let empty = prompt::schema(kind, Style::News, false, &[]).unwrap();
        let item = if kind == TaskKind::Overview {
            &empty["properties"]["articles"]["items"]
        } else {
            &empty
        };
        assert!(item["properties"]["category"].get("enum").is_none());
    }
    // Kurztitel (Etappe 18): in beiden Arten Pflichtfeld, für Claude und Codex.
    for style in [Style::Security, Style::News] {
        let overview = prompt::schema(TaskKind::Overview, style, false, &categories).unwrap();
        let item = &overview["properties"]["articles"]["items"];
        assert_eq!(
            item["properties"]["short_de"]["type"], "string",
            "{style:?}"
        );
        assert!(
            item["required"]
                .as_array()
                .unwrap()
                .contains(&json!("short_de")),
            "{style:?}"
        );
    }
}

#[test]
fn antwort_ok_mit_verbrauch() {
    let server = Server::start();
    let home = signed_in(&jwt(NOW + 86_400 * 365 * 10, "a"));
    server.answer(
        "/responses",
        200,
        completed_stream(&[&OVERVIEW[..30], &OVERVIEW[30..]]),
    );
    let codex = server.codex(home.path());
    assert_eq!(codex.kind(), AiProvider::Codex);
    let reply = codex
        .complete(&task(TaskKind::Overview, Style::Security))
        .unwrap();
    assert_eq!(reply.answer, Answer::Text(OVERVIEW.into()));
    assert_eq!(reply.usage.input_tokens, 500);
    assert_eq!(reply.usage.cache_read_tokens, 1000);
    assert_eq!(reply.usage.output_tokens, 200);
    let overview = check::overview(OVERVIEW, &[1], Style::Security, &[]).unwrap();
    assert_eq!(overview.len(), 1);
    // Was gesendet wurde: Token, Konto, Absender; kein Token im Body.
    let seen = server.seen();
    assert_eq!(seen.len(), 1);
    let request = &seen[0];
    assert_eq!(request.path, "/responses");
    assert_eq!(
        request.header("authorization"),
        Some(format!("Bearer {}", jwt(NOW + 86_400 * 365 * 10, "a")).as_str())
    );
    assert_eq!(request.header("chatgpt-account-id"), Some("konto-1"));
    assert_eq!(request.header("originator"), Some("codex_cli_rs"));
    assert_eq!(request.json()["model"], MODEL);
    assert!(!request.body.contains("refresh-1"));
}

#[test]
fn text_nur_im_output() {
    let stream = sse(&[json!({
        "type": "response.completed",
        "response": {
            "output": [
                { "type": "reasoning", "summary": [] },
                { "type": "message", "content": [{ "type": "output_text", "text": "{\"x\":1}" }] }
            ],
            "usage": { "input_tokens": 10, "output_tokens": 2 }
        }
    })]);
    let reply = parse_response(200, None, stream.as_bytes(), MODEL, NOW).unwrap();
    assert_eq!(reply.answer, Answer::Text("{\"x\":1}".into()));
}

#[test]
fn ohne_oder_mit_falschem_json() {
    // Kein Text: ein Fehler der Antwort.
    let empty = sse(&[json!({ "type": "response.completed", "response": {} })]);
    assert!(matches!(
        parse_response(200, None, empty.as_bytes(), MODEL, NOW),
        Err(AiError::BadResponse(_))
    ));
    // Text, aber kein JSON bzw. falsches JSON: die gleiche Prüfung wie bei Claude.
    for text in [
        "Hier ist die Einstufung:",
        r#"{"artikel":[]}"#,
        r#"{"articles":[{"id":"eins"}]}"#,
    ] {
        let stream = completed_stream(&[text]);
        let reply = parse_response(200, None, stream.as_bytes(), MODEL, NOW).unwrap();
        let Answer::Text(t) = reply.answer else {
            panic!()
        };
        let checked = check::overview(&t, &[1], Style::Security, &[]);
        assert!(checked.is_err() || checked.unwrap().is_empty(), "{text}");
    }
    // Abgebrochener Strom.
    let cut = sse(&[json!({ "type": "response.output_text.delta", "delta": "{\"art" })]);
    assert!(matches!(
        parse_response(200, None, cut.as_bytes(), MODEL, NOW),
        Err(AiError::Network(_))
    ));
}

#[test]
fn unvollstaendig_und_abgelehnt() {
    let truncated = sse(&[
        json!({ "type": "response.output_text.delta", "delta": "{\"articles\":[" }),
        json!({
            "type": "response.incomplete",
            "response": { "incomplete_details": { "reason": "max_output_tokens" } }
        }),
    ]);
    assert_eq!(
        parse_response(200, None, truncated.as_bytes(), MODEL, NOW)
            .unwrap()
            .answer,
        Answer::Truncated(Some("{\"articles\":[".into()))
    );
    let filtered = sse(&[json!({
        "type": "response.incomplete",
        "response": { "incomplete_details": { "reason": "content_filter" } }
    })]);
    assert_eq!(
        parse_response(200, None, filtered.as_bytes(), MODEL, NOW)
            .unwrap()
            .answer,
        Answer::Refused(Some("content_filter".into()))
    );
    let policy = json!({ "error": { "code": "cyber_policy", "message": "flagged" } }).to_string();
    assert_eq!(
        parse_response(400, None, policy.as_bytes(), MODEL, NOW)
            .unwrap()
            .answer,
        Answer::Refused(Some("cyber_policy".into()))
    );
    let failed = sse(&[json!({
        "type": "response.failed",
        "response": { "error": { "code": "bio_policy", "message": "x" } }
    })]);
    assert_eq!(
        parse_response(200, None, failed.as_bytes(), MODEL, NOW)
            .unwrap()
            .answer,
        Answer::Refused(Some("bio_policy".into()))
    );
}

#[test]
fn abo_grenzen_und_modell() {
    let limit = json!({
        "error": { "type": "usage_limit_reached", "message": "limit", "resets_at": NOW + 3600 }
    })
    .to_string();
    assert_eq!(
        parse_response(429, None, limit.as_bytes(), MODEL, NOW).unwrap_err(),
        AiError::UsageLimit {
            resets_at: Some(NOW + 3600)
        }
    );
    let limit_in = json!({
        "error": { "type": "usage_limit_reached", "resets_in_seconds": 60 }
    })
    .to_string();
    assert_eq!(
        parse_response(429, None, limit_in.as_bytes(), MODEL, NOW).unwrap_err(),
        AiError::UsageLimit {
            resets_at: Some(NOW + 60)
        }
    );
    assert!(
        AiError::UsageLimit { resets_at: None }.is_transient(),
        "wartet statt aufzugeben"
    );
    let not_included = json!({ "error": { "type": "usage_not_included" } }).to_string();
    assert_eq!(
        parse_response(403, None, not_included.as_bytes(), MODEL, NOW).unwrap_err(),
        AiError::NotIncluded
    );
    assert_eq!(
        parse_response(429, None, not_included.as_bytes(), MODEL, NOW).unwrap_err(),
        AiError::NotIncluded
    );
    // Ein anderes 403 ist kein „nicht im Abo“.
    assert!(matches!(
        parse_response(403, None, b"{\"detail\":\"Forbidden\"}", MODEL, NOW).unwrap_err(),
        AiError::Rejected { status: 403, .. }
    ));
    let rate = parse_response(429, Some("5"), b"{}", MODEL, NOW).unwrap_err();
    assert_eq!(
        rate,
        AiError::RateLimited {
            retry_after: Some(Duration::from_secs(5))
        }
    );
    let model = json!({
        "detail": "The 'gpt-9' model is not supported when using Codex with a ChatGPT account."
    })
    .to_string();
    assert_eq!(
        parse_response(400, None, model.as_bytes(), "gpt-9", NOW).unwrap_err(),
        AiError::ModelUnsupported("gpt-9".into())
    );
    assert!(matches!(
        parse_response(503, None, b"", MODEL, NOW).unwrap_err(),
        AiError::Busy { status: 503, .. }
    ));
}

#[test]
fn abgelaufenes_token_wird_erneuert_und_zurueckgeschrieben() {
    let server = Server::start();
    let old = jwt(crate::now() - 60, "alt");
    let home = signed_in(&old);
    let fresh = jwt(crate::now() + 86_400, "neu");
    server.answer(
        "/token",
        200,
        json!({ "access_token": fresh, "refresh_token": "refresh-2", "id_token": "id-neu" })
            .to_string(),
    );
    server.answer("/responses", 200, completed_stream(&[OVERVIEW]));
    let reply = server
        .codex(home.path())
        .complete(&task(TaskKind::Overview, Style::Security))
        .unwrap();
    assert_eq!(reply.answer, Answer::Text(OVERVIEW.into()));
    let seen = server.seen();
    assert_eq!(seen.len(), 2);
    let renewal = seen[0].json();
    assert_eq!(seen[0].path, "/token");
    assert_eq!(renewal["client_id"], auth::CLIENT_ID);
    assert_eq!(renewal["grant_type"], "refresh_token");
    assert_eq!(renewal["refresh_token"], "refresh-1");
    assert_eq!(renewal["refresh_reason"], "proactive_expiry");
    assert_eq!(
        seen[1].header("authorization"),
        Some(format!("Bearer {fresh}").as_str())
    );
    // Datei: neue Tokens, alles andere wie zuvor, Rechte erhalten.
    let data = read_auth(home.path());
    assert_eq!(data["tokens"]["access_token"], fresh);
    assert_eq!(data["tokens"]["refresh_token"], "refresh-2");
    assert_eq!(data["tokens"]["id_token"], "id-neu");
    assert_eq!(data["tokens"]["account_id"], "konto-1");
    assert_eq!(data["auth_mode"], "chatgpt");
    assert_eq!(data["agent_identity"]["bleibt"], true);
    assert_ne!(data["last_refresh"], "2026-01-01T00:00:00Z");
    assert!(chrono::DateTime::parse_from_rfc3339(data["last_refresh"].as_str().unwrap()).is_ok());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(auth::auth_file(home.path()))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    // Keine Temp-Datei bleibt liegen.
    let leftovers: Vec<_> = std::fs::read_dir(home.path())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn unauthorized_erneuert_einmal() {
    let server = Server::start();
    let home = signed_in(&jwt(NOW + 86_400 * 365 * 10, "a"));
    server.answer("/responses", 401, "{\"detail\":\"Unauthorized\"}");
    server.answer(
        "/token",
        200,
        json!({ "access_token": "neu", "refresh_token": "refresh-2" }).to_string(),
    );
    server.answer("/responses", 200, completed_stream(&[OVERVIEW]));
    let reply = server
        .codex(home.path())
        .complete(&task(TaskKind::Overview, Style::Security))
        .unwrap();
    assert_eq!(reply.answer, Answer::Text(OVERVIEW.into()));
    let seen = server.seen();
    assert_eq!(
        seen.iter().map(|s| s.path.as_str()).collect::<Vec<_>>(),
        ["/responses", "/token", "/responses"]
    );
    assert_eq!(seen[1].json()["refresh_reason"], "unauthorized_recovery");
    assert_eq!(seen[2].header("authorization"), Some("Bearer neu"));
    // Bleibt es bei 401: neu anmelden, keine Schleife.
    server.answer("/responses", 401, "{}");
    server.answer(
        "/token",
        200,
        json!({ "access_token": "neuer", "refresh_token": "refresh-3" }).to_string(),
    );
    server.answer("/responses", 401, "{}");
    let err = server
        .codex(home.path())
        .complete(&task(TaskKind::Overview, Style::Security))
        .unwrap_err();
    assert_eq!(err, AiError::CodexLogin(LoginProblem::Expired));
    assert_eq!(server.seen().len(), 6);
}

#[test]
fn erneuern_abgelehnt_heisst_neu_anmelden() {
    for (status, body) in [
        (401, json!({ "error": { "code": "refresh_token_expired" } })),
        (400, json!({ "error": "invalid_grant" })),
        (400, json!({ "error": { "code": "refresh_token_reused" } })),
    ] {
        let server = Server::start();
        let home = signed_in(&jwt(crate::now() - 60, "alt"));
        server.answer("/token", status, body.to_string());
        let err = server
            .codex(home.path())
            .complete(&task(TaskKind::Overview, Style::Security))
            .unwrap_err();
        assert_eq!(err, AiError::CodexLogin(LoginProblem::Expired), "{body}");
        // Datei unverändert.
        assert_eq!(
            read_auth(home.path())["tokens"]["refresh_token"],
            "refresh-1"
        );
        assert!(!err.describe().contains("refresh-1"));
    }
    // Server überlastet: später nochmals.
    let server = Server::start();
    let home = signed_in(&jwt(crate::now() - 60, "alt"));
    server.answer("/token", 503, "");
    assert!(matches!(
        server
            .codex(home.path())
            .complete(&task(TaskKind::Overview, Style::Security))
            .unwrap_err(),
        AiError::Busy { status: 503, .. }
    ));
}

/// Codex hat inzwischen selbst erneuert: Brisa nimmt dessen Token und fragt
/// den Server nicht (das Refresh-Token gilt nur einmal).
#[test]
fn schon_erneuert_wird_uebernommen() {
    let server = Server::start();
    let old = jwt(crate::now() - 60, "alt");
    let home = signed_in(&old);
    let auth = auth::Auth::new(
        home.path().to_path_buf(),
        &format!("{}/token", server.base),
        reqwest::blocking::Client::new(),
    );
    let stale = auth::read(home.path()).unwrap().1;
    let renewed_by_codex = jwt(crate::now() + 86_400, "codex");
    write_auth(home.path(), &renewed_by_codex, "refresh-codex");
    let tokens = auth
        .renew(&stale, auth::Reason::Unauthorized, crate::now())
        .unwrap();
    assert_eq!(tokens.access, renewed_by_codex);
    assert!(server.seen().is_empty());
}

/// Die Datei ändert sich, während Brisa erneuert (z. B. `codex login`): Brisa
/// überschreibt sie nicht, nutzt seine Tokens nur für diese Anfrage.
#[test]
fn geaenderte_datei_wird_nicht_ueberschrieben() {
    let server = Server::start();
    let home = signed_in(&jwt(crate::now() - 60, "alt"));
    let path = home.path().to_path_buf();
    // Der Token-Server antwortet erst, nachdem die Datei neu geschrieben ist.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let token_url = format!("http://{}/token", listener.local_addr().unwrap());
    let changer = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 4096];
        let _ = stream.read(&mut buf);
        write_auth(&path, "von-codex-login", "refresh-login");
        let body =
            json!({ "access_token": "brisa-neu", "refresh_token": "refresh-brisa" }).to_string();
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
    });
    server.answer("/responses", 200, completed_stream(&[OVERVIEW]));
    let codex = Codex::with_urls(
        home.path().to_path_buf(),
        MODEL,
        &format!("{}/responses", server.base),
        &token_url,
        false,
    )
    .unwrap();
    codex
        .complete(&task(TaskKind::Overview, Style::Security))
        .unwrap();
    changer.join().unwrap();
    assert_eq!(
        server.seen()[0].header("authorization"),
        Some("Bearer brisa-neu")
    );
    let data = read_auth(home.path());
    assert_eq!(data["tokens"]["access_token"], "von-codex-login");
    assert_eq!(data["tokens"]["refresh_token"], "refresh-login");
}

#[cfg(unix)]
#[test]
fn schreibgeschuetzt_und_verknuepft() {
    use std::os::unix::fs::PermissionsExt as _;
    // Schreibgeschützt: Fehler ohne Pfad, Datei bleibt.
    let server = Server::start();
    let home = signed_in(&jwt(crate::now() - 60, "alt"));
    let file = auth::auth_file(home.path());
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o400)).unwrap();
    server.answer(
        "/token",
        200,
        json!({ "access_token": "neu", "refresh_token": "refresh-2" }).to_string(),
    );
    let err = server
        .codex(home.path())
        .complete(&task(TaskKind::Overview, Style::Security))
        .unwrap_err();
    let AiError::CodexLogin(LoginProblem::Unwritable(reason)) = &err else {
        panic!("{err:?}")
    };
    assert!(!reason.contains(&home.path().display().to_string()));
    assert!(!err.describe().contains("neu\""));
    assert_eq!(
        read_auth(home.path())["tokens"]["refresh_token"],
        "refresh-1"
    );

    // Symbolischer Link: das Ziel wird ersetzt, der Link bleibt.
    let server = Server::start();
    let home = tempfile::tempdir().unwrap();
    let real = tempfile::tempdir().unwrap();
    write_auth(real.path(), &jwt(crate::now() - 60, "alt"), "refresh-1");
    std::os::unix::fs::symlink(auth::auth_file(real.path()), auth::auth_file(home.path())).unwrap();
    server.answer(
        "/token",
        200,
        json!({ "access_token": "neu", "refresh_token": "refresh-2" }).to_string(),
    );
    server.answer("/responses", 200, completed_stream(&[OVERVIEW]));
    server
        .codex(home.path())
        .complete(&task(TaskKind::Overview, Style::Security))
        .unwrap();
    assert!(
        std::fs::symlink_metadata(auth::auth_file(home.path()))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        read_auth(real.path())["tokens"]["refresh_token"],
        "refresh-2"
    );
}

#[test]
fn anmeldung_fehlt_oder_kaputt() {
    let home = tempfile::tempdir().unwrap();
    assert_eq!(auth::login_state(home.path()), Err(LoginProblem::Missing));
    std::fs::write(auth::auth_file(home.path()), "{ kaputt").unwrap();
    assert_eq!(auth::login_state(home.path()), Err(LoginProblem::Broken));
    std::fs::write(
        auth::auth_file(home.path()),
        json!({ "auth_mode": "apikey", "OPENAI_API_KEY": "sk-geheim" }).to_string(),
    )
    .unwrap();
    assert_eq!(auth::login_state(home.path()), Err(LoginProblem::NoChatGpt));
    std::fs::write(
        auth::auth_file(home.path()),
        json!({ "tokens": { "access_token": "a" } }).to_string(),
    )
    .unwrap();
    assert_eq!(auth::login_state(home.path()), Err(LoginProblem::NoChatGpt));
    // Ohne Anmeldung kein Netz.
    let server = Server::start();
    std::fs::remove_file(auth::auth_file(home.path())).unwrap();
    assert_eq!(
        server
            .codex(home.path())
            .complete(&task(TaskKind::Overview, Style::Security))
            .unwrap_err(),
        AiError::CodexLogin(LoginProblem::Missing)
    );
    assert!(server.seen().is_empty());
    for problem in [
        LoginProblem::Missing,
        LoginProblem::NoChatGpt,
        LoginProblem::Broken,
        LoginProblem::Expired,
    ] {
        assert!(problem.describe().contains("codex login"), "{problem:?}");
    }
}

#[test]
fn tokens_nie_sichtbar() {
    let home = signed_in("geheimes-access-token");
    let (_, tokens) = auth::read(home.path()).unwrap();
    let shown = format!("{tokens:?}");
    assert!(!shown.contains("geheim"));
    assert!(!shown.contains("refresh-1"));
    let codex = Codex::new(home.path().to_path_buf(), MODEL).unwrap();
    assert!(!format!("{codex:?}").contains("geheim"));
    let access = crate::ai::Access::Codex {
        home: home.path().to_path_buf(),
        model: MODEL.into(),
    };
    assert!(!format!("{access:?}").contains("geheim"));
    assert!(!format!("{:?}", crate::ai::Access::Key("sk-ant-geheim".into())).contains("geheim"));
}

#[test]
fn ablauf_aus_dem_jwt() {
    assert_eq!(auth::jwt_exp(&jwt(NOW, "x")), Some(NOW));
    assert_eq!(auth::jwt_exp("kein-jwt"), None);
    let tokens = |access: String| auth::Tokens {
        access,
        refresh: "r".into(),
        account: None,
    };
    assert!(tokens(jwt(NOW + 60, "x")).expiring(NOW));
    assert!(!tokens(jwt(NOW + 3600, "x")).expiring(NOW));
    // Unlesbar: der Server entscheidet (401 erneuert).
    assert!(!tokens("undurchsichtig".into()).expiring(NOW));
}

#[test]
fn verbindungstest_zaehlt_als_abo() {
    let server = Server::start();
    let home = signed_in(&jwt(NOW + 86_400 * 365 * 10, "a"));
    server.answer("/responses", 200, completed_stream(&["ok"]));
    let dir = tempfile::tempdir().unwrap();
    let db = crate::db::Db::open(&dir.path().join("brisa.db")).unwrap();
    crate::ai::work::ping(&db, &server.codex(home.path()), NOW).unwrap();
    let codex_month = db
        .month_usage(&crate::ai::usage_month(AiProvider::Codex, NOW))
        .unwrap();
    assert_eq!(codex_month.requests, 1);
    assert_eq!(codex_month.cost_chf, 0.0);
    let claude_month = db
        .month_usage(&crate::ai::usage_month(AiProvider::Claude, NOW))
        .unwrap();
    assert_eq!(claude_month.requests, 0);
}

#[test]
fn modelle_aus_dem_cache() {
    let home = tempfile::tempdir().unwrap();
    // Ohne Datei: nur die Vorgabe (und das gewählte).
    assert_eq!(
        models(home.path(), MODEL)
            .iter()
            .map(|m| m.slug.as_str())
            .collect::<Vec<_>>(),
        [MODEL]
    );
    std::fs::write(
        home.path().join("models_cache.json"),
        json!({
            "fetched_at": "2026-12-09T00:00:00Z",
            "models": [
                { "slug": "gpt-6.2-sol", "display_name": "GPT-6.2 Sol", "visibility": "list", "priority": 1 },
                { "slug": "gpt-6-luna", "display_name": "GPT-6 Luna", "visibility": "list", "priority": 8 },
                { "slug": "intern", "visibility": "hide", "priority": 0 },
                { "slug": "böse/../pfad", "visibility": "list", "priority": 2 }
            ]
        })
        .to_string(),
    )
    .unwrap();
    let list = models(home.path(), "gpt-alt");
    assert_eq!(
        list.iter().map(|m| m.slug.as_str()).collect::<Vec<_>>(),
        ["gpt-6.2-sol", "gpt-6-luna", "gpt-alt"]
    );
    assert_eq!(list[1].name, "GPT-6 Luna");
}

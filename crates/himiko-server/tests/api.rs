//! Prueba de integración de extremo a extremo con un proveedor OpenAI-compatible simulado en local.
use himiko_server::{router, AppState};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

async fn read_request(s: &mut TcpStream) -> String {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    loop {
        let n = s.read(&mut tmp).await.unwrap();
        buf.extend_from_slice(&tmp[..n]);
        let text = String::from_utf8_lossy(&buf).to_string();
        if let Some(pos) = text.find("\r\n\r\n") {
            let len = text[..pos]
                .to_lowercase()
                .split("content-length:")
                .nth(1)
                .and_then(|r| r.lines().next()?.trim().parse::<usize>().ok())
                .unwrap_or(0);
            if buf.len() >= pos + 4 + len || n == 0 {
                return text;
            }
        }
        if n == 0 {
            return text;
        }
    }
}

async fn spawn_provider() -> String {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = l.accept().await.unwrap();
            tokio::spawn(async move {
                let req = read_request(&mut s).await;
                let authorized = req.contains("Bearer sk-test");
                let (status, ctype, body) = if !authorized {
                    (
                        "401 Unauthorized",
                        "application/json",
                        r#"{"error":"bad key"}"#.to_string(),
                    )
                } else if req.starts_with("GET /v1/models") {
                    (
                        "200 OK",
                        "application/json",
                        r#"{"data":[{"id":"mock-coder"},{"id":"mock-small"}]}"#.to_string(),
                    )
                } else if req.contains("/chat/completions")
                    && !(req.contains("\"model\":\"mock-coder\"")
                        || req.contains("\"model\":\"mock-small\""))
                {
                    (
                        "404 Not Found",
                        "application/json",
                        r#"{"error":"model not found"}"#.to_string(),
                    )
                } else if req.contains("\"stream\":true") {
                    (
                        "200 OK",
                        "text/event-stream",
                        "data: {\"choices\":[{\"delta\":{\"content\":\"Hola \"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"mundo\"}}]}\n\ndata: [DONE]\n\n".to_string(),
                    )
                } else if req.contains("elimina b.txt") && !req.contains("Objetivo del autopilot") {
                    // Propuesta que elimina un archivo (content = null).
                    let content = serde_json::json!({
                        "summary": "elimina src/b.txt",
                        "steps": ["eliminar src/b.txt"],
                        "done": false,
                        "changes": [{"path": "src/b.txt", "content": null}]
                    })
                    .to_string();
                    (
                        "200 OK",
                        "application/json",
                        serde_json::json!({"choices":[{"message":{"content": content}}]})
                            .to_string(),
                    )
                } else if req.contains("\\\"changes\\\"") {
                    // Propuesta JSON del agente para tareas de proyecto / autopilot.
                    let content = serde_json::json!({
                        "summary": "crea b.txt",
                        "steps": ["crear src/b.txt"],
                        "done": false,
                        "changes": [{"path": "src/b.txt", "content": "generado\n"}]
                    })
                    .to_string();
                    (
                        "200 OK",
                        "application/json",
                        serde_json::json!({"choices":[{"message":{"content": content}}]})
                            .to_string(),
                    )
                } else {
                    (
                        "200 OK",
                        "application/json",
                        r#"{"choices":[{"message":{"content":"respuesta completa"}}]}"#.to_string(),
                    )
                };
                let r = format!("HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = s.write_all(r.as_bytes()).await;
            });
        }
    });
    format!("http://{addr}/v1")
}

async fn spawn_free_router_provider(
    requests: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
) -> String {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = l.accept().await.unwrap();
            let requests = requests.clone();
            tokio::spawn(async move {
                let req = read_request(&mut s).await;
                let (status, ctype, body) = if !req.contains("Bearer sk-test") {
                    (
                        "401 Unauthorized",
                        "application/json",
                        r#"{"error":"bad key"}"#.to_string(),
                    )
                } else if req.starts_with("GET /v1/models") {
                    ("200 OK", "application/json", r#"{"data":[{"id":"deepseek-v4.1-flash-1214-free"},{"id":"mimo-v2.6-flash-free"}]}"#.to_string())
                } else {
                    requests.lock().unwrap().push(req.clone());
                    let first = req.contains("\"model\":\"deepseek-v4.1-flash-1214-free\"");
                    let streaming = req.contains("\"stream\":true");
                    if first && streaming {
                        (
                            "429 Too Many Requests",
                            "application/json",
                            r#"{"error":"quota exceeded"}"#.to_string(),
                        )
                    } else if streaming {
                        ("200 OK", "text/event-stream", "data: {\"choices\":[{\"delta\":{\"content\":\"respuesta del segundo\"}}]}\n\ndata: [DONE]\n\n".to_string())
                    } else {
                        (
                            "200 OK",
                            "application/json",
                            r#"{"choices":[{"message":{"content":"ok"}}]}"#.to_string(),
                        )
                    }
                };
                let r = format!("HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = s.write_all(r.as_bytes()).await;
            });
        }
    });
    format!("http://{addr}/v1")
}

struct Api {
    base: String,
    c: reqwest::Client,
}
impl Api {
    async fn req(&self, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
        let mut r = self
            .c
            .request(method.parse().unwrap(), format!("{}{path}", self.base));
        if let Some(b) = body {
            r = r
                .header("content-type", "application/json")
                .body(b.to_string());
        }
        let resp = r.send().await.unwrap();
        (resp.status().as_u16(), resp.text().await.unwrap())
    }
    async fn json(&self, method: &str, path: &str, body: Option<&str>) -> serde_json::Value {
        let (s, t) = self.req(method, path, body).await;
        assert!(s < 300, "{method} {path} -> {s}: {t}");
        serde_json::from_str(&t).unwrap()
    }
}

async fn start() -> (Api, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let st = AppState::open(dir.path()).unwrap();
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, router(st)).await.unwrap() });
    (
        Api {
            base,
            c: reqwest::Client::new(),
        },
        dir,
    )
}

async fn spawn_opencode_server(
    fail_generate: bool,
    captured: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let event_connections = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let captured = captured.clone();
            let event_connections = event_connections.clone();
            tokio::spawn(async move {
                let req = read_request(&mut socket).await;
                let safe_request = req
                    .lines()
                    .map(|line| {
                        if line.to_ascii_lowercase().starts_with("authorization:") {
                            "authorization: [redacted]"
                        } else {
                            line
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                captured.lock().unwrap().push(safe_request);
                captured.lock().unwrap().push(
                    if req.to_ascii_lowercase().contains("authorization: basic ") {
                        "basic-auth-sent"
                    } else {
                        "no-auth"
                    }
                    .to_string(),
                );
                let route = req
                    .lines()
                    .next()
                    .unwrap_or("")
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("");
                let (status, body) = match route {
                    "/api/info" => ("200 OK", r#"{"version":"test-server"}"#.to_string()),
                    "/api/model" => ("200 OK", r#"{"data":[{"id":"m1","providerID":"fixture","modelID":"local-free","name":"Local Free","capabilities":{"tools":true,"input":["text"],"output":["text"]},"cost":[{"input":0,"output":0}],"limit":{"context":32000,"output":4096}}]}"#.to_string()),
                    "/api/session" => ("200 OK", r#"{"id":"session-fixture"}"#.into()),
                    "/api/session/session-fixture/model" => ("204 No Content", String::new()),
                    "/api/event?types=session.text.delta&types=session.execution.succeeded&types=session.execution.failed&types=session.execution.interrupted&types=session.idle" => {
                        let attempt = event_connections.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        if attempt == 0 { ("200 OK", String::new()) } else { ("200 OK", "data: {\"payload\":{\"type\":\"session.text.delta\",\"properties\":{\"sessionID\":\"session-fixture\",\"delta\":\"respuesta OpenCode\"}}}\n\ndata: {\"payload\":{\"type\":\"session.execution.succeeded\",\"properties\":{\"sessionID\":\"session-fixture\"}}}\n\n".into()) }
                    },
                    "/api/session/session-fixture/message?limit=100" => ("200 OK", r#"{"data":[]}"#.into()),
                    "/api/session/session-fixture/prompt" => {
                    if fail_generate && req.contains("turno nuevo único") {
                        (
                            "503 Service Unavailable",
                            r#"{"error":"provider unavailable"}"#.into(),
                        )
                    } else {
                        ("200 OK", r#"{}"#.into())
                    }
                    }
                    "/api/session/session-fixture/message?limit=10" => {
                        if event_connections.load(std::sync::atomic::Ordering::SeqCst) < 2 {
                            ("200 OK", r#"{"data":[{"id":"assistant-fixture","type":"assistant","time":{"created":123},"content":[{"type":"text","text":""}]}]}"#.into())
                        } else {
                            ("200 OK", r#"{"data":[{"id":"assistant-fixture","type":"assistant","time":{"created":123,"completed":124},"content":[{"type":"text","text":"respuesta OpenCode"}]}]}"#.into())
                        }
                    },
                    _ => ("404 Not Found", serde_json::json!({"request":route}).to_string()),
                };
                captured.lock().unwrap().push(status.to_string());
                let response = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = socket.write_all(response.as_bytes()).await;
            });
        }
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn official_opencode_server_discovers_generates_and_auto_falls_back_with_history() {
    let captured = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let endpoint = spawn_opencode_server(true, captured.clone()).await;
    let (api, dir) = start().await;
    let disconnected = api.json("GET", "/api/opencode-local/status", None).await;
    assert!(!disconnected["connected"].as_bool().unwrap());
    api.json(
        "POST",
        "/api/opencode-local/connect",
        Some(&format!(
            r#"{{"url":"{endpoint}","password":"local-secret"}}"#
        )),
    )
    .await;
    let (model_status, model_text) = api
        .req("POST", "/api/opencode-local/models", Some("{}"))
        .await;
    assert!(
        model_status < 300,
        "{model_text}; OpenCode requests: {:?}",
        captured.lock().unwrap()
    );
    let found: serde_json::Value = serde_json::from_str(&model_text).unwrap();
    assert_eq!(found["count"], 1);
    assert_eq!(found["models"][0]["capabilities"]["tools"], true);
    assert_eq!(found["models"][0]["providerID"], "fixture");
    let models = api
        .json("GET", "/api/models?provider=opencode-local", None)
        .await;
    assert_eq!(models[0]["name"], "fixture/local-free");
    assert_eq!(models[0]["is_free"], true);
    let fallback_url = spawn_provider().await;
    api.json("POST", "/api/providers/custom", Some(&format!(r#"{{"id":"fallback","name":"Fallback","base_url":"{fallback_url}","protocol":"openai"}}"#))).await;
    api.json(
        "POST",
        "/api/keys",
        Some(r#"{"provider":"fallback","label":"test","key":"sk-test"}"#),
    )
    .await;
    api.json(
        "POST",
        "/api/models/scan",
        Some(r#"{"provider":"fallback"}"#),
    )
    .await;
    let db = database::Database::open(&dir.path().join("himiko.db").to_string_lossy()).unwrap();
    db.set_model_availability("opencode-local", "fixture/local-free", true, Some(1), None)
        .unwrap();
    db.upsert_model_meta(
        "fallback",
        "mock-coder",
        &database::ModelMeta {
            is_free: Some(true),
            price_kind: "free".into(),
            ..Default::default()
        },
    )
    .unwrap();
    db.set_model_availability("fallback", "mock-coder", true, Some(20), None)
        .unwrap();
    db.set_model_availability("opencode-local", "fixture/local-free", true, Some(1), None)
        .unwrap();
    let (_, seed) = api
        .req(
            "POST",
            "/api/chat",
            Some(
                r#"{"provider":"fallback","model":"mock-coder","message":"turno anterior único"}"#,
            ),
        )
        .await;
    assert!(seed.contains("event: done"), "{seed}");
    let convs = api.json("GET", "/api/conversations", None).await;
    let cid = convs[0]["id"].as_str().unwrap();
    let ranked = api
        .json(
            "POST",
            "/api/auto/rank",
            Some(r#"{"mode":"fast","allow_paid":false}"#),
        )
        .await;
    assert_eq!(ranked[0]["provider"], "opencode-local", "{ranked}");
    let (status, generated) = api.req("POST", "/api/chat", Some(&format!(r#"{{"provider":"auto","mode":"fast","allow_paid":false,"conversation_id":"{cid}","message":"turno nuevo único"}}"#))).await;
    assert!(
        status < 300 && generated.contains("Hola ") && generated.contains("mundo"),
        "{generated}"
    );
    let request = {
        let captured_requests = captured.lock().unwrap();
        assert!(
            captured_requests.iter().any(|r| r == "basic-auth-sent"),
            "Basic Auth debe ir en header sin conservar credencial en el log del test"
        );
        captured_requests
            .iter()
            .find(|r| {
                r.contains("POST /api/session/session-fixture/prompt")
                    && r.contains("turno nuevo único")
            })
            .unwrap()
            .clone()
    };
    assert!(
        !request.contains("local-secret"),
        "la contraseña no debe aparecer en el cuerpo HTTP"
    );
    assert!(
        request.contains("\"text\":\"turno nuevo único\""),
        "{request}"
    );
    assert!(
        captured
            .lock()
            .unwrap()
            .iter()
            .any(|r| r.contains("<|assistant|>")),
        "el historial anterior debe importarse como contexto con roles etiquetados"
    );
    db.ensure_model("opencode-local", "fixture/paid-model")
        .unwrap();
    db.upsert_model_meta(
        "opencode-local",
        "fixture/paid-model",
        &database::ModelMeta {
            is_free: Some(false),
            price_kind: "paid".into(),
            pricing_basis: Some("fixture con coste positivo".into()),
            ..Default::default()
        },
    )
    .unwrap();
    db.set_model_availability("opencode-local", "fixture/paid-model", true, Some(1), None)
        .unwrap();
    let ranked_after_paid = api
        .json(
            "POST",
            "/api/auto/rank",
            Some(r#"{"mode":"free","allow_paid":false}"#),
        )
        .await;
    assert!(
        !ranked_after_paid
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["model"] == "fixture/paid-model"),
        "AUTO no debe incluir un modelo de pago: {ranked_after_paid}"
    );
}

#[tokio::test]
async fn official_opencode_server_sends_chat_request() {
    let captured = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let endpoint = spawn_opencode_server(false, captured.clone()).await;
    // Mantener vivo el TempDir mientras el servidor de prueba conserva abierta
    // su conexión SQLite. El patrón `_` lo descartaría inmediatamente y dejaría
    // la conexión apuntando a una base cuyo archivo/directorio ya fue eliminado.
    let (api, _db_dir) = start().await;
    api.json(
        "POST",
        "/api/opencode-local/connect",
        Some(&format!(
            r#"{{"url":"{endpoint}","password":"local-secret"}}"#
        )),
    )
    .await;
    api.json("POST", "/api/opencode-local/models", Some("{}"))
        .await;
    let (_, result) = api.req("POST", "/api/chat", Some(r#"{"provider":"opencode-local","model":"fixture/local-free","message":"pregunta real de prueba"}"#)).await;
    assert!(
        result.contains("respuesta OpenCode") && result.contains("event: done"),
        "{result}; requests={:?}",
        captured.lock().unwrap()
    );
    let requests = captured.lock().unwrap();
    assert!(
        requests
            .iter()
            .any(|r| r.contains("POST /api/session/session-fixture/prompt")
                && r.contains("pregunta real de prueba")
                && r.contains("\"text\":\"pregunta real de prueba\"")),
        "OpenCode debe recibir mensaje estructurado: {requests:?}"
    );
    assert!(requests.iter().any(|r| r == "basic-auth-sent"));
    assert!(
        requests
            .iter()
            .filter(|r| r.contains("GET /api/event?types=session.text.delta"))
            .count()
            >= 2,
        "debe reconectar el stream de eventos después de una desconexión"
    );
    assert_eq!(
        requests
            .iter()
            .filter(|r| r.contains("POST /api/session/session-fixture/prompt")
                && r.contains("pregunta real de prueba"))
            .count(),
        1,
        "reconectar SSE no debe volver a enviar el prompt"
    );
}

#[tokio::test]
async fn full_provider_chat_flow() {
    let provider = spawn_provider().await;
    let (api, dir) = start().await;

    // proveedor propio + clave (cifrada) + validación real
    api.json(
        "POST",
        "/api/providers/custom",
        Some(&format!(
            r#"{{"id":"mock","name":"Mock","base_url":"{provider}","protocol":"openai"}}"#
        )),
    )
    .await;
    let bad = api
        .json(
            "POST",
            "/api/keys",
            Some(r#"{"provider":"mock","label":"mala","key":"sk-wrong"}"#),
        )
        .await;
    let bad_id = bad["id"].as_str().unwrap();
    assert_eq!(
        api.json("POST", &format!("/api/keys/{bad_id}/check"), None)
            .await["valid"],
        false
    );
    let good = api
        .json(
            "POST",
            "/api/keys",
            Some(r#"{"provider":"mock","label":"buena","key":"sk-test"}"#),
        )
        .await;
    let good_id = good["id"].as_str().unwrap();
    assert_eq!(
        api.json("POST", &format!("/api/keys/{good_id}/check"), None)
            .await["valid"],
        true
    );

    // la clave nunca se expone ni se guarda en claro
    let keys = api.req("GET", "/api/keys", None).await.1;
    assert!(!keys.contains("sk-test") && keys.contains("*******"));
    for f in ["secrets.enc.json", "himiko.db"] {
        let raw = std::fs::read(dir.path().join(f)).unwrap();
        assert!(
            !String::from_utf8_lossy(&raw).contains("sk-test"),
            "{f} contiene la clave en claro"
        );
    }

    // catálogo y comprobación de disponibilidad
    assert_eq!(
        api.json("POST", "/api/models/scan", Some(r#"{"provider":"mock"}"#))
            .await["count"],
        2
    );
    let chk = api
        .json(
            "POST",
            "/api/models/check",
            Some(r#"{"provider":"mock","model":"mock-coder"}"#),
        )
        .await;
    assert_eq!(chk["available"], true);

    // chat con streaming y persistencia
    let (s, sse) = api
        .req(
            "POST",
            "/api/chat",
            Some(r#"{"provider":"mock","model":"mock-coder","message":"hola"}"#),
        )
        .await;
    assert_eq!(s, 200);
    assert!(
        sse.contains("event: delta") && sse.contains("Hola ") && sse.contains("event: done"),
        "{sse}"
    );
    let convs = api.json("GET", "/api/conversations", None).await;
    let cid = convs[0]["id"].as_str().unwrap().to_string();
    let c = api
        .json("GET", &format!("/api/conversations/{cid}"), None)
        .await;
    assert_eq!(c["messages"].as_array().unwrap().len(), 2);
    assert_eq!(c["messages"][1]["content"], "Hola mundo");

    // AUTO AI elige entre modelos con clave activa
    let (_, sse) = api.req("POST", "/api/chat", Some(&format!(r#"{{"provider":"auto","mode":"coding","allow_paid":true,"conversation_id":"{cid}","message":"otra"}}"#))).await;
    assert!(
        sse.contains("event: model") && sse.contains("event: done"),
        "{sse}"
    );

    // Multi AI eliminado: la ruta ya no existe
    assert_eq!(
        api.req(
            "POST",
            "/api/multi",
            Some(r#"{"message":"x","targets":[]}"#)
        )
        .await
        .0,
        404
    );

    // AI Team con registro persistente y reanudación sin repetir pasos
    let t = api.json("POST", "/api/team", Some(r#"{"task":"t","agents":[{"name":"A","role":"planificar","provider":"mock","model":"mock-coder"},{"name":"B","role":"revisar","provider":"mock","model":"mock-small"}]}"#)).await;
    assert_eq!(t.as_array().unwrap().len(), 2);
    let run_id = t[0]["run_id"].as_str().unwrap();
    // Reanudar un equipo ya completado devuelve los mismos pasos sin volver a llamar al proveedor.
    let again = api
        .json(
            "POST",
            "/api/team",
            Some(&format!(
                r#"{{"task":"t","run_id":"{run_id}","agents":[{{"name":"A","role":"planificar","provider":"mock","model":"mock-coder"}},{{"name":"B","role":"revisar","provider":"mock","model":"mock-small"}}]}}"#
            )),
        )
        .await;
    assert_eq!(again.as_array().unwrap().len(), 2);
    assert_eq!(again[0]["text"], t[0]["text"]);
    let detail = api
        .json("GET", &format!("/api/team/runs/{run_id}"), None)
        .await;
    assert_eq!(detail["run"]["status"], "completed");
    assert_eq!(detail["agents"].as_array().unwrap().len(), 2);

    // AI Team: el proveedor mock apunta a 127.0.0.1 (modelo local), por lo que AUTO puede
    // usarlo sin autorización de pago; los de pago/desconocidos remotos se bloquean en la
    // prueba específica de catálogo. La ejecución guarda sus agentes y allow_paid.
    let auto = api
        .json(
            "POST",
            "/api/team",
            Some(r#"{"task":"auto","agents":[{"name":"Auto","role":"planificar","provider":"","model":""}],"allow_paid":false}"#),
        )
        .await;
    assert_eq!(auto.as_array().unwrap().len(), 1);
    assert_eq!(auto[0]["provider"], "mock");
    assert_eq!(auto[0]["model"], "mock-coder");
    let auto_run = auto[0]["run_id"].as_str().unwrap();
    let runs = api.json("GET", "/api/team/runs", None).await;
    let saved = runs
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == auto_run)
        .expect("la ejecución debe aparecer en /api/team/runs");
    assert_eq!(saved["agents"][0]["provider"], "mock");
    assert_eq!(saved["agents"][0]["model"], "mock-coder");
    assert_eq!(saved["allow_paid"], false);
    // Reanudar indicando solo el run_id (sin agentes) usa los guardados en el checkpoint.
    let resumed = api
        .json(
            "POST",
            "/api/team",
            Some(&format!(r#"{{"task":"","run_id":"{auto_run}"}}"#)),
        )
        .await;
    assert_eq!(resumed.as_array().unwrap().len(), 1);
    assert_eq!(resumed[0]["text"], auto[0]["text"]);

    // Estados globales, uso local y Centro de IA
    let agents = api.json("GET", "/api/agents", None).await;
    assert_eq!(agents["reservations"].as_array().unwrap().len(), 0);
    assert!(agents["agents"]
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a["agent_key"] == "mock/mock-coder" && a["state"] == "available"));
    let center = api.json("GET", "/api/ai-center", None).await;
    assert_eq!(center["totals"]["busy"], 0);
    assert!(
        center["totals"]["usage_local"]["requests"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert!(center["usage"]
        .as_array()
        .unwrap()
        .iter()
        .any(|u| u["basis"] == "local"));
    assert!(
        center["quota"]
            .as_array()
            .unwrap()
            .iter()
            .all(|q| q["reported"] == false),
        "el mock no informa cuotas: no se inventan"
    );
    let models = api.json("GET", "/api/models", None).await;
    assert_eq!(models[0]["price_kind"], "unknown");

    // errores: sin clave activa -> mensaje claro
    api.json("DELETE", &format!("/api/keys/{good_id}"), None)
        .await;
    api.json("DELETE", &format!("/api/keys/{bad_id}"), None)
        .await;
    let (s, body) = api
        .req(
            "POST",
            "/api/chat",
            Some(r#"{"provider":"mock","model":"mock-coder","message":"hola"}"#),
        )
        .await;
    assert_eq!(s, 200); // el error llega como evento SSE
    assert!(body.contains("event: error"), "{body}");

    api.json("DELETE", &format!("/api/conversations/{cid}"), None)
        .await;
    assert_eq!(
        api.req("GET", &format!("/api/conversations/{cid}"), None)
            .await
            .0,
        404
    );
}

#[tokio::test]
async fn project_files_agent_git_and_terminal() {
    let provider = spawn_provider().await;
    let (api, _d) = start().await;
    let p = api
        .json(
            "POST",
            "/api/projects",
            Some(r#"{"name":"demo","language":"rust"}"#),
        )
        .await;
    let id = p["id"].as_str().unwrap();

    api.json(
        "PUT",
        &format!("/api/projects/{id}/file?path=src/a.txt"),
        Some(r#"{"content":"uno\n"}"#),
    )
    .await;
    assert_eq!(
        api.json(
            "GET",
            &format!("/api/projects/{id}/file?path=src/a.txt"),
            None
        )
        .await["content"],
        "uno\n"
    );
    // el sandbox rechaza salir de la raíz
    assert_eq!(
        api.req(
            "GET",
            &format!("/api/projects/{id}/file?path=../../etc/passwd"),
            None
        )
        .await
        .0,
        403
    );
    let found = api
        .json(
            "GET",
            &format!("/api/projects/{id}/search?q=uno&content=true"),
            None,
        )
        .await;
    assert_eq!(found.as_array().unwrap().len(), 1);

    // agente: sin consentimiento no se envía nada; sin aprobación no se aplica
    let (s, _) = api.req("POST", &format!("/api/projects/{id}/agent/propose"), Some(r#"{"provider":"mock","model":"m","instruction":"x","share_files":["src/a.txt"],"consent":false}"#)).await;
    assert_eq!(s, 403);
    let changes =
        r#"[{"path":"src/a.txt","content":"dos\n"},{"path":"src/b.txt","content":"nuevo\n"}]"#;
    let (s, _) = api
        .req(
            "POST",
            &format!("/api/projects/{id}/agent/apply"),
            Some(&format!(r#"{{"changes":{changes},"approved":false}}"#)),
        )
        .await;
    assert_eq!(s, 403);
    let ap = api
        .json(
            "POST",
            &format!("/api/projects/{id}/agent/apply"),
            Some(&format!(r#"{{"changes":{changes},"approved":true}}"#)),
        )
        .await;
    assert_eq!(
        api.json(
            "GET",
            &format!("/api/projects/{id}/file?path=src/a.txt"),
            None
        )
        .await["content"],
        "dos\n"
    );
    api.json(
        "POST",
        &format!("/api/projects/{id}/agent/undo"),
        Some(&format!(
            r#"{{"changes":{changes},"restore_id":"{}"}}"#,
            ap["restore_id"].as_str().unwrap()
        )),
    )
    .await;
    assert_eq!(
        api.json(
            "GET",
            &format!("/api/projects/{id}/file?path=src/a.txt"),
            None
        )
        .await["content"],
        "uno\n"
    );
    assert_eq!(
        api.req(
            "GET",
            &format!("/api/projects/{id}/file?path=src/b.txt"),
            None
        )
        .await
        .0,
        404
    );
    let _ = provider;

    // git local
    assert_eq!(
        api.json("GET", &format!("/api/projects/{id}/git"), None)
            .await["initialized"],
        false
    );
    api.json("POST", &format!("/api/projects/{id}/git/init"), None)
        .await;
    api.json(
        "POST",
        &format!("/api/projects/{id}/git/commit"),
        Some(r#"{"message":"inicial"}"#),
    )
    .await;
    let g = api
        .json("GET", &format!("/api/projects/{id}/git"), None)
        .await;
    assert_eq!(g["log"][0]["message"].as_str().unwrap().trim(), "inicial");

    // terminal controlada
    let t = api
        .json(
            "POST",
            &format!("/api/projects/{id}/terminal"),
            Some(r#"{"command":"echo hola"}"#),
        )
        .await;
    assert_eq!(t["stdout"].as_str().unwrap().trim(), "hola");
    // ls y cat son internos: funcionan igual en Windows, Linux y Android
    let t = api
        .json(
            "POST",
            &format!("/api/projects/{id}/terminal"),
            Some(r#"{"command":"cat src/a.txt"}"#),
        )
        .await;
    assert_eq!(t["stdout"].as_str().unwrap(), "uno\n");
    let t = api
        .json(
            "POST",
            &format!("/api/projects/{id}/terminal"),
            Some(r#"{"command":"ls src"}"#),
        )
        .await;
    assert!(t["stdout"].as_str().unwrap().contains("a.txt"));
    for bad in [
        r#"{"command":"cat ../x"}"#,
        r#"{"command":"cat C:\\Windows\\win.ini"}"#,
        r#"{"command":"ls ..\\.."}"#,
    ] {
        assert_eq!(
            api.req("POST", &format!("/api/projects/{id}/terminal"), Some(bad))
                .await
                .0,
            403,
            "{bad}"
        );
    }
    // una herramienta que falta no es un "404" de la ruta: es una petición inválida con mensaje claro
    assert_eq!(
        api.req(
            "POST",
            &format!("/api/projects/{id}/terminal"),
            Some(r#"{"command":"./gradlew --version"}"#)
        )
        .await
        .0,
        400
    );
    assert_eq!(
        api.req(
            "POST",
            &format!("/api/projects/{id}/terminal"),
            Some(r#"{"command":"rm -rf /"}"#)
        )
        .await
        .0,
        403
    );
    assert_eq!(
        api.req(
            "POST",
            &format!("/api/projects/{id}/terminal"),
            Some(r#"{"command":"echo a; echo b"}"#)
        )
        .await
        .0,
        403
    );

    // workflow de APK
    let w = api
        .json(
            "POST",
            &format!("/api/projects/{id}/apk/workflow"),
            Some(r#"{"release":false,"run_tests":true,"rust_android":false}"#),
        )
        .await;
    assert!(w["yaml"].as_str().unwrap().contains("assembleDebug"));
    api.json("DELETE", &format!("/api/projects/{id}"), None)
        .await;
}

#[tokio::test]
async fn project_tasks_autopilot_checkpoints_and_tests() {
    let provider = spawn_provider().await;
    let (api, _d) = start().await;
    api.json(
        "POST",
        "/api/providers/custom",
        Some(&format!(
            r#"{{"id":"mock","name":"Mock","base_url":"{provider}","protocol":"openai"}}"#
        )),
    )
    .await;
    api.json(
        "POST",
        "/api/keys",
        Some(r#"{"provider":"mock","label":"principal","key":"sk-test"}"#),
    )
    .await;
    let p = api
        .json(
            "POST",
            "/api/projects",
            Some(r#"{"name":"demo","language":"rust"}"#),
        )
        .await;
    let id = p["id"].as_str().unwrap();
    api.json(
        "PUT",
        &format!("/api/projects/{id}/file?path=src/a.txt"),
        Some(r#"{"content":"uno\n"}"#),
    )
    .await;

    // El agente propone cambios sin aplicarlos
    let created = api
        .json(
            "POST",
            &format!("/api/projects/{id}/tasks"),
            Some(r#"{"instruction":"crea b.txt","provider":"mock","model":"mock-coder","share_files":["src/a.txt"],"consent":true}"#),
        )
        .await;
    let tid = created["task"]["id"].as_str().unwrap();
    assert_eq!(created["task"]["status"], "proposed");
    assert!(created["diff"].as_str().unwrap().contains("b.txt"));
    assert_eq!(
        api.req(
            "GET",
            &format!("/api/projects/{id}/file?path=src/b.txt"),
            None
        )
        .await
        .0,
        404,
        "proponer no debe escribir archivos"
    );
    // Aplicar con aprobación explícita crea archivo y checkpoint; no se puede aplicar dos veces
    let applied = api
        .json(
            "POST",
            &format!("/api/projects/{id}/tasks/{tid}/apply"),
            Some(r#"{"approved":true,"run_tests":false}"#),
        )
        .await;
    assert_eq!(applied["task"]["status"], "applied");
    assert_eq!(
        api.json(
            "GET",
            &format!("/api/projects/{id}/file?path=src/b.txt"),
            None
        )
        .await["content"],
        "generado\n"
    );
    assert_eq!(
        api.req(
            "POST",
            &format!("/api/projects/{id}/tasks/{tid}/apply"),
            Some(r#"{"approved":true}"#)
        )
        .await
        .0,
        409
    );
    assert_eq!(
        api.req(
            "POST",
            &format!("/api/projects/{id}/tasks/{tid}/reject"),
            Some("{}")
        )
        .await
        .0,
        409
    );

    // Rechazar una propuesta pendiente no toca archivos.
    let to_reject = api
        .json(
            "POST",
            &format!("/api/projects/{id}/tasks"),
            Some(r#"{"instruction":"crea b.txt","provider":"mock","model":"mock-coder","consent":true}"#),
        )
        .await;
    let rtid = to_reject["task"]["id"].as_str().unwrap();
    let rejected = api
        .json(
            "POST",
            &format!("/api/projects/{id}/tasks/{rtid}/reject"),
            Some(r#"{"reason":"Rechazada por el usuario"}"#),
        )
        .await;
    assert_eq!(rejected["status"], "rejected");
    assert_eq!(
        api.json(
            "GET",
            &format!("/api/projects/{id}/file?path=src/b.txt"),
            None
        )
        .await["content"],
        "generado\n",
        "rechazar no debe modificar archivos"
    );

    // Una propuesta que elimina archivos exige allow_delete=true de forma explícita.
    let del_task = api
        .json(
            "POST",
            &format!("/api/projects/{id}/tasks"),
            Some(r#"{"instruction":"elimina b.txt","provider":"mock","model":"mock-coder","consent":true}"#),
        )
        .await;
    let dtid = del_task["task"]["id"].as_str().unwrap();
    assert!(del_task["task"]["changes_json"]
        .as_str()
        .unwrap()
        .contains("\"content\":null"));
    let (s, body) = api
        .req(
            "POST",
            &format!("/api/projects/{id}/tasks/{dtid}/apply"),
            Some(r#"{"approved":true,"run_tests":false}"#),
        )
        .await;
    assert_eq!(s, 403, "sin allow_delete no se puede eliminar: {body}");
    assert_eq!(
        api.req(
            "GET",
            &format!("/api/projects/{id}/file?path=src/b.txt"),
            None
        )
        .await
        .0,
        200,
        "el archivo debe seguir existiendo tras el rechazo de seguridad"
    );
    let del_applied = api
        .json(
            "POST",
            &format!("/api/projects/{id}/tasks/{dtid}/apply"),
            Some(r#"{"approved":true,"allow_delete":true,"run_tests":false}"#),
        )
        .await;
    assert_eq!(del_applied["task"]["status"], "applied");
    assert_eq!(
        api.req(
            "GET",
            &format!("/api/projects/{id}/file?path=src/b.txt"),
            None
        )
        .await
        .0,
        404,
        "con allow_delete=true el archivo se elimina"
    );

    // Pruebas: comando permitido real
    let tests = api
        .json(
            "POST",
            &format!("/api/projects/{id}/tests"),
            Some(r#"{"command":"echo ok"}"#),
        )
        .await;
    assert_eq!(tests["ran"], true);
    assert_eq!(tests["ok"], true);
    assert_eq!(tests["stdout"].as_str().unwrap().trim(), "ok");

    // Checkpoints: crear, modificar, restaurar incluyendo borrar archivos nuevos
    let cp = api
        .json(
            "POST",
            &format!("/api/projects/{id}/checkpoints"),
            Some(r#"{"label":"manual"}"#),
        )
        .await;
    let cpid = cp["id"].as_str().unwrap();
    api.json(
        "PUT",
        &format!("/api/projects/{id}/file?path=src/a.txt"),
        Some(r#"{"content":"dos\n"}"#),
    )
    .await;
    api.json(
        "PUT",
        &format!("/api/projects/{id}/file?path=src/c.txt"),
        Some(r#"{"content":"nuevo\n"}"#),
    )
    .await;
    let rr = api
        .json(
            "POST",
            &format!("/api/projects/{id}/checkpoints/{cpid}/restore"),
            Some("{}"),
        )
        .await;
    assert!(rr["safety_checkpoint"]["id"].as_str().is_some());
    assert_eq!(
        api.json(
            "GET",
            &format!("/api/projects/{id}/file?path=src/a.txt"),
            None
        )
        .await["content"],
        "uno\n"
    );
    assert_eq!(
        api.req(
            "GET",
            &format!("/api/projects/{id}/file?path=src/c.txt"),
            None
        )
        .await
        .0,
        404
    );

    // Autopilot: genera y (con auto_apply) aplica sin aprobación manual
    api.json(
        "POST",
        &format!("/api/projects/{id}/autopilot"),
        Some(r#"{"goal":"crea b.txt"}"#),
    )
    .await;
    let step = api
        .json(
            "POST",
            &format!("/api/projects/{id}/autopilot/continue"),
            Some(r#"{"consent":true,"auto_apply":true,"run_tests":false,"provider":"mock","model":"mock-coder"}"#),
        )
        .await;
    assert_eq!(step["applied"], true);
    assert_eq!(step["autopilot"]["status"], "active");
    assert_eq!(step["autopilot"]["cursor"], 1);
    assert_eq!(step["task"]["status"], "applied");
    let ap = api
        .json("GET", &format!("/api/projects/{id}/autopilot"), None)
        .await;
    assert_eq!(ap["autopilot"]["cursor"], 1);
    assert!(ap["tasks"].as_array().unwrap().len() >= 2);
}

#[tokio::test]
async fn model_catalog_add_scan_auto_select_and_restart() {
    let provider = spawn_provider().await;
    let (api, dir) = start().await;
    api.json(
        "POST",
        "/api/providers/custom",
        Some(&format!(
            r#"{{"id":"mock","name":"Mock","base_url":"{}","protocol":"openai"}}"#,
            provider
        )),
    )
    .await;
    api.json(
        "POST",
        "/api/keys",
        Some(r#"{"provider":"mock","label":"principal","key":"sk-test"}"#),
    )
    .await;
    assert!(api
        .json("GET", "/api/models", None)
        .await
        .as_array()
        .unwrap()
        .is_empty());

    let discovered = api.json("POST", "/api/models/discover", Some("{}")).await;
    assert!(discovered["models"].as_u64().unwrap() >= 2);
    let models = api.json("GET", "/api/models", None).await;
    let coder = models
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["provider"] == "mock" && m["name"] == "mock-coder")
        .expect("el escaneo debe guardar mock-coder");
    assert_eq!(coder["available"], serde_json::Value::Null);
    assert_eq!(coder["selectable"], true);
    assert_eq!(coder["usable"], false);
    assert_eq!(coder["access_kind"], "local");
    assert_eq!(coder["local"], true);

    let added = api
        .json(
            "POST",
            "/api/models/add",
            Some(r#"{"provider":"mock","model":"mock-coder"}"#),
        )
        .await;
    assert_eq!(added["verified"], true);
    assert_eq!(added["available"], true);
    assert!(added["latency_ms"].is_number());
    let models = api.json("GET", "/api/models", None).await;
    let coder = models
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["provider"] == "mock" && m["name"] == "mock-coder")
        .unwrap();
    assert_eq!(coder["available"], true);
    assert_eq!(coder["usable"], true);
    assert!(coder["last_checked_at"].is_string());
    assert_eq!(coder["last_error"], serde_json::Value::Null);

    let (status, body) = api
        .req(
            "POST",
            "/api/models/add",
            Some(r#"{"provider":"mock","model":"missing-model"}"#),
        )
        .await;
    assert!(status >= 400);
    assert!(body.contains("missing-model") || body.to_lowercase().contains("404"));
    let models = api.json("GET", "/api/models", None).await;
    let missing = models
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["provider"] == "mock" && m["name"] == "missing-model")
        .expect("el modelo fallido debe quedar registrado con motivo");
    assert_eq!(missing["available"], false);
    assert_eq!(missing["selectable"], false);
    assert!(!missing["last_error"].as_str().unwrap().is_empty());
    assert!(missing["last_checked_at"].is_string());

    let selected = api
        .json(
            "POST",
            "/api/auto/select",
            Some(r#"{"mode":"coding","allow_paid":false}"#),
        )
        .await;
    assert_eq!(selected["selected"]["provider"], "mock");
    assert_eq!(selected["selected"]["model"], "mock-coder");
    assert_eq!(selected["tested"], true);
    let saved = api.json("GET", "/api/auto/selected", None).await;
    assert_eq!(saved["selected"]["provider"], "mock");
    assert_eq!(saved["selected"]["model"], "mock-coder");

    let (_, sse) = api
        .req(
            "POST",
            "/api/chat",
            Some(r#"{"provider":"auto","model":"auto","mode":"auto","message":"hola"}"#),
        )
        .await;
    assert!(sse.contains("event: model"));
    assert!(sse.contains("event: done"));

    // Reabrir sobre el mismo directorio conserva catálogo, motivos y selección.
    let st2 = AppState::open(dir.path()).unwrap();
    let l2 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr2 = l2.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(l2, router(st2)).await.unwrap();
    });
    let api2 = Api {
        base: format!("http://{addr2}"),
        c: reqwest::Client::new(),
    };
    let reopened = api2.json("GET", "/api/models", None).await;
    let ms = reopened.as_array().unwrap();
    assert!(ms
        .iter()
        .any(|m| m["name"] == "mock-coder" && m["available"] == true));
    assert!(ms
        .iter()
        .any(|m| m["name"] == "missing-model" && m["available"] == false));
    let saved2 = api2.json("GET", "/api/auto/selected", None).await;
    assert_eq!(saved2["selected"]["provider"], "mock");
    assert_eq!(saved2["selected"]["model"], "mock-coder");
}

#[tokio::test]
async fn paid_and_unknown_models_require_authorization_and_labels_are_honest() {
    use database::ModelMeta;
    let dir = tempfile::tempdir().unwrap();
    let st = AppState::open(dir.path()).unwrap();
    {
        let db = st.db.lock().unwrap();
        db.ensure_provider("openai", "OpenAI", "https://api.openai.com/v1")
            .unwrap();
        db.add_key("openai", "principal", "ref").unwrap();
        db.upsert_model_meta(
            "openai",
            "paid-x",
            &ModelMeta {
                is_free: Some(false),
                price_kind: "paid".into(),
                pricing_basis: Some("catálogo: pago".into()),
                ..Default::default()
            },
        )
        .unwrap();
        db.set_model_availability("openai", "paid-x", true, Some(2), None)
            .unwrap();
        db.upsert_model_meta(
            "openai",
            "free-x",
            &ModelMeta {
                is_free: Some(true),
                price_kind: "free".into(),
                ..Default::default()
            },
        )
        .unwrap();
        db.set_model_availability("openai", "free-x", false, None, Some("falló antes"))
            .unwrap();
        db.upsert_model_meta("openai", "unknown-x", &ModelMeta::default())
            .unwrap();
        db.set_model_availability("openai", "unknown-x", true, Some(3), None)
            .unwrap();
        db.upsert_model_meta(
            "openai",
            "trial-x",
            &ModelMeta {
                is_free: Some(true),
                price_kind: "free_trial".into(),
                ..Default::default()
            },
        )
        .unwrap();
        db.set_model_availability("openai", "trial-x", false, None, Some("no probado"))
            .unwrap();
        db.ensure_provider("ollama", "Ollama (local)", "http://localhost:11434/v1")
            .unwrap();
        db.upsert_model_meta("ollama", "llama3", &ModelMeta::default())
            .unwrap();
        db.set_model_availability("ollama", "llama3", false, None, Some("no iniciado"))
            .unwrap();
    }
    let app = router(st);
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    let api = Api {
        base: format!("http://{addr}"),
        c: reqwest::Client::new(),
    };
    let models = api.json("GET", "/api/models", None).await;
    let ms = models.as_array().unwrap();
    let find = |name: &str| ms.iter().find(|m| m["name"] == name).unwrap();
    assert_eq!(find("paid-x")["access_kind"], "paid");
    assert_eq!(find("paid-x")["price_kind"], "paid");
    assert_eq!(find("paid-x")["is_free"], false);
    assert_eq!(find("free-x")["access_kind"], "free");
    assert_eq!(find("free-x")["available"], false);
    assert_eq!(find("free-x")["last_error"], "falló antes");
    assert!(find("free-x")["last_checked_at"].is_string());
    assert_eq!(find("trial-x")["access_kind"], "free_trial");
    assert_eq!(find("unknown-x")["access_kind"], "unknown");
    assert_eq!(find("llama3")["access_kind"], "local");
    assert_eq!(find("llama3")["local"], true);
    assert_eq!(find("llama3")["selectable"], false);

    let (status, body) = api
        .req(
            "POST",
            "/api/auto/select",
            Some(r#"{"mode":"auto","allow_paid":false}"#),
        )
        .await;
    assert_eq!(status, 400);
    assert!(body.contains("pago"), "respuesta: {body}");
    assert!(body.contains("desconocido"), "respuesta: {body}");

    let (status, body) = api
        .req(
            "POST",
            "/api/auto/select",
            Some(r#"{"mode":"free","allow_paid":true}"#),
        )
        .await;
    assert_eq!(status, 400);
    assert!(body.contains("FREE ONLY"));
    assert!(body.contains("gratuit"));
}

#[tokio::test]
async fn free_router_falls_back_after_first_model_429_and_preserves_history() {
    use database::ModelMeta;
    let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let endpoint = spawn_free_router_provider(requests.clone()).await;
    let dir = tempfile::tempdir().unwrap();
    let st = AppState::open(dir.path()).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router(st)).await.unwrap() });
    let api = Api {
        base: format!("http://{addr}"),
        c: reqwest::Client::new(),
    };
    api.json(
        "POST",
        "/api/providers/custom",
        Some(&format!(
            r#"{{"id":"opencode","name":"OpenCode","base_url":"{endpoint}","protocol":"openai"}}"#
        )),
    )
    .await;
    api.json(
        "POST",
        "/api/keys",
        Some(r#"{"provider":"opencode","label":"test","key":"sk-test"}"#),
    )
    .await;
    api.json(
        "POST",
        "/api/models/scan",
        Some(r#"{"provider":"opencode"}"#),
    )
    .await;
    let db = database::Database::open(&dir.path().join("himiko.db").to_string_lossy()).unwrap();
    for name in ["deepseek-v4.1-flash-1214-free", "mimo-v2.6-flash-free"] {
        db.upsert_model_meta(
            "opencode",
            name,
            &ModelMeta {
                is_free: Some(true),
                price_kind: "free".into(),
                pricing_basis: Some("fixture explícito del test".into()),
                ..Default::default()
            },
        )
        .unwrap();
        db.set_model_availability("opencode", name, true, Some(1), None)
            .unwrap();
    }

    let (_, first) = api.req("POST", "/api/chat", Some(r#"{"provider":"opencode","model":"mimo-v2.6-flash-free","message":"contexto previo único"}"#)).await;
    assert!(first.contains("event: done"), "{first}");
    let convs = api.json("GET", "/api/conversations", None).await;
    let cid = convs[0]["id"].as_str().unwrap();
    let (_, result) = api.req("POST", "/api/chat", Some(&format!(r#"{{"provider":"auto","mode":"free","allow_paid":false,"conversation_id":"{cid}","message":"mensaje nuevo único"}}"#))).await;
    assert!(
        result.contains("event: switch") && result.contains("429"),
        "{result}"
    );
    assert!(
        result.contains("mimo-v2.6-flash-free") && result.contains("respuesta del segundo"),
        "{result}"
    );
    let sent = requests.lock().unwrap();
    let second = sent
        .iter()
        .find(|r| {
            r.contains("\"stream\":true")
                && r.contains("\"model\":\"mimo-v2.6-flash-free\"")
                && r.contains("mensaje nuevo único")
        })
        .expect("el segundo modelo debe recibir el chat que activó el fallback");
    assert!(
        second.contains("contexto previo único"),
        "faltó contexto previo: {second}"
    );
    assert!(
        second.contains("mensaje nuevo único"),
        "faltó mensaje nuevo: {second}"
    );
    assert!(!second.contains("\"model\":\"deepseek-v4.1-flash-1214-free\""));
}

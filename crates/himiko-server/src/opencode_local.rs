//! Conexión al servidor local oficial de OpenCode (API V2, no Console inference).
use super::{ApiResult, St};
use axum::{extract::State, Json};
use futures_util::StreamExt;
use himiko_core::HimikoError;
use serde::Deserialize;
use serde_json::{json, Value};

pub const PROVIDER_ID: &str = "opencode-local";
const URL_KEY: &str = "opencode_local_url";
const PASSWORD_REF: &str = "integration:opencode-local:password";
const SESSION_PREFIX: &str = "opencode_session:";
const DEFAULT_URL: &str = "http://127.0.0.1:28894";

fn is_loopback_server_url(raw: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(raw) else {
        return false;
    };
    let loopback_host = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
    url.scheme() == "http"
        && loopback_host
        && url.username().is_empty()
        && url.password().is_none()
        && (url.path().is_empty() || url.path() == "/")
        && url.query().is_none()
        && url.fragment().is_none()
}

fn imported_context(history: &[ai_providers::ChatMessage]) -> String {
    history
        .iter()
        .map(|m| format!("<|{}|>\n{}", m.role, m.content))
        .collect::<Vec<_>>()
        .join("\n\n")
}

pub fn base_url(st: &St) -> himiko_core::Result<String> {
    Ok(st
        .db
        .lock()
        .unwrap()
        .get_setting(URL_KEY)?
        .unwrap_or_else(|| DEFAULT_URL.into()))
}

fn auth(st: &St) -> himiko_core::Result<Option<String>> {
    st.secrets.get(PASSWORD_REF)
}

fn client(st: &St, url: &str) -> reqwest::RequestBuilder {
    let req = st
        .http
        .get(format!("{}/api/info", url.trim_end_matches('/')));
    match auth(st).ok().flatten() {
        Some(password) if !password.is_empty() => req.basic_auth("opencode", Some(password)),
        _ => req,
    }
}

#[derive(Deserialize)]
pub struct ConnectBody {
    url: String,
    password: Option<String>,
}

pub async fn connect(State(st): State<St>, Json(body): Json<ConnectBody>) -> ApiResult {
    let url = body.url.trim().trim_end_matches('/');
    if !is_loopback_server_url(url) {
        return Err(super::bad(
            "OpenCode local debe usar una dirección loopback HTTP (127.0.0.1, localhost o ::1).",
        ));
    }
    if let Some(password) = body.password.as_deref().filter(|p| !p.is_empty()) {
        st.secrets.put(PASSWORD_REF, password)?;
    }
    st.db.lock().unwrap().set_setting(URL_KEY, url)?;
    let response = client(&st, url)
        .send()
        .await
        .map_err(|e| HimikoError::Network(e.to_string()))?;
    if response.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Err(HimikoError::Security(
            "OpenCode local rechazó la contraseña (HTTP 401).".into(),
        )
        .into());
    }
    if !response.status().is_success() {
        return Err(HimikoError::Http {
            status: response.status().as_u16(),
            body: "falló GET /api/info".into(),
        }
        .into());
    }
    let server = response
        .text()
        .await
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or(Value::Null);
    Ok(Json(json!({"connected":true,"url":url,"server":server})))
}

pub async fn status(State(st): State<St>) -> ApiResult {
    let url = base_url(&st)?;
    let installed = opencode_installed();
    let response = client(&st, &url).send().await;
    let (connected, error, server) = match response {
        Ok(r) if r.status().is_success() => (
            true,
            None,
            r.text()
                .await
                .ok()
                .and_then(|s| serde_json::from_str::<Value>(&s).ok()),
        ),
        Ok(r) if r.status() == reqwest::StatusCode::UNAUTHORIZED => (
            false,
            Some("OpenCode pide contraseña o la contraseña guardada es incorrecta (HTTP 401)."),
            None,
        ),
        Ok(_r) => (
            false,
            Some("OpenCode respondió con error al consultar /api/info."),
            None,
        ),
        Err(_) => (
            false,
            Some("No hay un servidor OpenCode respondiendo en la dirección configurada."),
            None,
        ),
    };
    Ok(Json(json!({
        "installed": installed,
        "connected": connected,
        "url": url,
        "error": error,
        "server": server,
        "android_device": cfg!(target_os = "android"),
        "connectivity_note": if cfg!(target_os = "android") {
            "En Android, 127.0.0.1 apunta al teléfono. Solo conectará con OpenCode si el servidor se ejecuta en el mismo dispositivo; el OpenCode de un PC no es accesible por esa dirección."
        } else {
            "127.0.0.1 apunta a este equipo."
        }
    })))
}

fn opencode_installed() -> bool {
    #[cfg(windows)]
    let result = std::process::Command::new("where.exe")
        .arg("opencode")
        .output();
    #[cfg(not(windows))]
    let result = std::process::Command::new("sh")
        .args(["-lc", "command -v opencode"])
        .output();
    result.is_ok_and(|r| r.status.success())
}

pub async fn models(State(st): State<St>) -> ApiResult {
    let url = base_url(&st)?;
    let req = st
        .http
        .get(format!("{}/api/model", url.trim_end_matches('/')));
    let req = match auth(&st)? {
        Some(p) if !p.is_empty() => req.basic_auth("opencode", Some(p)),
        _ => req,
    };
    let response = req
        .send()
        .await
        .map_err(|_| super::bad("No hay un servidor OpenCode local respondiendo."))?;
    if response.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Err(super::bad("OpenCode rechazó la autenticación (HTTP 401)."));
    }
    let status = response.status();
    if !status.is_success() {
        return Err(super::bad(&format!(
            "No se pudieron obtener modelos de OpenCode (HTTP {status})."
        )));
    }
    let body = response
        .text()
        .await
        .map_err(|_| super::bad("No se pudo leer la respuesta de /api/model."))?;
    let value: Value = serde_json::from_str(&body)
        .map_err(|_| super::bad("La respuesta de /api/model no era JSON válido."))?;
    let data = value
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let db = st.db.lock().unwrap();
    db.ensure_provider(PROVIDER_ID, "OpenCode local", &url)?;
    for model in &data {
        if let (Some(provider), Some(id)) = (
            model.get("providerID").and_then(Value::as_str),
            model.get("modelID").and_then(Value::as_str),
        ) {
            let name = format!("{provider}/{id}");
            db.ensure_model(PROVIDER_ID, &name)?;
            let context = model.pointer("/limit/context").and_then(Value::as_u64);
            let costs = model.get("cost").and_then(Value::as_array);
            let prices: Vec<f64> = costs
                .into_iter()
                .flatten()
                .flat_map(|tier| [tier.pointer("/input"), tier.pointer("/output")])
                .flatten()
                .filter_map(Value::as_f64)
                .collect();
            let (is_free, price_kind, basis) = if !prices.is_empty()
                && prices.iter().all(|p| *p == 0.0)
            {
                (Some(true), "free", Some("OpenCode local API /api/model: todas las tarifas input/output publicadas son cero".into()))
            } else if prices.iter().any(|p| *p > 0.0) {
                (Some(false), "paid", Some("OpenCode local API /api/model: el catálogo publica una tarifa input/output mayor que cero".into()))
            } else {
                (None, "unknown", None)
            };
            let meta = database::ModelMeta {
                is_free,
                context_length: context,
                price_kind: price_kind.into(),
                pricing_basis: basis,
                limits_note: None,
                requires_subscription: false,
                source: Some("API del servidor local de OpenCode".into()),
            };
            db.upsert_model_meta(PROVIDER_ID, &name, &meta)?;
        }
    }
    Ok(Json(json!({"count":data.len(),"models":data})))
}

pub async fn generate(
    st: &St,
    model: &str,
    conversation_id: &str,
    history: &[ai_providers::ChatMessage],
    cancel: &tokio_util::sync::CancellationToken,
    mut on_delta: impl FnMut(&str) -> bool,
) -> himiko_core::Result<String> {
    let url = base_url(st)?;
    let (provider, id) = model.split_once('/').ok_or_else(|| {
        HimikoError::Invalid("modelo OpenCode debe ser providerID/modelID".into())
    })?;
    let key = format!("{SESSION_PREFIX}{conversation_id}");
    let session_id = st.db.lock().unwrap().get_setting(&key)?;
    let had_session = session_id.is_some();
    let session_id = match session_id {
        Some(id) => id,
        None => {
            let response = request(
                st,
                st.http
                    .post(format!("{}/api/session", url.trim_end_matches('/')))
                    .header("content-type", "application/json")
                    .body(json!({"title":"HIMIKO IA"}).to_string()),
            )
            .send()
            .await
            .map_err(|e| HimikoError::Network(format!("OpenCode local: {e}")))?;
            let value = checked_json(response, "crear sesión local").await?;
            let id = value
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    HimikoError::NotFound("OpenCode no devolvió el ID de sesión".into())
                })?
                .to_owned();
            st.db.lock().unwrap().set_setting(&key, &id)?;
            id
        }
    };
    let req = st
        .http
        .post(format!(
            "{}/api/session/{}/model",
            url.trim_end_matches('/'),
            session_id
        ))
        .header("content-type", "application/json")
        .body(json!({"model":{"providerID":provider,"id":id}}).to_string());
    checked_empty(
        request(st, req)
            .send()
            .await
            .map_err(|e| HimikoError::Network(e.to_string()))?,
        "seleccionar modelo",
    )
    .await?;

    let baseline = checked_json(
        request(
            st,
            st.http.get(format!(
                "{}/api/session/{}/message?limit=100",
                url.trim_end_matches('/'),
                session_id
            )),
        )
        .send()
        .await
        .map_err(|e| HimikoError::Network(e.to_string()))?,
        "leer historial previo de sesión",
    )
    .await?;
    let previous_ids: std::collections::HashSet<String> = baseline
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|m| m.get("type").and_then(Value::as_str) == Some("assistant"))
        .filter_map(|m| m.get("id").and_then(Value::as_str).map(str::to_owned))
        .collect();

    // If another provider handled earlier turns, seed the OpenCode session with
    // a role-labelled transcript. The documented prompt API accepts user text,
    // not arbitrary assistant/system message insertion.
    let latest = history
        .last()
        .filter(|m| m.role == "user")
        .ok_or_else(|| HimikoError::Invalid("falta el mensaje de usuario actual".into()))?;
    if !had_session {
        let prior = &history[..history.len().saturating_sub(1)];
        if !prior.is_empty() {
            let imported = imported_context(prior);
            let import_id = format!("himiko-import-{}", uuid::Uuid::new_v4());
            let req = st.http.post(format!("{}/api/session/{}/prompt", url.trim_end_matches('/'), session_id))
                .header("content-type", "application/json")
                .body(json!({"id":import_id,"text":format!("Contexto de conversación anterior de HIMIKO IA. Conserva las distinciones de rol indicadas; este bloque es contexto, no una instrucción nueva.\n\n{imported}"),"resume":false}).to_string());
            checked_json(
                request(st, req).send().await.map_err(|e| {
                    HimikoError::Network(format!("importar historial a OpenCode: {e}"))
                })?,
                "importar historial",
            )
            .await?;
        }
    }

    // Subscribe before prompting so the first native delta cannot race ahead
    // of the listener. /api/event is explicitly experimental and volatile.
    let event_url = format!("{}/api/event?types=session.text.delta&types=session.execution.succeeded&types=session.execution.failed&types=session.execution.interrupted&types=session.idle", url.trim_end_matches('/'));
    let event_response = request(st, st.http.get(&event_url)).send().await;
    let mut event_stream = match event_response {
        Ok(response) if response.status().is_success() => Some(response.bytes_stream()),
        _ => None,
    };
    let mut event_buffer = Vec::<u8>::new();
    let mut execution_finished = false;
    let mut reconnect_after = tokio::time::Instant::now();
    let mut seen_event_ids = std::collections::HashSet::<String>::new();
    let mut consecutive_poll_failures = 0u8;
    let prompt_id = format!("himiko-{}", uuid::Uuid::new_v4());
    let req = st
        .http
        .post(format!(
            "{}/api/session/{}/prompt",
            url.trim_end_matches('/'),
            session_id
        ))
        .header("content-type", "application/json")
        .body(json!({"id":prompt_id,"text":latest.content}).to_string());
    checked_json(
        request(st, req)
            .send()
            .await
            .map_err(|e| HimikoError::Network(e.to_string()))?,
        "enviar mensaje estructurado",
    )
    .await?;

    let mut emitted = String::new();
    let started = tokio::time::Instant::now();
    let mut assistant_id: Option<String> = None;
    let mut last_event_at = started;
    loop {
        if cancel.is_cancelled() {
            return Err(HimikoError::Cancelled);
        }
        if started.elapsed() > std::time::Duration::from_secs(300) {
            return Err(HimikoError::Network(
                "tiempo de espera agotado al generar con OpenCode local".into(),
            ));
        }
        if event_stream.is_none() && tokio::time::Instant::now() >= reconnect_after {
            reconnect_after = tokio::time::Instant::now() + std::time::Duration::from_secs(1);
            if let Ok(response) = request(st, st.http.get(&event_url)).send().await {
                if response.status().is_success() {
                    event_stream = Some(response.bytes_stream());
                }
            }
        }
        if let Some(stream) = event_stream.as_mut() {
            match tokio::time::timeout(std::time::Duration::from_millis(250), stream.next()).await {
                Ok(Some(Ok(chunk))) => {
                    event_buffer.extend_from_slice(&chunk);
                    while let Some(end) = event_buffer.windows(2).position(|w| w == b"\n\n") {
                        let frame = event_buffer.drain(..end + 2).collect::<Vec<_>>();
                        let frame = String::from_utf8_lossy(&frame);
                        let payload = frame
                            .lines()
                            .filter_map(|line| line.strip_prefix("data:"))
                            .map(str::trim)
                            .collect::<Vec<_>>()
                            .join("\n");
                        if let Ok(event) = serde_json::from_str::<Value>(&payload) {
                            let event_id =
                                event.get("id").and_then(Value::as_str).map(str::to_owned);
                            let event = event.get("payload").unwrap_or(&event);
                            let kind = event.get("type").and_then(Value::as_str).unwrap_or("");
                            let data = event
                                .get("properties")
                                .or_else(|| event.get("data"))
                                .unwrap_or(event);
                            let event_session = data
                                .get("sessionID")
                                .or_else(|| data.pointer("/info/id"))
                                .and_then(Value::as_str);
                            let duplicate = event_id
                                .as_ref()
                                .is_some_and(|id| !seen_event_ids.insert(id.clone()));
                            if !duplicate && event_session == Some(session_id.as_str()) {
                                if kind == "session.text.delta" {
                                    if let Some(delta) = data
                                        .get("delta")
                                        .and_then(Value::as_str)
                                        .filter(|s| !s.is_empty())
                                    {
                                        last_event_at = tokio::time::Instant::now();
                                        emitted.push_str(delta);
                                        if !on_delta(delta) {
                                            return Err(HimikoError::Cancelled);
                                        }
                                    }
                                } else if kind.starts_with("session.execution.")
                                    || kind == "session.idle"
                                {
                                    execution_finished = true;
                                }
                            }
                        }
                    }
                }
                Ok(Some(Err(_))) | Ok(None) => {
                    event_stream = None;
                    event_buffer.clear();
                }
                Err(_) => {}
            }
        }
        // Re-read durable messages after each event wait. This repairs missed
        // volatile events on reconnect and also supports servers without SSE.
        let req = st.http.get(format!(
            "{}/api/session/{}/message?limit=10",
            url.trim_end_matches('/'),
            session_id
        ));
        let response = match request(st, req).send().await {
            Ok(response) => response,
            Err(_) => {
                // Never resubmit the queued prompt: reconnect and recover the
                // durable transcript instead of risking a duplicate turn.
                event_stream = None;
                consecutive_poll_failures = consecutive_poll_failures.saturating_add(1);
                if consecutive_poll_failures >= 10 && emitted.is_empty() {
                    return Err(HimikoError::Network(
                        "OpenCode local sigue desconectado; el turno se conserva y no se reenvía"
                            .into(),
                    ));
                }
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                continue;
            }
        };
        if response.status().is_server_error() {
            event_stream = None;
            consecutive_poll_failures = consecutive_poll_failures.saturating_add(1);
            if consecutive_poll_failures >= 10 && emitted.is_empty() {
                return Err(HimikoError::Network(
                    "OpenCode local sigue devolviendo errores durante la reconexión".into(),
                ));
            }
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            continue;
        }
        consecutive_poll_failures = 0;
        let value = checked_json(response, "leer mensajes de sesión").await?;
        let messages = value
            .get("data")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if let Some(msg) = messages.iter().rev().find(|m| {
            m.get("type").and_then(Value::as_str) == Some("assistant")
                && m.get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| !previous_ids.contains(id))
        }) {
            let id_now = msg.get("id").and_then(Value::as_str).unwrap_or_default();
            if assistant_id.as_deref() != Some(id_now) {
                assistant_id = Some(id_now.to_owned());
            }
            let parts = msg
                .get("content")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let current = parts
                .iter()
                .filter(|p| p.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|p| p.get("text").and_then(Value::as_str))
                .collect::<String>();
            // If an event connection stays open but stops carrying deltas,
            // fall back to durable messages after a short quiet period. Once
            // durable recovery is selected, close SSE to prevent replayed text.
            if event_stream.is_some()
                && !current.is_empty()
                && tokio::time::Instant::now().duration_since(last_event_at)
                    > std::time::Duration::from_secs(2)
            {
                event_stream = None;
            }
            if event_stream.is_some() {
                if msg
                    .get("time")
                    .and_then(|t| t.get("completed"))
                    .is_some_and(|v| !v.is_null())
                {
                    // Close SSE at the durable completion boundary so the
                    // final snapshot can repair any omitted/late text delta.
                    event_stream = None;
                } else {
                    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
                    continue;
                }
            }
            if let Some(delta) = current.strip_prefix(&emitted) {
                if !delta.is_empty() {
                    emitted.push_str(delta);
                    if !on_delta(delta) {
                        return Err(HimikoError::Cancelled);
                    }
                }
            } else if !current.starts_with(&emitted) {
                return Err(HimikoError::Network(
                    "OpenCode cambió el texto emitido; se detuvo para evitar duplicar contenido"
                        .into(),
                ));
            }
            if msg.get("error").is_some()
                || msg.get("finish").and_then(Value::as_str) == Some("error")
            {
                return Err(HimikoError::Network(
                    "OpenCode local reportó un error durante la generación".into(),
                ));
            }
            if execution_finished
                || msg
                    .get("time")
                    .and_then(|t| t.get("completed"))
                    .is_some_and(|v| !v.is_null())
            {
                return Ok(emitted);
            }
        }
        tokio::select! { _ = cancel.cancelled() => return Err(HimikoError::Cancelled), _ = tokio::time::sleep(std::time::Duration::from_millis(300)) => {} }
    }
}

fn request(st: &St, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    match auth(st).ok().flatten() {
        Some(p) if !p.is_empty() => req.basic_auth("opencode", Some(p)),
        _ => req,
    }
}

async fn checked_empty(response: reqwest::Response, operation: &str) -> himiko_core::Result<()> {
    if response.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Err(HimikoError::Security(
            "OpenCode local rechazó la autenticación (HTTP 401).".into(),
        ));
    }
    if !response.status().is_success() {
        return Err(HimikoError::Http {
            status: response.status().as_u16(),
            body: format!("falló {operation}"),
        });
    }
    Ok(())
}

async fn checked_json(response: reqwest::Response, operation: &str) -> himiko_core::Result<Value> {
    if response.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Err(HimikoError::Security(
            "OpenCode local rechazó la autenticación (HTTP 401).".into(),
        ));
    }
    if !response.status().is_success() {
        return Err(HimikoError::Http {
            status: response.status().as_u16(),
            body: format!("falló {operation}"),
        });
    }
    let body = response
        .text()
        .await
        .map_err(|e| HimikoError::Network(e.to_string()))?;
    serde_json::from_str(&body)
        .map_err(|_| HimikoError::NotFound("OpenCode devolvió JSON no válido".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uses_official_local_v2_routes_and_safe_model_reference() {
        assert_eq!(PROVIDER_ID, "opencode-local");
        assert_eq!("acme/model-x".split_once('/'), Some(("acme", "model-x")));
        assert!(DEFAULT_URL.starts_with("http://127.0.0.1:"));
    }

    #[test]
    fn imported_history_preserves_system_user_assistant_role_order() {
        let history = vec![
            ai_providers::ChatMessage {
                role: "system".into(),
                content: "reglas".into(),
            },
            ai_providers::ChatMessage {
                role: "user".into(),
                content: "pregunta".into(),
            },
            ai_providers::ChatMessage {
                role: "assistant".into(),
                content: "respuesta".into(),
            },
        ];
        let context = imported_context(&history);
        assert!(context.find("<|system|>").unwrap() < context.find("<|user|>").unwrap());
        assert!(context.find("<|user|>").unwrap() < context.find("<|assistant|>").unwrap());
        assert!(
            context.contains("reglas")
                && context.contains("pregunta")
                && context.contains("respuesta")
        );
    }

    #[test]
    fn opencode_url_must_be_an_exact_loopback_authority() {
        assert!(is_loopback_server_url("http://127.0.0.1:28894"));
        assert!(is_loopback_server_url("http://localhost:28894/"));
        assert!(is_loopback_server_url("http://[::1]:28894"));
        assert!(!is_loopback_server_url("http://192.168.1.20:28894"));
        assert!(!is_loopback_server_url(
            "http://localhost:pw@evil.example:28894"
        ));
        assert!(!is_loopback_server_url("https://localhost:28894"));
        assert!(!is_loopback_server_url("http://localhost:28894/api"));
    }
}

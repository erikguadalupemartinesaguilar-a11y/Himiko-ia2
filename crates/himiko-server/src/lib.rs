//! API local de HIMIKO AI HUB: expone los crates de Rust a la interfaz (HTTP en 127.0.0.1).
use ai_providers::{ChatMessage, Protocol, ProviderSpec};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use database::Database;
use himiko_core::HimikoError;
use net::CancellationToken;
use security::{EncryptedFileStore, SecretStore};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

mod agents;
mod opencode_local;
mod projects;
mod remote;

pub struct AppState {
    pub db: Mutex<Database>,
    /// Única fuente de verdad de disponibilidad, reservas y límites de todos los agentes de IA.
    pub agents: agent_manager::AgentManager,
    pub secrets: Arc<dyn SecretStore>,
    pub http: reqwest::Client,
    pub data_dir: std::path::PathBuf,
    pub chats: Mutex<HashMap<String, CancellationToken>>,
}
pub type St = Arc<AppState>;

impl AppState {
    pub fn open(dir: &std::path::Path) -> himiko_core::Result<St> {
        std::fs::create_dir_all(dir.join("projects"))
            .map_err(|e| HimikoError::Security(e.to_string()))?;
        let key = security::load_or_create_master_key(&dir.join("master.key"))?;
        Ok(Arc::new(Self {
            db: Mutex::new(Database::open(&dir.join("himiko.db").to_string_lossy())?),
            agents: agent_manager::AgentManager::open(&dir.join("agents.db").to_string_lossy())?,
            secrets: Arc::new(EncryptedFileStore::new(dir.join("secrets.enc.json"), key)),
            http: net::client(),
            data_dir: dir.to_path_buf(),
            chats: Mutex::new(HashMap::new()),
        }))
    }
}

pub struct ApiError(pub HimikoError);
impl<E: Into<HimikoError>> From<E> for ApiError {
    fn from(e: E) -> Self {
        Self(e.into())
    }
}
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (code, msg) = match &self.0 {
            HimikoError::NotFound(_) => (StatusCode::NOT_FOUND, self.0.to_string()),
            HimikoError::Security(_) => (StatusCode::FORBIDDEN, self.0.to_string()),
            HimikoError::Http { status, body } => (
                StatusCode::BAD_GATEWAY,
                format!(
                    "El proveedor respondió {status}: {}",
                    body.chars().take(300).collect::<String>()
                ),
            ),
            HimikoError::Network(_) => (StatusCode::BAD_GATEWAY, self.0.to_string()),
            HimikoError::Conflict(_) => (StatusCode::CONFLICT, self.0.to_string()),
            HimikoError::RateLimited(_) => (StatusCode::TOO_MANY_REQUESTS, self.0.to_string()),
            HimikoError::Cancelled => (StatusCode::REQUEST_TIMEOUT, "cancelado".into()),
            _ => (StatusCode::BAD_REQUEST, self.0.to_string()),
        };
        (code, Json(json!({ "error": msg }))).into_response()
    }
}
pub type ApiResult<T = Json<Value>> = Result<T, ApiError>;

pub(crate) fn bad(msg: &str) -> ApiError {
    ApiError(HimikoError::Invalid(msg.into()))
}

pub fn proto_name(p: Protocol) -> &'static str {
    match p {
        Protocol::OpenAiCompat => "openai",
        Protocol::Anthropic => "anthropic",
        Protocol::Gemini => "gemini",
    }
}

pub(crate) fn spec_for(st: &St, id: &str) -> himiko_core::Result<ProviderSpec> {
    if id == opencode_local::PROVIDER_ID {
        let base_url = opencode_local::base_url(st)?;
        return Ok(ProviderSpec {
            id: id.into(),
            name: "OpenCode local".into(),
            base_url,
            protocol: Protocol::OpenAiCompat,
            key_required: false,
        });
    }
    if let Some(s) = ai_providers::catalog().into_iter().find(|s| s.id == id) {
        return Ok(s);
    }
    let c = st
        .db
        .lock()
        .unwrap()
        .list_custom_providers()?
        .into_iter()
        .find(|c| c.id == id);
    let c = c.ok_or_else(|| HimikoError::NotFound(format!("proveedor {id}")))?;
    let protocol = match c.protocol.as_str() {
        "anthropic" => Protocol::Anthropic,
        "gemini" => Protocol::Gemini,
        _ => Protocol::OpenAiCompat,
    };
    Ok(ProviderSpec {
        id: c.id,
        name: c.name,
        base_url: c.base_url,
        protocol,
        key_required: true,
    })
}

/// Clave activa del proveedor, o cadena vacía si no la necesita.
pub(crate) fn key_for(
    st: &St,
    spec: &ProviderSpec,
) -> himiko_core::Result<(String, Option<String>)> {
    let row = st.db.lock().unwrap().active_key_for(&spec.id)?;
    match row {
        Some(r) => {
            let v = st
                .secrets
                .get(&r.secret_ref)?
                .ok_or_else(|| HimikoError::NotFound("secreto de la clave".into()))?;
            Ok((v, Some(r.id)))
        }
        None if !spec.key_required => Ok((String::new(), None)),
        None => Err(HimikoError::Security(format!(
            "No hay una clave activa para {}. Añádela en API Manager.",
            spec.name
        ))),
    }
}

pub(crate) fn agent_key(provider: &str, model: &str) -> String {
    format!("{provider}/{model}")
}

fn custom_spec(c: database::CustomProvider) -> ProviderSpec {
    let protocol = match c.protocol.as_str() {
        "anthropic" => Protocol::Anthropic,
        "gemini" => Protocol::Gemini,
        _ => Protocol::OpenAiCompat,
    };
    ProviderSpec {
        id: c.id,
        name: c.name,
        base_url: c.base_url,
        protocol,
        key_required: true,
    }
}

/// Todos los proveedores conocidos: catálogo integrado + proveedores propios del usuario.
pub(crate) fn all_specs(db: &Database) -> himiko_core::Result<Vec<ProviderSpec>> {
    let mut v = ai_providers::catalog();
    v.push(ProviderSpec {
        id: opencode_local::PROVIDER_ID.into(),
        name: "OpenCode local".into(),
        base_url: db
            .get_setting("opencode_local_url")?
            .unwrap_or_else(|| "http://127.0.0.1:28894".into()),
        protocol: Protocol::OpenAiCompat,
        key_required: false,
    });
    for c in db.list_custom_providers()? {
        v.push(custom_spec(c));
    }
    Ok(v)
}

/// Proveedores utilizables con la configuración actual (clave activa o que no necesita clave).
fn configured_specs(st: &St) -> Vec<ProviderSpec> {
    let db = st.db.lock().unwrap();
    let keys = db.list_keys().unwrap_or_default();
    all_specs(&db)
        .unwrap_or_default()
        .into_iter()
        .filter(|s| !s.key_required || keys.iter().any(|k| k.provider_id == s.id && k.active))
        .collect()
}

/// Clasificación de acceso honesta: local (sin coste de API), gratuito confirmado por el
/// proveedor, prueba, pago o desconocido. Nunca se supone gratis por el nombre del modelo.
pub(crate) fn access_kind(m: &database::ModelRow, spec: Option<&ProviderSpec>) -> &'static str {
    if spec.map(|s| s.is_local()).unwrap_or(false) {
        return "local";
    }
    match m.price_kind.as_str() {
        "free" | "free_limited" => "free",
        "free_trial" => "free_trial",
        "paid" => "paid",
        _ if m.is_free == Some(true) => "free",
        _ if m.is_free == Some(false) => "paid",
        _ => "unknown",
    }
}

/// OpenCode publica su catálogo general, pero bloquea modelos del nivel gratuito a clientes
/// externos. Se conservan para consulta y se excluyen de chat y AUTO.
fn opencode_free_external_blocked(spec: &ProviderSpec, model: &str, free: Option<bool>) -> bool {
    let base = spec.base_url.to_ascii_lowercase();
    let open_code = base.contains("://opencode.ai/") || base == "https://opencode.ai";
    open_code && (free == Some(true) || model.to_ascii_lowercase().ends_with("-free"))
}

fn externally_routable(spec: &ProviderSpec, model: &str, free: Option<bool>) -> bool {
    !opencode_free_external_blocked(spec, model, free)
}

pub(crate) fn error_reason(e: &HimikoError) -> String {
    match e {
        HimikoError::Http { status, body } => {
            let b = body.trim();
            if b.is_empty() {
                format!("HTTP {status}")
            } else {
                format!("HTTP {status}: {}", b.chars().take(160).collect::<String>())
            }
        }
        other => other.to_string(),
    }
}

fn hdr<'a>(headers: &'a [(String, String)], names: &[&str]) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| names.iter().any(|n| k == n))
        .map(|(_, v)| v.as_str())
        .filter(|v| !v.trim().is_empty())
}

/// Extrae cuota real SOLO si el proveedor envía cabeceras de cuota (`x-ratelimit-*` o
/// `anthropic-ratelimit-*`). Si no las envía, devuelve `None`: nunca se inventan cifras.
pub(crate) fn quota_from_headers(
    provider: &str,
    headers: &[(String, String)],
) -> Option<database::QuotaRow> {
    let num = |names: &[&str]| -> Option<i64> {
        hdr(headers, names).and_then(|v| v.trim().parse::<i64>().ok())
    };
    let remaining_tokens = num(&[
        "x-ratelimit-remaining-tokens",
        "anthropic-ratelimit-tokens-remaining",
        "anthropic-ratelimit-output-tokens-remaining",
    ]);
    let limit_tokens = num(&[
        "x-ratelimit-limit-tokens",
        "anthropic-ratelimit-tokens-limit",
        "anthropic-ratelimit-output-tokens-limit",
    ]);
    let remaining_requests = num(&[
        "x-ratelimit-remaining-requests",
        "anthropic-ratelimit-requests-remaining",
    ]);
    let limit_requests = num(&[
        "x-ratelimit-limit-requests",
        "anthropic-ratelimit-requests-limit",
    ]);
    let reset_at = hdr(
        headers,
        &[
            "retry-after",
            "x-ratelimit-reset-requests",
            "x-ratelimit-reset-tokens",
            "anthropic-ratelimit-requests-reset",
            "anthropic-ratelimit-tokens-reset",
        ],
    )
    .map(String::from);
    let any = remaining_tokens.is_some()
        || limit_tokens.is_some()
        || remaining_requests.is_some()
        || limit_requests.is_some()
        || reset_at.is_some();
    if !any {
        return None;
    }
    Some(database::QuotaRow {
        provider_id: provider.into(),
        reported: true,
        remaining_tokens,
        limit_tokens,
        remaining_requests,
        limit_requests,
        reset_at,
        last_status: None,
        last_error: None,
        updated_at: String::new(),
    })
}

pub(crate) fn record_quota(st: &St, provider: &str, status: u16, headers: &[(String, String)]) {
    let db = st.db.lock().unwrap();
    if let Some(mut q) = quota_from_headers(provider, headers) {
        q.last_status = Some(status);
        let _ = db.upsert_quota(&q);
    } else if status >= 400 {
        let _ = db.record_provider_error(provider, Some(status), &format!("HTTP {status}"));
    }
}

fn estimate_tokens(text: &str) -> u64 {
    ((text.chars().count() as u64).div_ceil(4)).max(1)
}

pub(crate) fn record_estimated_usage(
    st: &St,
    provider: &str,
    model: &str,
    input: &str,
    output: &str,
) {
    let _ = st.db.lock().unwrap().add_usage(
        provider,
        model,
        "local",
        estimate_tokens(input),
        estimate_tokens(output),
        1,
    );
}

pub(crate) fn record_provider_usage(
    st: &St,
    provider: &str,
    model: &str,
    tokens_in: u64,
    tokens_out: u64,
) {
    let _ = st
        .db
        .lock()
        .unwrap()
        .add_usage(provider, model, "provider", tokens_in, tokens_out, 1);
}

/// Duración de un límite temporal antes de volver a intentar un agente.
const RETRY_COOLDOWN_SECS: i64 = 60;

/// Traduce el fallo de una llamada en estado global del agente (limitado/bloqueado).
pub(crate) fn note_failure(st: &St, provider: &str, model: &str, err: &HimikoError) {
    use agent_manager::AgentState;
    let key = agent_key(provider, model);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (state, reason, until) = match err {
        HimikoError::Http { status, .. } if *status == 401 || *status == 403 => (
            AgentState::Blocked,
            format!("clave rechazada por el proveedor (HTTP {status})"),
            None,
        ),
        HimikoError::Http { status: 402, .. } => (
            AgentState::Blocked,
            "sin saldo o crédito en el proveedor (HTTP 402)".into(),
            None,
        ),
        HimikoError::Http { status: 429, .. } => (
            AgentState::Limited,
            "límite del proveedor alcanzado (HTTP 429)".into(),
            Some(now + RETRY_COOLDOWN_SECS),
        ),
        HimikoError::Http { status, .. } if *status >= 500 => (
            AgentState::Limited,
            format!("error temporal del proveedor (HTTP {status})"),
            Some(now + RETRY_COOLDOWN_SECS),
        ),
        HimikoError::RateLimited(_) => return,
        HimikoError::Network(_) => (
            AgentState::Limited,
            "sin conexión con el proveedor".into(),
            Some(now + RETRY_COOLDOWN_SECS),
        ),
        _ => (
            AgentState::Limited,
            err.to_string(),
            Some(now + RETRY_COOLDOWN_SECS),
        ),
    };
    let _ = st.agents.mark_status(&key, state, &reason, until);
}

/// Respuesta completa (sin streaming) con reintentos ante 429/5xx. Devuelve texto y latencia.
pub(crate) async fn complete(
    st: &St,
    provider: &str,
    model: &str,
    msgs: &[ChatMessage],
) -> himiko_core::Result<(String, u32)> {
    let spec = spec_for(st, provider)?;
    let free = st
        .db
        .lock()
        .unwrap()
        .list_models(Some(provider))?
        .into_iter()
        .find(|m| m.name == model)
        .and_then(|m| m.is_free);
    if opencode_free_external_blocked(&spec, model, free) {
        return Err(HimikoError::Security(
            "OpenCode bloquea sus modelos gratuitos para clientes externos (HTTP 403); elige un proveedor compatible o usa OpenCode directamente.".into(),
        ));
    }
    if provider == opencode_local::PROVIDER_ID {
        let started = Instant::now();
        let cancel = CancellationToken::new();
        let text = opencode_local::generate(
            st,
            model,
            &uuid::Uuid::new_v4().to_string(),
            msgs,
            &cancel,
            |_| true,
        )
        .await?;
        return Ok((
            text,
            started.elapsed().as_millis().min(u32::MAX as u128) as u32,
        ));
    }
    let (key, key_id) = key_for(st, &spec)?;
    let req = ai_providers::build_chat_request(&spec, &key, model, msgs, false);
    let t = Instant::now();
    let r = net::send_with_retry(&st.http, &req, 2, Duration::from_millis(800)).await?;
    record_quota(st, provider, r.status, &r.headers);
    if r.status == 401 || r.status == 403 {
        if let Some(id) = key_id {
            let _ = st.db.lock().unwrap().set_key_status(&id, false);
        }
    }
    if !(200..300).contains(&r.status) {
        return Err(HimikoError::Http {
            status: r.status,
            body: r.body,
        });
    }
    let text = ai_providers::parse_chat_response(spec.protocol, &r.body)?;
    let input: String = msgs
        .iter()
        .map(|m| m.content.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    match ai_providers::parse_usage(spec.protocol, &r.body) {
        Some((i, o)) => record_provider_usage(st, provider, model, i, o),
        None => record_estimated_usage(st, provider, model, &input, &text),
    }
    Ok((text, t.elapsed().as_millis() as u32))
}

// ---------- proveedores y claves ----------

async fn health() -> Json<Value> {
    Json(json!({ "ok": true, "version": env!("CARGO_PKG_VERSION") }))
}

async fn stats(State(st): State<St>) -> ApiResult {
    let db = st.db.lock().unwrap();
    let keys = db.list_keys()?;
    let models = db.list_models(None)?;
    let providers_ok: std::collections::HashSet<_> = keys
        .iter()
        .filter(|k| k.active)
        .map(|k| k.provider_id.clone())
        .collect();
    Ok(Json(json!({
        "providers_connected": providers_ok.len(),
        "models": models.len(),
        "models_free": models.iter().filter(|m| m.is_free == Some(true)).count(),
        "keys": keys.len(),
        "projects": db.list_projects()?.len(),
        "conversations": db.list_conversations(None)?.len(),
    })))
}

async fn providers(State(st): State<St>) -> ApiResult {
    let keys = st.db.lock().unwrap().list_keys()?;
    let mut out: Vec<Value> = ai_providers::catalog()
        .into_iter()
        .map(|p| json!({"id":p.id,"name":p.name,"base_url":p.base_url,"protocol":proto_name(p.protocol),"key_required":p.key_required,"custom":false}))
        .collect();
    out.push(json!({"id":opencode_local::PROVIDER_ID,"name":"OpenCode local (API de servidor)","base_url":opencode_local::base_url(&st)?,"protocol":"opencode-server-v2","key_required":false,"custom":false,"keys":0,"active_keys":0}));
    for c in st.db.lock().unwrap().list_custom_providers()? {
        out.push(json!({"id":c.id,"name":c.name,"base_url":c.base_url,"protocol":c.protocol,"key_required":true,"custom":true}));
    }
    for p in out.iter_mut() {
        let id = p["id"].as_str().unwrap().to_string();
        let mine: Vec<_> = keys.iter().filter(|k| k.provider_id == id).collect();
        p["keys"] = json!(mine.len());
        p["active_keys"] = json!(mine.iter().filter(|k| k.active).count());
    }
    Ok(Json(json!(out)))
}

#[derive(Deserialize)]
struct CustomBody {
    id: String,
    name: String,
    base_url: String,
    protocol: String,
}
async fn add_custom(State(st): State<St>, Json(b): Json<CustomBody>) -> ApiResult {
    let id_ok = !b.id.is_empty()
        && b.id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !id_ok || !(b.base_url.starts_with("https://") || b.base_url.starts_with("http://")) {
        return Err(bad(
            "ID (a-z, 0-9, -) y URL http(s) válidos son obligatorios",
        ));
    }
    if ai_providers::catalog().iter().any(|p| p.id == b.id) {
        return Err(bad("ese ID pertenece a un proveedor integrado"));
    }
    st.db
        .lock()
        .unwrap()
        .add_custom_provider(&database::CustomProvider {
            id: b.id,
            name: b.name,
            base_url: b.base_url.trim_end_matches('/').into(),
            protocol: b.protocol,
        })?;
    Ok(Json(json!({"ok":true})))
}
async fn del_custom(State(st): State<St>, Path(id): Path<String>) -> ApiResult {
    st.db.lock().unwrap().delete_custom_provider(&id)?;
    Ok(Json(json!({"ok":true})))
}

async fn list_keys(State(st): State<St>) -> ApiResult {
    let rows = st.db.lock().unwrap().list_keys()?;
    let out: Vec<Value> = rows
        .into_iter()
        .map(|k| {
            let masked = st.secrets.get(&k.secret_ref).ok().flatten().map(|s| security::mask_secret(&s)).unwrap_or_default();
            json!({"id":k.id,"provider":k.provider_id,"label":k.label,"masked":masked,"active":k.active,"last_checked_at":k.last_checked_at})
        })
        .collect();
    Ok(Json(json!(out)))
}

#[derive(Deserialize)]
struct KeyBody {
    provider: String,
    label: String,
    key: String,
}
async fn add_key(State(st): State<St>, Json(b): Json<KeyBody>) -> ApiResult {
    let spec = spec_for(&st, &b.provider)?;
    let key = b.key.trim();
    if key.is_empty() {
        return Err(bad("la clave está vacía"));
    }
    let secret_ref = format!("key:{}", uuid::Uuid::new_v4());
    st.secrets.put(&secret_ref, key)?;
    let db = st.db.lock().unwrap();
    db.ensure_provider(&spec.id, &spec.name, &spec.base_url)?;
    let id = db.add_key(
        &spec.id,
        if b.label.is_empty() {
            "principal"
        } else {
            &b.label
        },
        &secret_ref,
    )?;
    drop(db);
    // Una clave nueva (o renovada) merece reintentar modelos antes bloqueados/limitados.
    let _ = st.agents.clear_provider_status(&spec.id);
    Ok(Json(json!({"id":id})))
}
async fn del_key(State(st): State<St>, Path(id): Path<String>) -> ApiResult {
    let row = st.db.lock().unwrap().get_key(&id)?;
    st.secrets.delete(&row.secret_ref)?;
    st.db.lock().unwrap().delete_key(&id)?;
    Ok(Json(json!({"ok":true})))
}

/// Valida la clave pidiendo el catálogo de modelos al proveedor.
async fn check_key(State(st): State<St>, Path(id): Path<String>) -> ApiResult {
    let row = st.db.lock().unwrap().get_key(&id)?;
    let spec = spec_for(&st, &row.provider_id)?;
    let secret = st
        .secrets
        .get(&row.secret_ref)?
        .ok_or_else(|| HimikoError::NotFound("secreto".into()))?;
    let r = net::send(
        &st.http,
        &ai_providers::build_models_request(&spec, &secret),
    )
    .await?;
    record_quota(&st, &row.provider_id, r.status, &r.headers);
    let ok = (200..300).contains(&r.status);
    st.db.lock().unwrap().set_key_status(&id, ok)?;
    if ok {
        let _ = st.agents.clear_provider_status(&row.provider_id);
    }
    Ok(Json(json!({"valid":ok,"status":r.status})))
}

// ---------- modelos ----------

#[derive(Deserialize)]
struct ScanBody {
    provider: String,
}

/// Consulta real del catálogo oficial del proveedor y lo guarda en el catálogo unificado.
pub(crate) async fn scan_provider(st: &St, spec: &ProviderSpec) -> himiko_core::Result<usize> {
    let (key, key_id) = key_for(st, spec)?;
    let r = match net::send(&st.http, &ai_providers::build_models_request(spec, &key)).await {
        Ok(r) => r,
        Err(e) => {
            let _ = st.db.lock().unwrap().record_provider_error(
                &spec.id,
                None,
                &format!("no se pudo consultar el catálogo: {e}"),
            );
            return Err(e);
        }
    };
    record_quota(st, &spec.id, r.status, &r.headers);
    if !(200..300).contains(&r.status) {
        if r.status == 401 || r.status == 403 {
            if let Some(id) = key_id {
                let _ = st.db.lock().unwrap().set_key_status(&id, false);
            }
        }
        let e = HimikoError::Http {
            status: r.status,
            body: r.body,
        };
        let _ = st.db.lock().unwrap().record_provider_error(
            &spec.id,
            Some(r.status),
            &format!("el catálogo de modelos respondió HTTP {}", r.status),
        );
        return Err(e);
    }
    let models = ai_providers::parse_models(spec.protocol, &r.body)?;
    let n = models.len();
    let db = st.db.lock().unwrap();
    db.ensure_provider(&spec.id, &spec.name, &spec.base_url)?;
    db.reset_provider_availability(&spec.id)?;
    for m in models {
        let (is_free, price_kind, pricing_basis, limits_note) = if spec.id == "nvidia"
            && m.id == "nvidia/nemotron-3.5-lightning-30b-a3b"
        {
            (
                    Some(true),
                    "free_limited".to_string(),
                    Some("endpoint gratuito de desarrollo publicado por NVIDIA NIM; sujeto a límites y términos de prueba".into()),
                    Some("Endpoint gratuito de desarrollo; disponibilidad y cuotas dependen de NVIDIA.".into()),
                )
        } else {
            (
                m.is_free,
                m.price_kind.as_str().to_string(),
                m.pricing_basis,
                m.limits_note,
            )
        };
        let meta = database::ModelMeta {
            is_free,
            context_length: m.context_length,
            price_kind,
            pricing_basis,
            limits_note,
            requires_subscription: m.requires_subscription,
            source: Some(format!("catálogo de {}", spec.name)),
        };
        db.upsert_model_meta(&spec.id, &m.id, &meta)?;
    }
    drop(db);
    // Un catálogo leído correctamente demuestra que la clave y el proveedor responden.
    let _ = st.agents.clear_provider_status(&spec.id);
    Ok(n)
}

async fn scan_models(State(st): State<St>, Json(b): Json<ScanBody>) -> ApiResult {
    let spec = spec_for(&st, &b.provider)?;
    let n = scan_provider(&st, &spec).await?;
    Ok(Json(json!({"count":n})))
}

/// Descubre modelos de los proveedores configurados que todavía no tienen catálogo.
/// Devuelve los errores reales de cada proveedor que no respondió.
async fn discover_missing(st: &St) -> Vec<String> {
    let mut errors = vec![];
    for spec in configured_specs(st) {
        let has_models = {
            let db = st.db.lock().unwrap();
            db.list_models(Some(&spec.id))
                .map(|v| !v.is_empty())
                .unwrap_or(false)
        };
        if has_models {
            continue;
        }
        if spec.id == opencode_local::PROVIDER_ID {
            if let Err(e) = opencode_local::models(State(st.clone())).await {
                errors.push(format!("{}: {}", spec.name, error_reason(&e.0)));
            }
            continue;
        }
        if let Err(e) = scan_provider(st, &spec).await {
            errors.push(format!("{}: {}", spec.name, error_reason(&e)));
        }
    }
    errors
}

async fn discover_models(State(st): State<St>) -> ApiResult {
    let errors = discover_missing(&st).await;
    let count = st.db.lock().unwrap().list_models(None)?.len();
    Ok(Json(json!({"models": count, "errors": errors})))
}

#[derive(Deserialize)]
struct AddModelBody {
    provider: String,
    model: String,
}
/// Añade (si falta) un modelo al catálogo y lo verifica con una petición real al proveedor.
async fn add_model(State(st): State<St>, Json(b): Json<AddModelBody>) -> ApiResult {
    let model = b.model.trim().to_string();
    if model.is_empty() {
        return Err(bad("el identificador del modelo está vacío"));
    }
    let spec = spec_for(&st, &b.provider)?;
    key_for(&st, &spec)?;
    {
        let db = st.db.lock().unwrap();
        db.ensure_provider(&spec.id, &spec.name, &spec.base_url)?;
        db.ensure_model(&spec.id, &model)?;
    }
    let msgs = [ChatMessage {
        role: "user".into(),
        content: "Responde solo: ok".into(),
    }];
    let key = agent_key(&spec.id, &model);
    match complete(&st, &spec.id, &model, &msgs).await {
        Ok((_, ms)) => {
            st.db
                .lock()
                .unwrap()
                .set_model_availability(&spec.id, &model, true, Some(ms), None)?;
            let _ = st.agents.clear_status(&key);
            Ok(Json(json!({
                "provider": spec.id, "model": model, "available": true, "verified": true, "latency_ms": ms
            })))
        }
        Err(e) => {
            let reason = error_reason(&e);
            st.db.lock().unwrap().set_model_availability(
                &spec.id,
                &model,
                false,
                None,
                Some(&reason),
            )?;
            note_failure(&st, &spec.id, &model, &e);
            Err(ApiError(e))
        }
    }
}

#[derive(Deserialize)]
struct ModelsQuery {
    provider: Option<String>,
}
async fn list_models(State(st): State<St>, Query(q): Query<ModelsQuery>) -> ApiResult {
    let (rows, keys, specs) = {
        let db = st.db.lock().unwrap();
        (
            db.list_models(q.provider.as_deref())?,
            db.list_keys()?,
            all_specs(&db)?,
        )
    };
    let out: Vec<Value> = rows
        .into_iter()
        .map(|m| {
            let caps: Vec<_> = model_scanner::infer_capabilities(&m.name).into_iter().map(|c| format!("{c:?}")).collect();
            let agent = st.agents.view(&agent_key(&m.provider_id, &m.name)).ok();
            let state = agent.as_ref().map(|a| match a.state {
                agent_manager::AgentState::Available => "available",
                agent_manager::AgentState::Busy => "busy",
                agent_manager::AgentState::Limited => "limited",
                agent_manager::AgentState::Blocked => "blocked",
            }).unwrap_or("available");
            let spec = specs.iter().find(|s| s.id == m.provider_id);
            let local = spec.map(|s| s.is_local()).unwrap_or(false);
            let externally_routable = spec
                .map(|s| externally_routable(s, &m.name, m.is_free))
                .unwrap_or(true);
            // Utilizable = verificado, agente libre y proveedor listo (clave activa o sin clave necesaria).
            let has_key = keys.iter().any(|k| k.provider_id == m.provider_id && k.active)
                || spec.map(|s| !s.key_required).unwrap_or(false);
            let usable = m.available == Some(true)
                && state == "available"
                && has_key
                && externally_routable;
            let selectable = m.available != Some(false) && state != "blocked" && externally_routable;
            json!({
                "id":m.id,"provider":m.provider_id,"name":m.name,"is_free":m.is_free,
                "available":m.available,"favorite":m.favorite,"latency_ms":m.latency_ms,
                "context_length":m.context_length,"capabilities":caps,
                "price_kind":m.price_kind,"pricing_basis":m.pricing_basis,
                "limits_note":m.limits_note,"requires_subscription":m.requires_subscription,
                "source":m.source,"agent_state":state,"agent_reason":agent.as_ref().and_then(|a| a.reason.clone()),
                "usable":usable,"selectable":selectable,
                "access_kind":access_kind(&m, spec),"local":local,
                "externally_routable":externally_routable,
                "routing_note":if externally_routable { None } else { Some("OpenCode solo permite inferencia de modelos gratuitos desde su propio cliente; HIMIKO conserva este registro como referencia." )},
                "protocol":spec.map(|s| proto_name(s.protocol)).unwrap_or(""),
                "last_checked_at":m.last_checked_at,"last_error":m.last_error
            })
        })
        .collect();
    Ok(Json(json!(out)))
}
async fn toggle_fav(State(st): State<St>, Json(b): Json<Value>) -> ApiResult {
    st.db
        .lock()
        .unwrap()
        .toggle_favorite(b["id"].as_str().ok_or_else(|| bad("falta id"))?)?;
    Ok(Json(json!({"ok":true})))
}

#[derive(Deserialize)]
struct CheckModelBody {
    provider: String,
    model: String,
}
/// Prueba real de disponibilidad: envía un mensaje mínimo y mide la latencia.
async fn check_model(State(st): State<St>, Json(b): Json<CheckModelBody>) -> ApiResult {
    let msgs = [ChatMessage {
        role: "user".into(),
        content: "Responde solo: ok".into(),
    }];
    let res = complete(&st, &b.provider, &b.model, &msgs).await;
    let (ok, ms, err, reason) = match res {
        Ok((_, ms)) => (true, Some(ms), None, None),
        Err(e) => {
            note_failure(&st, &b.provider, &b.model, &e);
            (false, None, Some(error_status(&e)), Some(error_reason(&e)))
        }
    };
    st.db.lock().unwrap().set_model_availability(
        &b.provider,
        &b.model,
        ok,
        ms,
        reason.as_deref(),
    )?;
    if ok {
        let _ = st.agents.clear_status(&agent_key(&b.provider, &b.model));
    }
    Ok(Json(
        json!({"available":ok,"latency_ms":ms,"error_status":err,"error":reason}),
    ))
}

// ---------- AUTO AI ----------

pub(crate) fn parse_mode(s: &str) -> auto_ai::Mode {
    use auto_ai::Mode::*;
    match s {
        "free" => FreeOnly,
        "fast" => Fastest,
        "quality" => BestQuality,
        "coding" => Coding,
        "reasoning" => Reasoning,
        _ => Auto,
    }
}

/// Modelos candidatos del catálogo unificado: proveedores con clave activa (o que no la
/// necesitan), no marcados como no disponibles y con el agente libre ahora mismo.
/// Incluye modelos aún sin verificar para que AUTO AI pueda probarlos de verdad.
pub(crate) fn candidates(st: &St) -> himiko_core::Result<Vec<auto_ai::Candidate>> {
    let db = st.db.lock().unwrap();
    let keys = db.list_keys()?;
    let specs = all_specs(&db)?;
    let mut out = vec![];
    for m in db.list_models(None)? {
        if m.available == Some(false) {
            continue;
        }
        let spec = specs.iter().find(|s| s.id == m.provider_id);
        let usable = keys
            .iter()
            .any(|k| k.provider_id == m.provider_id && k.active)
            || spec.map(|s| !s.key_required).unwrap_or(false);
        if !usable {
            continue;
        }
        let key = agent_key(&m.provider_id, &m.name);
        match st.agents.view(&key) {
            Ok(v) if v.state == agent_manager::AgentState::Available => {}
            _ => continue,
        }
        let local = spec.map(|s| s.is_local()).unwrap_or(false);
        if spec.is_some_and(|s| !externally_routable(s, &m.name, m.is_free)) {
            continue;
        }
        let capabilities = model_scanner::infer_capabilities(&m.name);
        out.push(auto_ai::Candidate {
            model: model_scanner::ScannedModel {
                provider: m.provider_id,
                info: ai_providers::ModelInfo {
                    // Lo local no se factura por API; el router conserva el dato original.
                    is_free: m.is_free,
                    context_length: m.context_length,
                    ..ai_providers::ModelInfo::unknown(&m.name)
                },
                available: m.available,
                favorite: m.favorite,
                capabilities,
            },
            latency_ms: m.latency_ms,
            local,
        });
    }
    Ok(out)
}

#[derive(Deserialize)]
struct RankBody {
    mode: Option<String>,
    allow_paid: Option<bool>,
}

/// Ranking sin sondear (solo catálogo y filtros de precio/modo).
async fn auto_rank(State(st): State<St>, Json(b): Json<RankBody>) -> ApiResult {
    let c = candidates(&st)?;
    let ranked = auto_ai::rank(
        &c,
        parse_mode(b.mode.as_deref().unwrap_or("auto")),
        b.allow_paid.unwrap_or(false),
    );
    let rows: Vec<Value> = ranked
        .iter()
        .map(|c| {
            let state = st
                .agents
                .view(&agent_key(&c.model.provider, &c.model.info.id))
                .map(|v| format!("{:?}", v.state).to_lowercase())
                .unwrap_or_else(|_| "available".into());
            json!({
                "provider":c.model.provider,"model":c.model.info.id,"is_free":c.model.info.is_free,
                "latency_ms":c.latency_ms,"agent_state":state
            })
        })
        .collect();
    Ok(Json(json!(rows)))
}

/// Selección automática REAL: descubre catálogos pendientes, ordena candidatos por modo y
/// política de pago, envía una petición de prueba a cada uno hasta encontrar uno que responda,
/// guarda el elegido y devuelve hasta 3 destinos (el verificado y respaldos ordenados).
pub(crate) async fn auto_targets(
    st: &St,
    mode: auto_ai::Mode,
    allow_paid: bool,
    purpose: &str,
) -> Result<Vec<(String, String)>, String> {
    let _scan_errors = discover_missing(st).await;
    let cands = candidates(st).map_err(|e| e.to_string())?;
    let configured = configured_specs(st);
    let ranked = auto_ai::rank(&cands, mode, allow_paid);
    if ranked.is_empty() {
        let msg = if configured.is_empty() {
            "AUTO AI no encontró modelos utilizables: no hay proveedores configurados. Añade una clave en Conexiones o inicia Ollama local.".to_string()
        } else if cands.is_empty() {
            "AUTO AI no encontró modelos utilizables: los proveedores configurados no devolvieron modelos. Revisa claves/conexión y vuelve a escanear.".to_string()
        } else if cands.iter().any(|c| c.model.info.is_free != Some(true)) && !allow_paid {
            "AUTO AI no encontró modelos gratuitos o locales utilizables: solo hay modelos de pago o de precio desconocido. Autoriza explícitamente los modelos de pago para usarlos.".to_string()
        } else if matches!(mode, auto_ai::Mode::FreeOnly) {
            "AUTO AI no encontró modelos utilizables en modo FREE ONLY: ninguno tiene precio gratuito confirmado por el proveedor.".to_string()
        } else {
            "AUTO AI no encontró modelos utilizables que cumplan el modo solicitado.".to_string()
        };
        return Err(msg);
    }
    let mut tried_errors: Vec<String> = vec![];
    let mut chosen: Option<(usize, (String, String))> = None;
    let limit = ranked.len().min(6);
    for (idx, c) in ranked.iter().enumerate().take(limit) {
        let prov = c.model.provider.clone();
        let model = c.model.info.id.clone();
        let key = agent_key(&prov, &model);
        let owner = format!("auto-select-{}", uuid::Uuid::new_v4());
        if let Err(e) = st
            .agents
            .reserve(&key, "auto", &owner, &format!("{purpose}: {model}"))
        {
            tried_errors.push(format!("{prov}/{model}: {}", error_reason(&e)));
            continue;
        }
        let msgs = [ChatMessage {
            role: "user".into(),
            content: "Responde solo: ok".into(),
        }];
        match complete(st, &prov, &model, &msgs).await {
            Ok((_, ms)) => {
                let _ = st.db.lock().unwrap().set_model_availability(
                    &prov,
                    &model,
                    true,
                    Some(ms),
                    None,
                );
                let _ = st.agents.clear_status(&key);
                let _ = st.agents.release(&key, Some(&owner), false);
                let _ = st
                    .db
                    .lock()
                    .unwrap()
                    .set_setting("auto_selected", &format!("{prov}\u{0}{model}"));
                chosen = Some((idx, (prov, model)));
                break;
            }
            Err(e) => {
                let reason = error_reason(&e);
                let _ = st.db.lock().unwrap().set_model_availability(
                    &prov,
                    &model,
                    false,
                    None,
                    Some(&reason),
                );
                note_failure(st, &prov, &model, &e);
                let _ = st.agents.release(&key, Some(&owner), false);
                tried_errors.push(format!("{prov}/{model}: {reason}"));
            }
        }
    }
    let Some((idx, first)) = chosen else {
        return Err(format!(
            "AUTO AI probó {} modelo(s) y ninguno respondió: {}",
            tried_errors.len(),
            tried_errors.join("; ")
        ));
    };
    let mut targets = vec![first];
    for c in ranked.iter().skip(idx + 1) {
        if targets.len() >= 3 {
            break;
        }
        targets.push((c.model.provider.clone(), c.model.info.id.clone()));
    }
    Ok(targets)
}

async fn auto_select_handler(State(st): State<St>, Json(b): Json<RankBody>) -> ApiResult {
    let mode = parse_mode(b.mode.as_deref().unwrap_or("auto"));
    let allow_paid = b.allow_paid.unwrap_or(false);
    match auto_targets(&st, mode, allow_paid, "Selección automática").await {
        Ok(targets) => {
            let (provider, model) = targets[0].clone();
            let fallbacks: Vec<Value> = targets
                .iter()
                .skip(1)
                .map(|(p, m)| json!({"provider": p, "model": m}))
                .collect();
            Ok(Json(json!({
                "selected": {"provider": provider, "model": model},
                "tested": true, "fallbacks": fallbacks
            })))
        }
        Err(msg) => Err(bad(&msg)),
    }
}

async fn auto_selected(State(st): State<St>) -> ApiResult {
    let saved = st.db.lock().unwrap().get_setting("auto_selected")?;
    let selected = saved.and_then(|v| {
        let (provider, model) = v.split_once('\u{0}')?;
        Some(json!({"provider": provider, "model": model}))
    });
    Ok(Json(json!({"selected": selected})))
}

// ---------- chat ----------

#[derive(Deserialize)]
struct ChatBody {
    conversation_id: Option<String>,
    project_id: Option<String>,
    /// "auto" elige y prueba modelos según `mode`.
    provider: String,
    model: Option<String>,
    mode: Option<String>,
    allow_paid: Option<bool>,
    message: String,
    /// Regenera: elimina la última respuesta y vuelve a pedirla.
    regenerate: Option<bool>,
    /// Edita: borra este mensaje y los posteriores antes de añadir el texto nuevo.
    edit_from: Option<String>,
}

fn ev(name: &str, data: Value) -> Event {
    Event::default().event(name).data(data.to_string())
}

async fn chat(
    State(st): State<St>,
    Json(b): Json<ChatBody>,
) -> ApiResult<Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>>> {
    if b.message.trim().is_empty() && !b.regenerate.unwrap_or(false) {
        return Err(bad("el mensaje está vacío"));
    }
    let conv = {
        let db = st.db.lock().unwrap();
        let conv = match &b.conversation_id {
            Some(id) => db.get_conversation(id)?,
            None => db.create_conversation(
                &b.message.chars().take(48).collect::<String>(),
                b.project_id.as_deref(),
            )?,
        };
        if let Some(mid) = &b.edit_from {
            db.truncate_from_message(&conv.id, mid)?;
        }
        if b.regenerate.unwrap_or(false) {
            db.delete_last_assistant_message(&conv.id)?;
        } else {
            db.add_message(&conv.id, "user", &b.message, None, None)?;
        }
        conv
    };
    let history: Vec<ChatMessage> = st
        .db
        .lock()
        .unwrap()
        .list_messages(&conv.id)?
        .into_iter()
        .map(|m| ChatMessage {
            role: m.role,
            content: m.content,
        })
        .collect();

    let targets: Vec<(String, String)> = if b.provider == "auto" {
        let mode = parse_mode(b.mode.as_deref().unwrap_or("auto"));
        let allow_paid = b.allow_paid.unwrap_or(false);
        match auto_targets(&st, mode, allow_paid, &format!("Chat: {}", conv.title)).await {
            Ok(t) => t,
            Err(msg) => return Err(bad(&msg)),
        }
    } else {
        vec![(
            b.provider.clone(),
            b.model.clone().ok_or_else(|| bad("falta el modelo"))?,
        )]
    };

    let owner_id = format!("chat-{}", uuid::Uuid::new_v4());
    let title: String = conv.title.chars().take(40).collect();
    let is_auto = b.provider == "auto";

    let token = CancellationToken::new();
    st.chats
        .lock()
        .unwrap()
        .insert(conv.id.clone(), token.clone());
    let (tx, rx) = mpsc::unbounded_channel::<Event>();
    let cid = conv.id.clone();
    tokio::spawn(async move {
        let _ = tx.send(ev("meta", json!({"conversation_id": cid})));
        let mut text = String::new();
        let mut last_err = String::from("sin modelos usables");
        let mut used: Option<(String, String)> = None;
        // Motivo por el que se cambia de modelo (se anuncia cuando el siguiente arranca bien).
        let mut pending_switch: Option<(String, String)> = None;
        'targets: for (prov, model) in &targets {
            let key = agent_key(prov, model);
            let model_free = st
                .db
                .lock()
                .unwrap()
                .list_models(Some(prov))
                .ok()
                .and_then(|models| models.into_iter().find(|m| m.name == *model))
                .and_then(|m| m.is_free);
            if spec_for(&st, prov)
                .map(|s| opencode_free_external_blocked(&s, model, model_free))
                .unwrap_or(false)
            {
                last_err =
                    "OpenCode bloquea sus modelos gratuitos para clientes externos (HTTP 403)."
                        .into();
                pending_switch = Some((key, last_err.clone()));
                continue 'targets;
            }
            match st
                .agents
                .reserve(&key, "chat", &owner_id, &format!("Chat: {title}"))
            {
                Ok(_) => {}
                Err(e @ (HimikoError::Conflict(_) | HimikoError::RateLimited(_))) => {
                    last_err = e.to_string();
                    pending_switch = Some((key.clone(), last_err.clone()));
                    continue 'targets;
                }
                Err(e) => {
                    last_err = e.to_string();
                    break 'targets;
                }
            }
            let mut provider_usage: Option<(u64, u64)> = None;
            let attempt: himiko_core::Result<()> = async {
                let spec = spec_for(&st, prov)?;
                if let Some((from_key, reason)) = pending_switch.take() {
                    let _ = tx.send(ev(
                        "switch",
                        json!({"from": from_key, "to": key, "reason": reason}),
                    ));
                }
                let _ = tx.send(ev("model", json!({"provider": prov, "model": model})));
                if prov == opencode_local::PROVIDER_ID {
                    let _ = opencode_local::generate(&st, model, &cid, &history, &token, |delta| {
                        text.push_str(delta);
                        tx.send(ev("delta", json!({"t": delta}))).is_ok()
                    })
                    .await?;
                    return Ok(());
                }
                let (key_secret, key_id) = key_for(&st, &spec)?;
                let req =
                    ai_providers::build_chat_request(&spec, &key_secret, model, &history, true);
                let r = net::stream_lines_with_headers(
                    &st.http,
                    &req,
                    &token,
                    |headers| record_quota(&st, prov, 200, headers),
                    |line| {
                        if let Some(u) = ai_providers::parse_stream_usage(spec.protocol, line) {
                            provider_usage = Some(u);
                        }
                        if let Some(t) = ai_providers::parse_stream_line(spec.protocol, line) {
                            text.push_str(&t);
                            if tx.send(ev("delta", json!({"t": t}))).is_err() {
                                token.cancel();
                                return false;
                            }
                        }
                        true
                    },
                )
                .await;
                if let (Err(HimikoError::Http { status, .. }), Some(id)) = (&r, key_id) {
                    if *status == 401 || *status == 403 {
                        let _ = st.db.lock().unwrap().set_key_status(&id, false);
                    }
                }
                r
            }
            .await;
            match attempt {
                Ok(()) => {
                    let _ = st.agents.clear_status(&key);
                    match provider_usage {
                        Some((i, o)) => record_provider_usage(&st, prov, model, i, o),
                        None => {
                            let input: String = history
                                .iter()
                                .map(|m| m.content.as_str())
                                .collect::<Vec<_>>()
                                .join("\n");
                            record_estimated_usage(&st, prov, model, &input, &text);
                        }
                    }
                    let _ = st.agents.release(&key, Some(&owner_id), false);
                    used = Some((prov.clone(), model.clone()));
                    break 'targets;
                }
                Err(HimikoError::Cancelled) => {
                    let _ = st.agents.release(&key, Some(&owner_id), false);
                    used = Some((prov.clone(), model.clone()));
                    last_err = "cancelado".into();
                    break 'targets;
                }
                Err(e) => {
                    let _ = st.agents.release(&key, Some(&owner_id), false);
                    last_err = match &e {
                        HimikoError::Http { status, .. } => {
                            format!("el proveedor respondió HTTP {status}")
                        }
                        other => other.to_string(),
                    };
                    note_failure(&st, prov, model, &e);
                    pending_switch = Some((key.clone(), last_err.clone()));
                    // Solo se pasa al siguiente modelo si aún no se emitió texto (seguro de repetir).
                    if !is_auto || !auto_ai::can_fallback(text.is_empty(), true) {
                        if !text.is_empty() {
                            used = Some((prov.clone(), model.clone()));
                        }
                        break 'targets;
                    }
                }
            }
        }
        if !text.is_empty() {
            let (p, m) = used.clone().unwrap_or_default();
            let _ = st
                .db
                .lock()
                .unwrap()
                .add_message(&cid, "assistant", &text, Some(&p), Some(&m));
        }
        match (&used, token.is_cancelled()) {
            (Some(_), true) => {
                let _ = tx.send(ev("done", json!({"cancelled": true})));
            }
            (Some(_), false) => {
                let _ = tx.send(ev("done", json!({"cancelled": false})));
            }
            _ => {
                let _ = tx.send(ev(
                    "error",
                    json!({"message": format!("No se pudo completar la respuesta: {last_err}")}),
                ));
            }
        }
        st.chats.lock().unwrap().remove(&cid);
    });
    let stream =
        futures_util::stream::unfold(
            rx,
            |mut rx| async move { rx.recv().await.map(|e| (Ok(e), rx)) },
        );
    Ok(Sse::new(stream).keep_alive(KeepAlive::default()))
}

async fn cancel_chat(State(st): State<St>, Path(id): Path<String>) -> ApiResult {
    if let Some(t) = st.chats.lock().unwrap().get(&id) {
        t.cancel();
    }
    Ok(Json(json!({"ok":true})))
}

#[derive(Deserialize)]
struct SearchQuery {
    q: Option<String>,
}
async fn conversations(State(st): State<St>, Query(q): Query<SearchQuery>) -> ApiResult {
    Ok(Json(json!(st.db.lock().unwrap().list_conversations(
        q.q.as_deref().filter(|s| !s.is_empty())
    )?)))
}
async fn conversation(State(st): State<St>, Path(id): Path<String>) -> ApiResult {
    let db = st.db.lock().unwrap();
    Ok(Json(
        json!({"conversation": db.get_conversation(&id)?, "messages": db.list_messages(&id)?}),
    ))
}
async fn rename_conv(
    State(st): State<St>,
    Path(id): Path<String>,
    Json(b): Json<Value>,
) -> ApiResult {
    st.db
        .lock()
        .unwrap()
        .rename_conversation(&id, b["title"].as_str().ok_or_else(|| bad("falta title"))?)?;
    Ok(Json(json!({"ok":true})))
}
async fn del_conv(State(st): State<St>, Path(id): Path<String>) -> ApiResult {
    st.db.lock().unwrap().delete_conversation(&id)?;
    Ok(Json(json!({"ok":true})))
}

// ---------- AI Team ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Agent {
    #[serde(default)]
    name: String,
    #[serde(default)]
    role: String,
    /// Vacío o `"auto"` = el servidor elige un modelo verificado según el rol del agente.
    #[serde(default)]
    provider: String,
    #[serde(default)]
    model: String,
}
#[derive(Deserialize)]
struct TeamBody {
    #[serde(default)]
    task: String,
    #[serde(default)]
    agents: Vec<Agent>,
    /// Si se indica, reanuda la ejecución guardada sin repetir los pasos ya completados.
    run_id: Option<String>,
    /// Solo con autorización explícita se pueden elegir modelos de pago como respaldo.
    allow_paid: Option<bool>,
}

fn is_auto_agent(a: &Agent) -> bool {
    let provider = a.provider.trim();
    let model = a.model.trim();
    provider.is_empty()
        || model.is_empty()
        || provider.eq_ignore_ascii_case("auto")
        || model.eq_ignore_ascii_case("auto")
        || model == "*"
}

/// Modo de selección automática según el rol/nombre del agente del equipo.
fn agent_mode(a: &Agent) -> auto_ai::Mode {
    let s = format!("{} {}", a.role, a.name).to_lowercase();
    if s.contains("plan") || s.contains("arquitect") || s.contains("diseñ") || s.contains("design")
    {
        auto_ai::Mode::BestQuality
    } else if s.contains("ejecut")
        || s.contains("code")
        || s.contains("código")
        || s.contains("codigo")
        || s.contains("program")
        || s.contains("implement")
        || s.contains("desarroll")
    {
        auto_ai::Mode::Coding
    } else if s.contains("revis")
        || s.contains("review")
        || s.contains("verific")
        || s.contains("audit")
        || s.contains("analiz")
        || s.contains("análisis")
    {
        auto_ai::Mode::Reasoning
    } else {
        auto_ai::Mode::Auto
    }
}

/// Rellena los agentes sin proveedor/modelo con el mejor modelo verificado y libre según su rol.
fn resolve_agents(st: &St, agents: &mut [Agent], allow_paid: bool) -> himiko_core::Result<()> {
    if !agents.iter().any(is_auto_agent) {
        return Ok(());
    }
    let cands = candidates(st)?;
    for a in agents.iter_mut() {
        if !is_auto_agent(a) {
            continue;
        }
        let mode = agent_mode(a);
        let mut ranked = auto_ai::rank(&cands, mode, allow_paid);
        if ranked.is_empty() && mode != auto_ai::Mode::Auto {
            ranked = auto_ai::rank(&cands, auto_ai::Mode::Auto, allow_paid);
        }
        let Some(chosen) = ranked.first() else {
            return Err(HimikoError::Invalid(format!(
                "no hay modelos verificados y disponibles para {} ({}). Escanea proveedores y prueba modelos{}.",
                a.name,
                a.role,
                if allow_paid {
                    ""
                } else {
                    " gratis o autoriza los de pago"
                },
            )));
        };
        a.provider = chosen.model.provider.clone();
        a.model = chosen.model.info.id.clone();
    }
    Ok(())
}

fn error_status(e: &HimikoError) -> u16 {
    match e {
        HimikoError::Http { status, .. } => *status,
        HimikoError::Conflict(_) => 409,
        HimikoError::RateLimited(_) => 429,
        HimikoError::Security(_) => 403,
        HimikoError::Network(_) => 502,
        HimikoError::NotFound(_) => 404,
        _ => 400,
    }
}

/// Equipo secuencial: cada agente ve la tarea y el trabajo de los anteriores. Cada paso se guarda
/// como checkpoint en `team_runs`; si un modelo falla u está ocupado se prueba un respaldo.
async fn team(State(st): State<St>, Json(b): Json<TeamBody>) -> ApiResult {
    let body_paid = b.allow_paid.unwrap_or(false);
    let (run_id, task, mut agents, allow_paid, mut steps, mut prior, start_step): (
        String,
        String,
        Vec<Agent>,
        bool,
        Vec<Value>,
        String,
        usize,
    ) = if let Some(rid) = &b.run_id {
        let run = st.db.lock().unwrap().get_team_run(rid)?;
        let cp: Value = run
            .checkpoint_json
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_else(|| json!({}));
        let steps = cp["steps"].as_array().cloned().unwrap_or_default();
        if run.status == "completed" {
            return Ok(Json(json!(steps)));
        }
        // Al reanudar mandan los agentes y la autorización de pago guardados en el checkpoint.
        let mut agents: Vec<Agent> = cp
            .get("agents")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        if agents.is_empty() {
            agents = b.agents.clone();
        }
        if agents.is_empty() || agents.len() > 6 {
            return Err(bad("el equipo necesita entre 1 y 6 agentes"));
        }
        let task = if run.task.trim().is_empty() {
            b.task.clone()
        } else {
            run.task.clone()
        };
        if task.trim().is_empty() {
            return Err(bad("la tarea está vacía"));
        }
        let allow_paid = cp
            .get("allow_paid")
            .and_then(Value::as_bool)
            .unwrap_or(body_paid);
        let start = (run.current_step as usize).min(steps.len().max(run.current_step as usize));
        (
            run.id,
            task,
            agents,
            allow_paid,
            steps,
            cp["prior"].as_str().unwrap_or("").to_string(),
            start,
        )
    } else {
        if b.agents.is_empty() || b.agents.len() > 6 {
            return Err(bad("el equipo necesita entre 1 y 6 agentes"));
        }
        if b.task.trim().is_empty() {
            return Err(bad("la tarea está vacía"));
        }
        let mut agents = b.agents.clone();
        resolve_agents(&st, &mut agents, body_paid)?;
        let id = st.db.lock().unwrap().create_team_run(&b.task)?;
        let cp = json!({"steps": [], "prior": "", "agents": agents, "allow_paid": body_paid});
        st.db.lock().unwrap().update_team_run(
            &id,
            "running",
            None,
            None,
            0,
            Some(&cp.to_string()),
            None,
        )?;
        (
            id,
            b.task.clone(),
            agents,
            body_paid,
            vec![],
            String::new(),
            0,
        )
    };

    if agents.is_empty() || agents.len() > 6 {
        return Err(bad("el equipo necesita entre 1 y 6 agentes"));
    }
    if task.trim().is_empty() {
        return Err(bad("la tarea está vacía"));
    }
    // Los checkpoints antiguos podían guardar agentes en modo automático sin resolver.
    resolve_agents(&st, &mut agents, allow_paid)?;

    for (idx, a) in agents.iter().enumerate().skip(start_step) {
        let mut prompt = format!(
            "Eres {} en un equipo de IA. Tu rol: {}.\n\nTarea del usuario:\n{}",
            a.name, a.role, task
        );
        if !prior.is_empty() {
            prompt.push_str(&format!("\n\nTrabajo de los compañeros hasta ahora:\n{prior}\n\nAporta tu parte sin repetir lo ya hecho."));
        }
        let msgs = [ChatMessage {
            role: "user".into(),
            content: prompt,
        }];
        // Objetivo principal del agente y, como respaldo, modelos verificados respetando
        // la autorización de pago (sin `allow_paid` solo se usan modelos gratuitos).
        let mut targets = vec![(a.provider.clone(), a.model.clone())];
        if let Ok(cands) = candidates(&st) {
            for c in auto_ai::rank(&cands, auto_ai::Mode::Auto, allow_paid)
                .into_iter()
                .take(3)
            {
                let t = (c.model.provider.clone(), c.model.info.id.clone());
                if !targets.contains(&t) {
                    targets.push(t);
                }
            }
        }
        let owner_id = format!("team-{run_id}-{idx}-{}", uuid::Uuid::new_v4());
        let mut last_err: Option<HimikoError> = None;
        let mut switched_from: Option<String> = None;
        let mut done = false;
        for (prov, model) in &targets {
            let key = agent_key(prov, model);
            match st
                .agents
                .reserve(&key, "team", &owner_id, &format!("Equipo: {}", a.name))
            {
                Ok(_) => {}
                Err(e @ (HimikoError::Conflict(_) | HimikoError::RateLimited(_))) => {
                    switched_from = Some(key);
                    last_err = Some(e);
                    continue;
                }
                Err(e) => {
                    last_err = Some(e);
                    break;
                }
            }
            match complete(&st, prov, model, &msgs).await {
                Ok((text, ms)) => {
                    let _ = st.agents.clear_status(&key);
                    let _ = st.agents.release(&key, Some(&owner_id), false);
                    prior.push_str(&format!("\n--- {} ({}) ---\n{}\n", a.name, a.role, text));
                    steps.push(json!({
                        "agent": a.name, "role": a.role, "text": text, "latency_ms": ms,
                        "provider": prov, "model": model, "run_id": run_id,
                        "switched_from": switched_from
                    }));
                    let cp = json!({"steps": steps, "prior": prior, "last_provider": prov, "last_model": model, "agents": agents, "allow_paid": allow_paid});
                    st.db.lock().unwrap().update_team_run(
                        &run_id,
                        "running",
                        Some(prov),
                        Some(model),
                        (idx + 1) as u32,
                        Some(&cp.to_string()),
                        None,
                    )?;
                    done = true;
                    break;
                }
                Err(e) => {
                    let _ = st.agents.release(&key, Some(&owner_id), false);
                    note_failure(&st, prov, model, &e);
                    switched_from = Some(key);
                    last_err = Some(e);
                }
            }
        }
        if !done {
            let e = last_err.unwrap_or_else(|| HimikoError::Invalid("sin modelos".into()));
            let status = error_status(&e);
            let msg = e.to_string();
            steps.push(json!({
                "agent": a.name, "role": a.role, "error": status, "message": msg,
                "run_id": run_id, "switched_from": switched_from
            }));
            let cp = json!({"steps": steps[..steps.len() - 1], "prior": prior, "agents": agents, "allow_paid": allow_paid});
            st.db.lock().unwrap().update_team_run(
                &run_id,
                "failed",
                None,
                None,
                idx as u32,
                Some(&cp.to_string()),
                Some(&msg),
            )?;
            break;
        }
    }
    // Si se completaron todos los agentes, el run queda terminado y no se repetirá.
    let completed = steps.len() >= agents.len() && steps.iter().all(|s| s.get("error").is_none());
    if completed {
        st.db.lock().unwrap().update_team_run(
            &run_id,
            "completed",
            None,
            None,
            agents.len() as u32,
            None,
            None,
        )?;
    }
    Ok(Json(json!(steps)))
}

/// Orígenes que pueden llamar a la API desde un navegador/WebView: la propia app Tauri
/// (Android/Windows usan `http://tauri.localhost`; el resto `tauri://localhost`) y el servidor de
/// desarrollo de Next.js. Se pueden añadir más con `HIMIKO_ALLOWED_ORIGINS` (separados por comas).
/// Ya no se acepta cualquier origen: antes `permissive()` dejaba que cualquier web o app llamara a la API.
fn allowed_origins() -> Vec<axum::http::HeaderValue> {
    let mut v: Vec<String> = [
        "http://tauri.localhost",
        "https://tauri.localhost",
        "tauri://localhost",
        "http://localhost:3000",
        "http://127.0.0.1:3000",
    ]
    .map(String::from)
    .to_vec();
    if let Ok(extra) = std::env::var("HIMIKO_ALLOWED_ORIGINS") {
        v.extend(
            extra
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
        );
    }
    v.iter().filter_map(|o| o.parse().ok()).collect()
}

fn ct_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Exige la cabecera `x-himiko-token` en toda la API salvo `/api/health` y las preflight CORS.
async fn require_token(
    token: Arc<String>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let public = req.method() == axum::http::Method::OPTIONS || req.uri().path() == "/api/health";
    let ok = public
        || req
            .headers()
            .get("x-himiko-token")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| ct_eq(v, &token));
    if ok {
        next.run(req).await
    } else {
        (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "token de API ausente o inválido" })),
        )
            .into_response()
    }
}

fn build_router(state: St, token: Option<String>) -> Router {
    let cors = tower_http::cors::CorsLayer::new()
        .allow_origin(allowed_origins())
        .allow_methods([
            axum::http::Method::GET,
            axum::http::Method::POST,
            axum::http::Method::PUT,
            axum::http::Method::PATCH,
            axum::http::Method::DELETE,
            axum::http::Method::OPTIONS,
        ])
        .allow_headers([
            axum::http::header::CONTENT_TYPE,
            axum::http::HeaderName::from_static("x-himiko-token"),
        ]);
    let app = Router::new()
        .route("/api/health", get(health))
        .route("/api/stats", get(stats))
        .route("/api/providers", get(providers))
        .route("/api/opencode-local/status", get(opencode_local::status))
        .route("/api/opencode-local/connect", post(opencode_local::connect))
        .route("/api/opencode-local/models", post(opencode_local::models))
        .route("/api/providers/custom", post(add_custom))
        .route("/api/providers/custom/:id", delete(del_custom))
        .route("/api/keys", get(list_keys).post(add_key))
        .route("/api/keys/:id", delete(del_key))
        .route("/api/keys/:id/check", post(check_key))
        .route("/api/models", get(list_models))
        .route("/api/models/scan", post(scan_models))
        .route("/api/models/discover", post(discover_models))
        .route("/api/models/add", post(add_model))
        .route("/api/models/favorite", post(toggle_fav))
        .route("/api/models/check", post(check_model))
        .route("/api/auto/rank", post(auto_rank))
        .route("/api/auto/select", post(auto_select_handler))
        .route("/api/auto/selected", get(auto_selected))
        .route("/api/chat", post(chat))
        .route("/api/chat/:id/cancel", post(cancel_chat))
        .route("/api/conversations", get(conversations))
        .route(
            "/api/conversations/:id",
            get(conversation).patch(rename_conv).delete(del_conv),
        )
        .route("/api/team", post(team))
        .merge(agents::routes())
        .merge(projects::routes())
        .merge(remote::routes())
        .with_state(state);
    // La autenticación va dentro de CORS: así hasta las respuestas 401 llevan cabeceras CORS.
    let app = match token {
        Some(t) => {
            let t = Arc::new(t);
            app.layer(axum::middleware::from_fn(
                move |req: axum::extract::Request, next: axum::middleware::Next| {
                    require_token(t.clone(), req, next)
                },
            ))
        }
        None => app,
    };
    app.layer(cors)
}

/// Router sin token (pruebas, escritorio y desarrollo local). El CORS sigue restringido.
pub fn router(state: St) -> Router {
    build_router(state, None)
}

/// Router protegido: toda la API exige `x-himiko-token`. Es el que usa la app Android/Tauri,
/// porque en Android cualquier otra app del teléfono puede llegar a `127.0.0.1`.
pub fn secured_router(state: St, token: String) -> Router {
    build_router(state, Some(token))
}

#[cfg(test)]
mod routing_policy_tests {
    use super::*;

    #[test]
    fn opencode_free_catalog_models_are_informational_for_external_clients() {
        let open_code = ProviderSpec {
            id: "opencode".into(),
            name: "OpenCode".into(),
            base_url: "https://opencode.ai/inference/openai/v1".into(),
            protocol: Protocol::OpenAiCompat,
            key_required: true,
        };
        assert!(opencode_free_external_blocked(
            &open_code,
            "deepseek-v4.1-flash-free",
            Some(true)
        ));
        assert!(externally_routable(&open_code, "paid-model", Some(false)));
        let open_code_paid = ProviderSpec {
            base_url: "https://opencode.ai/inference/openai/v1".into(),
            ..open_code
        };
        assert!(externally_routable(
            &open_code_paid,
            "paid-model",
            Some(false)
        ));
    }
}

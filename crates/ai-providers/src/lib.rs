//! Adaptadores de proveedores de IA. Cada adaptador construye la petición HTTP y
//! analiza la respuesta; la red la ejecuta otra capa, así todo es verificable sin credenciales.
use himiko_core::{HimikoError, HttpRequest, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Protocol {
    OpenAiCompat,
    Anthropic,
    Gemini,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderSpec {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub protocol: Protocol,
    pub key_required: bool,
}

impl ProviderSpec {
    /// Proveedor local: Ollama o un endpoint propio que apunta a este dispositivo.
    pub fn is_local(&self) -> bool {
        let u = self.base_url.to_ascii_lowercase();
        self.id != "opencode-local"
            && (self.id == "ollama"
                || u.contains("://localhost")
                || u.contains("://127.0.0.1")
                || u.contains("://[::1]"))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

/// Clasificación honesta del coste de un modelo, siempre basada en un dato del proveedor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PriceKind {
    Free,
    /// Gratuito con límites de uso que el proveedor no detalla en su catálogo (p. ej. sufijo `:free`).
    FreeLimited,
    FreeTrial,
    Paid,
    #[default]
    Unknown,
}

impl PriceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            PriceKind::Free => "free",
            PriceKind::FreeLimited => "free_limited",
            PriceKind::FreeTrial => "free_trial",
            PriceKind::Paid => "paid",
            PriceKind::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    /// `None` = el proveedor no lo informa (desconocido); nunca se supone.
    pub is_free: Option<bool>,
    pub context_length: Option<u64>,
    #[serde(default)]
    pub price_kind: PriceKind,
    /// Qué dato del catálogo justifica la clasificación; `None` si es desconocida.
    pub pricing_basis: Option<String>,
    /// Límites conocidos del plan gratuito, tal como los publica el proveedor.
    pub limits_note: Option<String>,
    pub requires_subscription: bool,
    pub source: Option<String>,
}

impl ModelInfo {
    /// Modelo con precio desconocido (útil en pruebas y adaptadores sin datos de precio).
    pub fn unknown(id: &str) -> Self {
        Self {
            id: id.into(),
            is_free: None,
            context_length: None,
            price_kind: PriceKind::Unknown,
            pricing_basis: None,
            limits_note: None,
            requires_subscription: false,
            source: None,
        }
    }
}

fn spec(id: &str, name: &str, url: &str, protocol: Protocol, key_required: bool) -> ProviderSpec {
    ProviderSpec {
        id: id.into(),
        name: name.into(),
        base_url: url.into(),
        protocol,
        key_required,
    }
}

/// Catálogo de proveedores con endpoints públicos documentados. Los usuarios pueden añadir otros.
pub fn catalog() -> Vec<ProviderSpec> {
    use Protocol::*;
    vec![
        spec(
            "openai",
            "OpenAI",
            "https://api.openai.com/v1",
            OpenAiCompat,
            true,
        ),
        spec(
            "anthropic",
            "Anthropic Claude",
            "https://api.anthropic.com/v1",
            Anthropic,
            true,
        ),
        spec(
            "gemini",
            "Google Gemini",
            "https://generativelanguage.googleapis.com/v1beta",
            Gemini,
            true,
        ),
        spec(
            "deepseek",
            "DeepSeek",
            "https://api.deepseek.com",
            OpenAiCompat,
            true,
        ),
        spec(
            "xiaomi-mimo",
            "Xiaomi MiMo API",
            "https://api.xiaomimimo.com/v1",
            OpenAiCompat,
            true,
        ),
        spec(
            "qwen",
            "Qwen (DashScope)",
            "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
            OpenAiCompat,
            true,
        ),
        spec(
            "mistral",
            "Mistral",
            "https://api.mistral.ai/v1",
            OpenAiCompat,
            true,
        ),
        spec(
            "groq",
            "Groq",
            "https://api.groq.com/openai/v1",
            OpenAiCompat,
            true,
        ),
        spec(
            "cerebras",
            "Cerebras",
            "https://api.cerebras.ai/v1",
            OpenAiCompat,
            true,
        ),
        spec(
            "openrouter",
            "OpenRouter",
            "https://openrouter.ai/api/v1",
            OpenAiCompat,
            true,
        ),
        spec(
            "together",
            "Together AI",
            "https://api.together.xyz/v1",
            OpenAiCompat,
            true,
        ),
        spec(
            "fireworks",
            "Fireworks AI",
            "https://api.fireworks.ai/inference/v1",
            OpenAiCompat,
            true,
        ),
        spec(
            "cohere",
            "Cohere",
            "https://api.cohere.ai/compatibility/v1",
            OpenAiCompat,
            true,
        ),
        spec(
            "huggingface",
            "Hugging Face",
            "https://router.huggingface.co/v1",
            OpenAiCompat,
            true,
        ),
        spec(
            "nvidia",
            "NVIDIA NIM",
            "https://integrate.api.nvidia.com/v1",
            OpenAiCompat,
            true,
        ),
        spec(
            "sambanova",
            "SambaNova",
            "https://api.sambanova.ai/v1",
            OpenAiCompat,
            true,
        ),
        spec(
            "github",
            "GitHub Models",
            "https://models.github.ai/inference",
            OpenAiCompat,
            true,
        ),
        spec(
            "ollama",
            "Ollama (local)",
            "http://localhost:11434/v1",
            OpenAiCompat,
            false,
        ),
    ]
}

fn req(
    method: &str,
    url: String,
    headers: Vec<(&str, String)>,
    body: Option<Value>,
) -> HttpRequest {
    HttpRequest {
        method: method.into(),
        url,
        headers: headers
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect(),
        body: body.map(|b| b.to_string()),
    }
}

pub fn build_models_request(p: &ProviderSpec, key: &str) -> HttpRequest {
    // OpenCode publica su catálogo de inferencia en `/inference/v1/models`,
    // mientras que las solicitudes de chat usan `/inference/openai/v1`.
    let url = opencode_models_url(&p.base_url).unwrap_or_else(|| format!("{}/models", p.base_url));
    match p.protocol {
        Protocol::OpenAiCompat => req("GET", url, auth_headers(p, key), None),
        Protocol::Anthropic => req(
            "GET",
            url,
            vec![
                ("x-api-key", key.into()),
                ("anthropic-version", "2023-06-01".into()),
            ],
            None,
        ),
        Protocol::Gemini => req("GET", url, vec![("x-goog-api-key", key.into())], None),
    }
}

fn opencode_models_url(base_url: &str) -> Option<String> {
    let (scheme, rest) = base_url.split_once("://")?;
    let host = rest.split('/').next()?;
    if host.eq_ignore_ascii_case("opencode.ai") {
        Some(format!("{scheme}://{host}/inference/v1/models"))
    } else {
        None
    }
}

fn bearer(p: &ProviderSpec, key: &str) -> Vec<(&'static str, String)> {
    if p.key_required {
        vec![("Authorization", format!("Bearer {key}"))]
    } else {
        vec![]
    }
}

fn auth_headers(p: &ProviderSpec, key: &str) -> Vec<(&'static str, String)> {
    if p.id == "xiaomi-mimo" {
        vec![("api-key", key.into())]
    } else {
        bearer(p, key)
    }
}

pub fn build_chat_request(
    p: &ProviderSpec,
    key: &str,
    model: &str,
    msgs: &[ChatMessage],
    stream: bool,
) -> HttpRequest {
    match p.protocol {
        Protocol::OpenAiCompat => {
            let mut h = auth_headers(p, key);
            h.push(("Content-Type", "application/json".into()));
            req(
                "POST",
                format!("{}/chat/completions", p.base_url),
                h,
                Some(json!({ "model": model, "messages": msgs, "stream": stream })),
            )
        }
        Protocol::Anthropic => {
            let system: Vec<&str> = msgs
                .iter()
                .filter(|m| m.role == "system")
                .map(|m| m.content.as_str())
                .collect();
            let rest: Vec<&ChatMessage> = msgs.iter().filter(|m| m.role != "system").collect();
            let mut body =
                json!({ "model": model, "max_tokens": 4096, "messages": rest, "stream": stream });
            if !system.is_empty() {
                body["system"] = json!(system.join("\n"));
            }
            req(
                "POST",
                format!("{}/messages", p.base_url),
                vec![
                    ("x-api-key", key.into()),
                    ("anthropic-version", "2023-06-01".into()),
                    ("Content-Type", "application/json".into()),
                ],
                Some(body),
            )
        }
        Protocol::Gemini => {
            let contents: Vec<Value> = msgs.iter().filter(|m| m.role != "system").map(|m| {
                json!({ "role": if m.role == "assistant" { "model" } else { "user" }, "parts": [{ "text": m.content }] })
            }).collect();
            let action = if stream {
                "streamGenerateContent?alt=sse"
            } else {
                "generateContent"
            };
            req(
                "POST",
                format!("{}/models/{}:{}", p.base_url, model, action),
                vec![
                    ("x-goog-api-key", key.into()),
                    ("Content-Type", "application/json".into()),
                ],
                Some(json!({ "contents": contents })),
            )
        }
    }
}

fn parse_json(s: &str) -> Result<Value> {
    serde_json::from_str(s).map_err(|e| HimikoError::NotFound(format!("JSON inválido: {e}")))
}

pub fn parse_chat_response(protocol: Protocol, body: &str) -> Result<String> {
    let v = parse_json(body)?;
    let text = match protocol {
        Protocol::OpenAiCompat => v.pointer("/choices/0/message/content"),
        Protocol::Anthropic => v.pointer("/content/0/text"),
        Protocol::Gemini => v.pointer("/candidates/0/content/parts/0/text"),
    };
    text.and_then(Value::as_str)
        .map(String::from)
        .ok_or_else(|| HimikoError::NotFound("respuesta sin texto".into()))
}

/// Extrae el fragmento de texto de una línea SSE; `None` si la línea no aporta texto.
pub fn parse_stream_line(protocol: Protocol, line: &str) -> Option<String> {
    let data = line.strip_prefix("data:")?.trim();
    if data == "[DONE]" || data.is_empty() {
        return None;
    }
    let v: Value = serde_json::from_str(data).ok()?;
    let t = match protocol {
        Protocol::OpenAiCompat => v.pointer("/choices/0/delta/content"),
        Protocol::Anthropic => v.pointer("/delta/text"),
        Protocol::Gemini => v.pointer("/candidates/0/content/parts/0/text"),
    };
    t.and_then(Value::as_str).map(String::from)
}

pub fn parse_models(protocol: Protocol, body: &str) -> Result<Vec<ModelInfo>> {
    let v = parse_json(body)?;
    let out = match protocol {
        Protocol::Gemini => v["models"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|m| ModelInfo {
                id: m["name"]
                    .as_str()
                    .unwrap_or_default()
                    .trim_start_matches("models/")
                    .to_string(),
                is_free: None,
                context_length: m["inputTokenLimit"].as_u64(),
                price_kind: PriceKind::Unknown,
                pricing_basis: None,
                limits_note: None,
                requires_subscription: false,
                source: None,
            })
            .collect(),
        _ => v["data"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|m| {
                let id = m["id"].as_str().unwrap_or_default().to_string();
                let price = |legacy: &str, current: &str| {
                    m.pointer(&format!("/pricing/{legacy}"))
                        .and_then(|v| v.as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| v.as_f64()))
                        .or_else(|| m.pointer(current).and_then(Value::as_f64))
                };
                let (is_free, price_kind, pricing_basis, limits_note) =
                    match (
                        price("prompt", "/cost/text/input/price"),
                        price("completion", "/cost/text/output/price"),
                    ) {
                        (Some(a), Some(b)) if a == 0.0 && b == 0.0 => (
                            Some(true),
                            PriceKind::Free,
                            Some("catálogo del proveedor: precio 0 por token".into()),
                            None,
                        ),
                        (Some(a), Some(b)) if a > 0.0 || b > 0.0 => (
                            Some(false),
                            PriceKind::Paid,
                            Some("catálogo del proveedor: precio por token mayor que 0".into()),
                            None,
                        ),
                        _ if id.ends_with(":free") => (
                            Some(true),
                            PriceKind::FreeLimited,
                            Some("el id del modelo termina en :free".into()),
                            Some("Gratuito con límites que el catálogo no detalla; pueden cambiar o agotarse.".into()),
                        ),
                        _ => (None, PriceKind::Unknown, None, None),
                    };
                ModelInfo {
                    id,
                    is_free,
                    context_length: m["context_length"].as_u64().or_else(|| m.pointer("/limit/context").and_then(Value::as_u64)),
                    price_kind,
                    pricing_basis,
                    limits_note,
                    requires_subscription: false,
                    source: None,
                }
            })
            .collect(),
    };
    Ok(out)
}

/// Extrae el consumo (tokens de entrada y salida) que el proveedor devuelva en su respuesta.
/// `None` si no lo informa: nunca se inventa una cifra del proveedor.
pub fn parse_usage(protocol: Protocol, body: &str) -> Option<(u64, u64)> {
    let v: Value = serde_json::from_str(body).ok()?;
    let (a, b) = match protocol {
        Protocol::OpenAiCompat => (
            v.pointer("/usage/prompt_tokens")?.as_u64()?,
            v.pointer("/usage/completion_tokens")?.as_u64()?,
        ),
        Protocol::Anthropic => (
            v.pointer("/usage/input_tokens")?.as_u64()?,
            v.pointer("/usage/output_tokens")?.as_u64()?,
        ),
        Protocol::Gemini => (
            v.pointer("/usageMetadata/promptTokenCount")?.as_u64()?,
            v.pointer("/usageMetadata/candidatesTokenCount")?.as_u64()?,
        ),
    };
    Some((a, b))
}

/// Consumo informado en una línea SSE (si el proveedor lo envía en el último fragmento).
pub fn parse_stream_usage(protocol: Protocol, line: &str) -> Option<(u64, u64)> {
    let data = line.strip_prefix("data:")?.trim();
    if data == "[DONE]" || data.is_empty() {
        return None;
    }
    parse_usage(protocol, data)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(id: &str) -> ProviderSpec {
        catalog().into_iter().find(|p| p.id == id).unwrap()
    }
    fn msgs() -> Vec<ChatMessage> {
        vec![
            ChatMessage {
                role: "system".into(),
                content: "sé breve".into(),
            },
            ChatMessage {
                role: "user".into(),
                content: "hola".into(),
            },
        ]
    }

    #[test]
    fn catalog_has_all_required_providers() {
        assert!(catalog().len() >= 18);
        assert_eq!(find("deepseek").base_url, "https://api.deepseek.com");
        assert_eq!(
            find("xiaomi-mimo").base_url,
            "https://api.xiaomimimo.com/v1"
        );
    }

    #[test]
    fn xiaomi_mimo_uses_documented_api_key_header() {
        let p = find("xiaomi-mimo");
        let req = build_chat_request(&p, "mimo-secret", "mimo-v2.6-flash", &msgs(), true);
        assert!(req
            .headers
            .contains(&("api-key".into(), "mimo-secret".into())));
        assert!(!req.headers.iter().any(|(name, _)| name == "Authorization"));
        assert_eq!(req.url, "https://api.xiaomimimo.com/v1/chat/completions");
    }

    #[test]
    fn openrouter_free_alternatives_are_catalogued_as_free_not_guessed() {
        let body = r#"{"data":[
          {"id":"deepseek/deepseek-v4-flash-20260731:free","pricing":{"prompt":"0","completion":"0"}},
          {"id":"xiaomi/mimo-v2.6-flash-mopd:free","pricing":{"prompt":"0","completion":"0"}},
          {"id":"deepseek/deepseek-v4.1-flash","pricing":{"prompt":"0.1","completion":"0.2"}},
          {"id":"xiaomi/mimo-v2.6-flash"}] }"#;
        let models = parse_models(Protocol::OpenAiCompat, body).unwrap();
        assert_eq!(models[0].is_free, Some(true));
        assert_eq!(models[1].price_kind, PriceKind::Free);
        assert_eq!(models[2].is_free, Some(false));
        assert_eq!(models[3].price_kind, PriceKind::Unknown);
    }

    #[test]
    fn openai_request_shape() {
        let r = build_chat_request(&find("groq"), "k", "m", &msgs(), true);
        assert_eq!(r.url, "https://api.groq.com/openai/v1/chat/completions");
        assert!(r
            .headers
            .contains(&("Authorization".into(), "Bearer k".into())));
        assert!(r.body.unwrap().contains("\"stream\":true"));
    }

    #[test]
    fn anthropic_moves_system_out_of_messages() {
        let r = build_chat_request(&find("anthropic"), "k", "claude", &msgs(), false);
        let b: Value = serde_json::from_str(&r.body.unwrap()).unwrap();
        assert_eq!(b["system"], "sé breve");
        assert_eq!(b["messages"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn gemini_stream_url() {
        let r = build_chat_request(&find("gemini"), "k", "gemini-x", &msgs(), true);
        assert!(r.url.ends_with("gemini-x:streamGenerateContent?alt=sse"));
        assert!(
            !r.url.contains("key="),
            "la clave va en cabecera, no en la URL"
        );
    }

    #[test]
    fn ollama_needs_no_key_header() {
        let r = build_models_request(&find("ollama"), "");
        assert!(r.headers.is_empty());
    }

    #[test]
    fn parses_responses() {
        assert_eq!(
            parse_chat_response(
                Protocol::OpenAiCompat,
                r#"{"choices":[{"message":{"content":"hi"}}]}"#
            )
            .unwrap(),
            "hi"
        );
        assert_eq!(
            parse_chat_response(Protocol::Anthropic, r#"{"content":[{"text":"yo"}]}"#).unwrap(),
            "yo"
        );
        assert!(parse_chat_response(Protocol::Gemini, "{}").is_err());
    }

    #[test]
    fn parses_stream_lines() {
        let l = r#"data: {"choices":[{"delta":{"content":"ab"}}]}"#;
        assert_eq!(
            parse_stream_line(Protocol::OpenAiCompat, l),
            Some("ab".into())
        );
        assert_eq!(
            parse_stream_line(Protocol::OpenAiCompat, "data: [DONE]"),
            None
        );
    }

    #[test]
    fn free_detection_only_when_provider_reports_pricing() {
        let body = r#"{"data":[
            {"id":"a:free","pricing":{"prompt":"0","completion":"0"},"context_length":8000},
            {"id":"b","pricing":{"prompt":"0.001","completion":"0.002"}},
            {"id":"c"}]}"#;
        let m = parse_models(Protocol::OpenAiCompat, body).unwrap();
        assert_eq!(m[0].is_free, Some(true));
        assert_eq!(m[1].is_free, Some(false));
        assert_eq!(m[2].is_free, None);
    }

    #[test]
    fn opencode_uses_its_catalog_route_and_parses_cost_metadata() {
        let p = spec(
            "opencode",
            "OpenCode",
            "https://opencode.ai/inference/openai/v1",
            Protocol::OpenAiCompat,
            true,
        );
        assert_eq!(
            build_models_request(&p, "test").url,
            "https://opencode.ai/inference/v1/models"
        );
        let models = parse_models(
            Protocol::OpenAiCompat,
            r#"{"data":[{"id":"deepseek-v4.1-flash-free","cost":{"text":{"input":{"price":0},"output":{"price":0}}},"limit":{"context":262144}},{"id":"paid","cost":{"text":{"input":{"price":0.2},"output":{"price":0.4}}}}]}"#,
        )
        .unwrap();
        assert_eq!(models[0].is_free, Some(true));
        assert_eq!(models[0].context_length, Some(262144));
        assert_eq!(models[1].is_free, Some(false));
    }

    #[test]
    fn gemini_models_strip_prefix() {
        let m = parse_models(
            Protocol::Gemini,
            r#"{"models":[{"name":"models/gemini-2.0","inputTokenLimit":1000}]}"#,
        )
        .unwrap();
        assert_eq!(m[0].id, "gemini-2.0");
    }
}

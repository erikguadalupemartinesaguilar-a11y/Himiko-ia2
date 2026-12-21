//! Tipos y errores compartidos por todos los crates de HIMIKO AI HUB.
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum HimikoError {
    #[error("error de base de datos: {0}")]
    Database(String),
    #[error("error de seguridad: {0}")]
    Security(String),
    #[error("no encontrado: {0}")]
    NotFound(String),
    #[error("error de red: {0}")]
    Network(String),
    #[error("HTTP {status}: {body}")]
    Http { status: u16, body: String },
    #[error("solicitud inválida: {0}")]
    Invalid(String),
    #[error("conflicto: {0}")]
    Conflict(String),
    #[error("límite alcanzado: {0}")]
    RateLimited(String),
    #[error("cancelado")]
    Cancelled,
}

pub type Result<T> = std::result::Result<T, HimikoError>;

/// Estado real de una función: nunca se simula disponibilidad.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Availability {
    Available,
    Unavailable,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Provider {
    pub id: String,
    pub name: String,
    pub endpoint: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub description: String,
    pub language: String,
    pub path: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DashboardStats {
    pub providers: u32,
    pub models: u32,
    pub free_models: u32,
    pub api_keys: u32,
    pub projects: u32,
    pub conversations: u32,
}

/// Petición HTTP descrita como datos: permite probar adaptadores sin red.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
}

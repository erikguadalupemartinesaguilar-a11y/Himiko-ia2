//! Capa SQLite con migraciones versionadas (PRAGMA user_version).
use himiko_core::{DashboardStats, HimikoError, Project, Result};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

const MIGRATIONS: &[&str] = &[
    // v1
    "CREATE TABLE providers (
        id TEXT PRIMARY KEY, name TEXT NOT NULL, endpoint TEXT NOT NULL,
        enabled INTEGER NOT NULL DEFAULT 1
     );
     CREATE TABLE api_keys (
        id TEXT PRIMARY KEY, provider_id TEXT NOT NULL REFERENCES providers(id) ON DELETE CASCADE,
        label TEXT NOT NULL, secret_ref TEXT NOT NULL, active INTEGER NOT NULL DEFAULT 1,
        last_checked_at TEXT
     );
     CREATE TABLE models (
        id TEXT PRIMARY KEY, provider_id TEXT NOT NULL REFERENCES providers(id) ON DELETE CASCADE,
        name TEXT NOT NULL, is_free INTEGER, available INTEGER
     );
     CREATE TABLE projects (
        id TEXT PRIMARY KEY, name TEXT NOT NULL, description TEXT NOT NULL DEFAULT '',
        language TEXT NOT NULL DEFAULT '', path TEXT NOT NULL
     );
     CREATE TABLE conversations (
        id TEXT PRIMARY KEY, project_id TEXT REFERENCES projects(id) ON DELETE SET NULL,
        title TEXT NOT NULL, created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
     );
     CREATE TABLE messages (
        id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
        role TEXT NOT NULL, content TEXT NOT NULL, provider TEXT, model TEXT,
        created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
     );",
    // v2
    "ALTER TABLE models ADD COLUMN favorite INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE models ADD COLUMN latency_ms INTEGER;
     ALTER TABLE models ADD COLUMN context_length INTEGER;
     CREATE UNIQUE INDEX models_unique ON models(provider_id, name);
     CREATE TABLE custom_providers (
        id TEXT PRIMARY KEY, name TEXT NOT NULL, base_url TEXT NOT NULL, protocol TEXT NOT NULL
     );",
    // v3: precio honesto, uso local/cuotas del proveedor, checkpoints, tareas, equipo y autopilot
    "ALTER TABLE models ADD COLUMN price_kind TEXT NOT NULL DEFAULT 'unknown';
     ALTER TABLE models ADD COLUMN pricing_basis TEXT;
     ALTER TABLE models ADD COLUMN limits_note TEXT;
     ALTER TABLE models ADD COLUMN requires_subscription INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE models ADD COLUMN source TEXT;
     CREATE TABLE usage_stats (
        provider_id TEXT NOT NULL, model TEXT NOT NULL, basis TEXT NOT NULL,
        requests INTEGER NOT NULL DEFAULT 0, tokens_in INTEGER NOT NULL DEFAULT 0,
        tokens_out INTEGER NOT NULL DEFAULT 0, updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
        PRIMARY KEY (provider_id, model, basis)
     );
     CREATE TABLE provider_quota (
        provider_id TEXT PRIMARY KEY, reported INTEGER NOT NULL DEFAULT 0,
        remaining_tokens INTEGER, limit_tokens INTEGER,
        remaining_requests INTEGER, limit_requests INTEGER,
        reset_at TEXT, last_status INTEGER, last_error TEXT,
        updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
     );
     CREATE TABLE project_checkpoints (
        id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
        label TEXT NOT NULL, restore_id TEXT NOT NULL, summary TEXT NOT NULL DEFAULT '',
        created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
     );
     CREATE TABLE project_tasks (
        id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
        title TEXT NOT NULL, instruction TEXT NOT NULL, status TEXT NOT NULL DEFAULT 'pending',
        provider TEXT, model TEXT, plan TEXT, changes_json TEXT,
        base_checkpoint TEXT, result TEXT, error TEXT,
        created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
        updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
     );
     CREATE TABLE team_runs (
        id TEXT PRIMARY KEY, task TEXT NOT NULL, status TEXT NOT NULL,
        provider TEXT, model TEXT, current_step INTEGER NOT NULL DEFAULT 0,
        checkpoint_json TEXT, error TEXT,
        created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
        updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
     );
     CREATE TABLE project_autopilot (
        project_id TEXT PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
        goal TEXT NOT NULL, status TEXT NOT NULL DEFAULT 'active',
        cursor INTEGER NOT NULL DEFAULT 0, last_task TEXT,
        updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
     );",
    // v4: catálogo unificado de modelos (última comprobación y motivo de fallo) y ajustes persistidos
    "ALTER TABLE models ADD COLUMN last_checked_at TEXT;
     ALTER TABLE models ADD COLUMN last_error TEXT;
     CREATE TABLE app_settings (
        key TEXT PRIMARY KEY, value TEXT NOT NULL
     );",
];

pub struct Database {
    conn: Connection,
}

fn db_err(e: rusqlite::Error) -> HimikoError {
    HimikoError::Database(e.to_string())
}

impl Database {
    pub fn open(path: &str) -> Result<Self> {
        Self::init(Connection::open(path).map_err(db_err)?)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory().map_err(db_err)?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.execute_batch("PRAGMA foreign_keys = ON;")
            .map_err(db_err)?;
        let db = Self { conn };
        db.migrate()?;
        Ok(db)
    }

    pub fn schema_version(&self) -> Result<u32> {
        self.conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(db_err)
    }

    fn migrate(&self) -> Result<()> {
        let current = self.schema_version()? as usize;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(current) {
            let tx = format!("BEGIN; {sql} PRAGMA user_version = {}; COMMIT;", i + 1);
            self.conn.execute_batch(&tx).map_err(db_err)?;
        }
        Ok(())
    }

    pub fn create_project(
        &self,
        name: &str,
        description: &str,
        language: &str,
        path: &str,
    ) -> Result<Project> {
        let id = uuid::Uuid::new_v4().to_string();
        self.conn
            .execute(
                "INSERT INTO projects (id, name, description, language, path) VALUES (?1,?2,?3,?4,?5)",
                params![id, name, description, language, path],
            )
            .map_err(db_err)?;
        Ok(Project {
            id,
            name: name.into(),
            description: description.into(),
            language: language.into(),
            path: path.into(),
        })
    }

    pub fn list_projects(&self) -> Result<Vec<Project>> {
        let mut st = self
            .conn
            .prepare("SELECT id, name, description, language, path FROM projects ORDER BY name")
            .map_err(db_err)?;
        let rows = st
            .query_map([], |r| {
                Ok(Project {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    description: r.get(2)?,
                    language: r.get(3)?,
                    path: r.get(4)?,
                })
            })
            .map_err(db_err)?;
        rows.collect::<std::result::Result<_, _>>().map_err(db_err)
    }

    pub fn stats(&self) -> Result<DashboardStats> {
        let count = |sql: &str| -> Result<u32> {
            self.conn.query_row(sql, [], |r| r.get(0)).map_err(db_err)
        };
        Ok(DashboardStats {
            providers: count("SELECT COUNT(*) FROM providers")?,
            models: count("SELECT COUNT(*) FROM models")?,
            free_models: count("SELECT COUNT(*) FROM models WHERE is_free = 1")?,
            api_keys: count("SELECT COUNT(*) FROM api_keys")?,
            projects: count("SELECT COUNT(*) FROM projects")?,
            conversations: count("SELECT COUNT(*) FROM conversations")?,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyRow {
    pub id: String,
    pub provider_id: String,
    pub label: String,
    pub secret_ref: String,
    pub active: bool,
    pub last_checked_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelRow {
    pub id: String,
    pub provider_id: String,
    pub name: String,
    pub is_free: Option<bool>,
    pub available: Option<bool>,
    pub favorite: bool,
    pub latency_ms: Option<u32>,
    pub context_length: Option<u64>,
    #[serde(default = "default_price_kind")]
    pub price_kind: String,
    pub pricing_basis: Option<String>,
    pub limits_note: Option<String>,
    pub requires_subscription: bool,
    pub source: Option<String>,
    pub last_checked_at: Option<String>,
    pub last_error: Option<String>,
}

fn default_price_kind() -> String {
    "unknown".into()
}

/// Metadatos de precio verificables aportados por el catálogo del proveedor.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModelMeta {
    pub is_free: Option<bool>,
    pub context_length: Option<u64>,
    pub price_kind: String,
    pub pricing_basis: Option<String>,
    pub limits_note: Option<String>,
    pub requires_subscription: bool,
    pub source: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageRow {
    pub provider_id: String,
    pub model: String,
    /// `local` = estimación/consumo observado por HIMIKO; `provider` = cifra devuelta por el proveedor.
    pub basis: String,
    pub requests: u64,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub updated_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct QuotaRow {
    pub provider_id: String,
    /// `true` solo si el proveedor informó cabeceras de cuota reales.
    pub reported: bool,
    pub remaining_tokens: Option<i64>,
    pub limit_tokens: Option<i64>,
    pub remaining_requests: Option<i64>,
    pub limit_requests: Option<i64>,
    pub reset_at: Option<String>,
    pub last_status: Option<u16>,
    pub last_error: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckpointRow {
    pub id: String,
    pub project_id: String,
    pub label: String,
    pub restore_id: String,
    pub summary: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectTaskRow {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub instruction: String,
    pub status: String,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub plan: Option<String>,
    pub changes_json: Option<String>,
    pub base_checkpoint: Option<String>,
    pub result: Option<String>,
    pub error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamRunRow {
    pub id: String,
    pub task: String,
    pub status: String,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub current_step: u32,
    pub checkpoint_json: Option<String>,
    pub error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutopilotRow {
    pub project_id: String,
    pub goal: String,
    pub status: String,
    pub cursor: u32,
    pub last_task: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationRow {
    pub id: String,
    pub project_id: Option<String>,
    pub title: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageRow {
    pub id: String,
    pub role: String,
    pub content: String,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomProvider {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub protocol: String,
}

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn opt_bool(v: Option<i64>) -> Option<bool> {
    v.map(|x| x != 0)
}

impl Database {
    pub fn ensure_provider(&self, id: &str, name: &str, endpoint: &str) -> Result<()> {
        self.conn
            .execute(
                "INSERT OR IGNORE INTO providers (id, name, endpoint) VALUES (?1,?2,?3)",
                params![id, name, endpoint],
            )
            .map_err(db_err)
            .map(|_| ())
    }

    pub fn add_key(&self, provider_id: &str, label: &str, secret_ref: &str) -> Result<String> {
        let id = new_id();
        self.conn
            .execute(
                "INSERT INTO api_keys (id, provider_id, label, secret_ref) VALUES (?1,?2,?3,?4)",
                params![id, provider_id, label, secret_ref],
            )
            .map_err(db_err)?;
        Ok(id)
    }

    pub fn list_keys(&self) -> Result<Vec<KeyRow>> {
        let mut st = self
            .conn
            .prepare("SELECT id, provider_id, label, secret_ref, active, last_checked_at FROM api_keys ORDER BY provider_id, label")
            .map_err(db_err)?;
        let rows = st
            .query_map([], |r| {
                Ok(KeyRow {
                    id: r.get(0)?,
                    provider_id: r.get(1)?,
                    label: r.get(2)?,
                    secret_ref: r.get(3)?,
                    active: r.get::<_, i64>(4)? != 0,
                    last_checked_at: r.get(5)?,
                })
            })
            .map_err(db_err)?;
        rows.collect::<std::result::Result<_, _>>().map_err(db_err)
    }

    pub fn get_key(&self, id: &str) -> Result<KeyRow> {
        self.list_keys()?
            .into_iter()
            .find(|k| k.id == id)
            .ok_or_else(|| HimikoError::NotFound(format!("clave {id}")))
    }

    /// Primera clave activa del proveedor (para cambiar automáticamente entre claves válidas).
    pub fn active_key_for(&self, provider_id: &str) -> Result<Option<KeyRow>> {
        Ok(self
            .list_keys()?
            .into_iter()
            .find(|k| k.provider_id == provider_id && k.active))
    }

    pub fn set_key_status(&self, id: &str, active: bool) -> Result<()> {
        self.conn
            .execute("UPDATE api_keys SET active = ?2, last_checked_at = CURRENT_TIMESTAMP WHERE id = ?1", params![id, active as i64])
            .map_err(db_err)
            .map(|_| ())
    }

    pub fn delete_key(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM api_keys WHERE id = ?1", params![id])
            .map_err(db_err)
            .map(|_| ())
    }

    pub fn upsert_model(
        &self,
        provider_id: &str,
        name: &str,
        is_free: Option<bool>,
        ctx: Option<u64>,
    ) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO models (id, provider_id, name, is_free, context_length) VALUES (?1,?2,?3,?4,?5)
                 ON CONFLICT(provider_id, name) DO UPDATE SET is_free = excluded.is_free, context_length = excluded.context_length",
                params![format!("{provider_id}/{name}"), provider_id, name, is_free.map(|b| b as i64), ctx.map(|c| c as i64)],
            )
            .map_err(db_err)
            .map(|_| ())
    }

    /// Inserta/actualiza un modelo desde el catálogo oficial con su clasificación de precio.
    /// Un escaneo nuevo deja `available` y la última comprobación en desconocido hasta volver a probarlo.
    pub fn upsert_model_meta(&self, provider_id: &str, name: &str, m: &ModelMeta) -> Result<()> {
        let kind = if m.price_kind.is_empty() {
            "unknown"
        } else {
            &m.price_kind
        };
        self.conn
            .execute(
                "INSERT INTO models (id, provider_id, name, is_free, context_length, price_kind, pricing_basis, limits_note, requires_subscription, source, available, last_checked_at, last_error)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,NULL,NULL,NULL)
                 ON CONFLICT(provider_id, name) DO UPDATE SET
                    is_free = excluded.is_free, context_length = excluded.context_length,
                    price_kind = excluded.price_kind, pricing_basis = excluded.pricing_basis,
                    limits_note = excluded.limits_note, requires_subscription = excluded.requires_subscription,
                    source = excluded.source, available = NULL, latency_ms = NULL,
                    last_checked_at = NULL, last_error = NULL",
                params![
                    format!("{provider_id}/{name}"),
                    provider_id,
                    name,
                    m.is_free.map(|b| b as i64),
                    m.context_length.map(|c| c as i64),
                    kind,
                    m.pricing_basis,
                    m.limits_note,
                    m.requires_subscription as i64,
                    m.source
                ],
            )
            .map_err(db_err)
            .map(|_| ())
    }

    /// Asegura que exista la fila del modelo sin sobrescribir metadatos ya conocidos del catálogo.
    pub fn ensure_model(&self, provider_id: &str, name: &str) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO models (id, provider_id, name, available) VALUES (?1,?2,?3,NULL)
                 ON CONFLICT(provider_id, name) DO NOTHING",
                params![format!("{provider_id}/{name}"), provider_id, name],
            )
            .map_err(db_err)
            .map(|_| ())
    }

    pub fn set_model_availability(
        &self,
        provider_id: &str,
        name: &str,
        available: bool,
        latency_ms: Option<u32>,
        error: Option<&str>,
    ) -> Result<()> {
        self.conn
            .execute(
                "UPDATE models SET available = ?3, latency_ms = ?4, last_error = ?5,
                    last_checked_at = CURRENT_TIMESTAMP
                 WHERE provider_id = ?1 AND name = ?2",
                params![provider_id, name, available as i64, latency_ms, error],
            )
            .map_err(db_err)
            .map(|_| ())
    }

    /// Un escaneo nuevo invalida las comprobaciones anteriores del proveedor.
    pub fn reset_provider_availability(&self, provider_id: &str) -> Result<usize> {
        self.conn
            .execute(
                "UPDATE models SET available = NULL, latency_ms = NULL,
                    last_checked_at = NULL, last_error = NULL WHERE provider_id = ?1",
                params![provider_id],
            )
            .map_err(db_err)
    }

    /// Ajuste persistente del núcleo (p. ej. modelo elegido por AUTO AI).
    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO app_settings (key, value) VALUES (?1,?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )
            .map_err(db_err)
            .map(|_| ())
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        self.conn
            .query_row(
                "SELECT value FROM app_settings WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(db_err(other)),
            })
    }

    pub fn toggle_favorite(&self, model_id: &str) -> Result<()> {
        self.conn
            .execute(
                "UPDATE models SET favorite = 1 - favorite WHERE id = ?1",
                params![model_id],
            )
            .map_err(db_err)
            .map(|_| ())
    }

    pub fn list_models(&self, provider_id: Option<&str>) -> Result<Vec<ModelRow>> {
        let mut st = self
            .conn
            .prepare("SELECT id, provider_id, name, is_free, available, favorite, latency_ms, context_length, price_kind, pricing_basis, limits_note, requires_subscription, source, last_checked_at, last_error FROM models WHERE (?1 IS NULL OR provider_id = ?1) ORDER BY provider_id, name")
            .map_err(db_err)?;
        let rows = st
            .query_map(params![provider_id], |r| {
                Ok(ModelRow {
                    id: r.get(0)?,
                    provider_id: r.get(1)?,
                    name: r.get(2)?,
                    is_free: opt_bool(r.get(3)?),
                    available: opt_bool(r.get(4)?),
                    favorite: r.get::<_, i64>(5)? != 0,
                    latency_ms: r.get(6)?,
                    context_length: r.get::<_, Option<i64>>(7)?.map(|c| c as u64),
                    price_kind: r.get(8)?,
                    pricing_basis: r.get(9)?,
                    limits_note: r.get(10)?,
                    requires_subscription: r.get::<_, i64>(11)? != 0,
                    source: r.get(12)?,
                    last_checked_at: r.get(13)?,
                    last_error: r.get(14)?,
                })
            })
            .map_err(db_err)?;
        rows.collect::<std::result::Result<_, _>>().map_err(db_err)
    }

    pub fn create_conversation(
        &self,
        title: &str,
        project_id: Option<&str>,
    ) -> Result<ConversationRow> {
        let id = new_id();
        self.conn
            .execute(
                "INSERT INTO conversations (id, project_id, title) VALUES (?1,?2,?3)",
                params![id, project_id, title],
            )
            .map_err(db_err)?;
        self.get_conversation(&id)
    }

    pub fn get_conversation(&self, id: &str) -> Result<ConversationRow> {
        self.conn
            .query_row(
                "SELECT id, project_id, title, created_at FROM conversations WHERE id = ?1",
                params![id],
                |r| {
                    Ok(ConversationRow {
                        id: r.get(0)?,
                        project_id: r.get(1)?,
                        title: r.get(2)?,
                        created_at: r.get(3)?,
                    })
                },
            )
            .map_err(|_| HimikoError::NotFound(format!("conversación {id}")))
    }

    pub fn list_conversations(&self, search: Option<&str>) -> Result<Vec<ConversationRow>> {
        let like = search.map(|s| format!("%{s}%"));
        let mut st = self
            .conn
            .prepare("SELECT id, project_id, title, created_at FROM conversations WHERE (?1 IS NULL OR title LIKE ?1 OR id IN (SELECT conversation_id FROM messages WHERE content LIKE ?1)) ORDER BY created_at DESC, rowid DESC")
            .map_err(db_err)?;
        let rows = st
            .query_map(params![like], |r| {
                Ok(ConversationRow {
                    id: r.get(0)?,
                    project_id: r.get(1)?,
                    title: r.get(2)?,
                    created_at: r.get(3)?,
                })
            })
            .map_err(db_err)?;
        rows.collect::<std::result::Result<_, _>>().map_err(db_err)
    }

    pub fn rename_conversation(&self, id: &str, title: &str) -> Result<()> {
        self.conn
            .execute(
                "UPDATE conversations SET title = ?2 WHERE id = ?1",
                params![id, title],
            )
            .map_err(db_err)
            .map(|_| ())
    }

    pub fn delete_conversation(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM conversations WHERE id = ?1", params![id])
            .map_err(db_err)
            .map(|_| ())
    }

    pub fn add_message(
        &self,
        conversation_id: &str,
        role: &str,
        content: &str,
        provider: Option<&str>,
        model: Option<&str>,
    ) -> Result<String> {
        let id = new_id();
        self.conn
            .execute(
                "INSERT INTO messages (id, conversation_id, role, content, provider, model) VALUES (?1,?2,?3,?4,?5,?6)",
                params![id, conversation_id, role, content, provider, model],
            )
            .map_err(db_err)?;
        Ok(id)
    }

    pub fn list_messages(&self, conversation_id: &str) -> Result<Vec<MessageRow>> {
        let mut st = self
            .conn
            .prepare("SELECT id, role, content, provider, model, created_at FROM messages WHERE conversation_id = ?1 ORDER BY rowid")
            .map_err(db_err)?;
        let rows = st
            .query_map(params![conversation_id], |r| {
                Ok(MessageRow {
                    id: r.get(0)?,
                    role: r.get(1)?,
                    content: r.get(2)?,
                    provider: r.get(3)?,
                    model: r.get(4)?,
                    created_at: r.get(5)?,
                })
            })
            .map_err(db_err)?;
        rows.collect::<std::result::Result<_, _>>().map_err(db_err)
    }

    pub fn delete_last_assistant_message(&self, conversation_id: &str) -> Result<()> {
        self.conn
            .execute(
                "DELETE FROM messages WHERE rowid = (SELECT MAX(rowid) FROM messages WHERE conversation_id = ?1 AND role = 'assistant')",
                params![conversation_id],
            )
            .map_err(db_err)
            .map(|_| ())
    }

    /// Borra el mensaje indicado y todos los posteriores de la conversación (editar un mensaje).
    pub fn truncate_from_message(&self, conversation_id: &str, message_id: &str) -> Result<()> {
        self.conn
            .execute(
                "DELETE FROM messages WHERE conversation_id = ?1 AND rowid >= (SELECT rowid FROM messages WHERE id = ?2 AND conversation_id = ?1)",
                params![conversation_id, message_id],
            )
            .map_err(db_err)
            .map(|_| ())
    }

    pub fn add_custom_provider(&self, p: &CustomProvider) -> Result<()> {
        self.conn
            .execute(
                "INSERT OR REPLACE INTO custom_providers (id, name, base_url, protocol) VALUES (?1,?2,?3,?4)",
                params![p.id, p.name, p.base_url, p.protocol],
            )
            .map_err(db_err)
            .map(|_| ())
    }

    pub fn list_custom_providers(&self) -> Result<Vec<CustomProvider>> {
        let mut st = self
            .conn
            .prepare("SELECT id, name, base_url, protocol FROM custom_providers ORDER BY name")
            .map_err(db_err)?;
        let rows = st
            .query_map([], |r| {
                Ok(CustomProvider {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    base_url: r.get(2)?,
                    protocol: r.get(3)?,
                })
            })
            .map_err(db_err)?;
        rows.collect::<std::result::Result<_, _>>().map_err(db_err)
    }

    pub fn delete_custom_provider(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM custom_providers WHERE id = ?1", params![id])
            .map_err(db_err)
            .map(|_| ())
    }

    pub fn get_project(&self, id: &str) -> Result<Project> {
        self.list_projects()?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| HimikoError::NotFound(format!("proyecto {id}")))
    }

    pub fn delete_project(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM projects WHERE id = ?1", params![id])
            .map_err(db_err)
            .map(|_| ())
    }

    // ---------- uso local y cuotas informadas por el proveedor ----------

    /// Suma consumo observado. `basis = "local"` es estimación de HIMIKO; `"provider"` solo con
    /// cifras devueltas por el proveedor. Nunca se mezclan ambas.
    pub fn add_usage(
        &self,
        provider_id: &str,
        model: &str,
        basis: &str,
        tokens_in: u64,
        tokens_out: u64,
        requests: u64,
    ) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO usage_stats (provider_id, model, basis, requests, tokens_in, tokens_out)
                 VALUES (?1,?2,?3,?4,?5,?6)
                 ON CONFLICT(provider_id, model, basis) DO UPDATE SET
                    requests = requests + excluded.requests,
                    tokens_in = tokens_in + excluded.tokens_in,
                    tokens_out = tokens_out + excluded.tokens_out,
                    updated_at = CURRENT_TIMESTAMP",
                params![provider_id, model, basis, requests as i64, tokens_in as i64, tokens_out as i64],
            )
            .map_err(db_err)
            .map(|_| ())
    }

    pub fn list_usage(&self) -> Result<Vec<UsageRow>> {
        let mut st = self
            .conn
            .prepare("SELECT provider_id, model, basis, requests, tokens_in, tokens_out, updated_at FROM usage_stats ORDER BY provider_id, model, basis")
            .map_err(db_err)?;
        let rows = st
            .query_map([], |r| {
                Ok(UsageRow {
                    provider_id: r.get(0)?,
                    model: r.get(1)?,
                    basis: r.get(2)?,
                    requests: r.get::<_, i64>(3)? as u64,
                    tokens_in: r.get::<_, i64>(4)? as u64,
                    tokens_out: r.get::<_, i64>(5)? as u64,
                    updated_at: r.get(6)?,
                })
            })
            .map_err(db_err)?;
        rows.collect::<std::result::Result<_, _>>().map_err(db_err)
    }

    /// Guarda las cifras de cuota reales que el proveedor haya informado en cabeceras.
    pub fn upsert_quota(&self, q: &QuotaRow) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO provider_quota (provider_id, reported, remaining_tokens, limit_tokens, remaining_requests, limit_requests, reset_at, last_status, last_error)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
                 ON CONFLICT(provider_id) DO UPDATE SET
                    reported = excluded.reported, remaining_tokens = excluded.remaining_tokens,
                    limit_tokens = excluded.limit_tokens, remaining_requests = excluded.remaining_requests,
                    limit_requests = excluded.limit_requests, reset_at = excluded.reset_at,
                    last_status = COALESCE(excluded.last_status, provider_quota.last_status),
                    last_error = excluded.last_error, updated_at = CURRENT_TIMESTAMP",
                params![
                    q.provider_id,
                    q.reported as i64,
                    q.remaining_tokens,
                    q.limit_tokens,
                    q.remaining_requests,
                    q.limit_requests,
                    q.reset_at,
                    q.last_status.map(|s| s as i64),
                    q.last_error
                ],
            )
            .map_err(db_err)
            .map(|_| ())
    }

    /// Registra un error de la última llamada sin borrar las cifras de cuota conocidas.
    pub fn record_provider_error(
        &self,
        provider_id: &str,
        status: Option<u16>,
        error: &str,
    ) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO provider_quota (provider_id, reported, last_status, last_error)
                 VALUES (?1, 0, ?2, ?3)
                 ON CONFLICT(provider_id) DO UPDATE SET
                    last_status = excluded.last_status, last_error = excluded.last_error,
                    updated_at = CURRENT_TIMESTAMP",
                params![provider_id, status.map(|s| s as i64), error],
            )
            .map_err(db_err)
            .map(|_| ())
    }

    pub fn list_quota(&self) -> Result<Vec<QuotaRow>> {
        let mut st = self
            .conn
            .prepare("SELECT provider_id, reported, remaining_tokens, limit_tokens, remaining_requests, limit_requests, reset_at, last_status, last_error, updated_at FROM provider_quota ORDER BY provider_id")
            .map_err(db_err)?;
        let rows = st
            .query_map([], |r| {
                Ok(QuotaRow {
                    provider_id: r.get(0)?,
                    reported: r.get::<_, i64>(1)? != 0,
                    remaining_tokens: r.get(2)?,
                    limit_tokens: r.get(3)?,
                    remaining_requests: r.get(4)?,
                    limit_requests: r.get(5)?,
                    reset_at: r.get(6)?,
                    last_status: r.get::<_, Option<i64>>(7)?.map(|s| s as u16),
                    last_error: r.get(8)?,
                    updated_at: r.get(9)?,
                })
            })
            .map_err(db_err)?;
        rows.collect::<std::result::Result<_, _>>().map_err(db_err)
    }

    // ---------- checkpoints, tareas, equipo y autopilot ----------

    pub fn add_checkpoint(
        &self,
        project_id: &str,
        label: &str,
        restore_id: &str,
        summary: &str,
    ) -> Result<CheckpointRow> {
        let id = new_id();
        self.conn
            .execute(
                "INSERT INTO project_checkpoints (id, project_id, label, restore_id, summary) VALUES (?1,?2,?3,?4,?5)",
                params![id, project_id, label, restore_id, summary],
            )
            .map_err(db_err)?;
        self.get_checkpoint(&id)
    }

    pub fn get_checkpoint(&self, id: &str) -> Result<CheckpointRow> {
        self.conn
            .query_row(
                "SELECT id, project_id, label, restore_id, summary, created_at FROM project_checkpoints WHERE id = ?1",
                params![id],
                |r| {
                    Ok(CheckpointRow {
                        id: r.get(0)?,
                        project_id: r.get(1)?,
                        label: r.get(2)?,
                        restore_id: r.get(3)?,
                        summary: r.get(4)?,
                        created_at: r.get(5)?,
                    })
                },
            )
            .map_err(|_| HimikoError::NotFound(format!("checkpoint {id}")))
    }

    pub fn list_checkpoints(&self, project_id: &str) -> Result<Vec<CheckpointRow>> {
        let mut st = self
            .conn
            .prepare("SELECT id, project_id, label, restore_id, summary, created_at FROM project_checkpoints WHERE project_id = ?1 ORDER BY created_at DESC, rowid DESC")
            .map_err(db_err)?;
        let rows = st
            .query_map(params![project_id], |r| {
                Ok(CheckpointRow {
                    id: r.get(0)?,
                    project_id: r.get(1)?,
                    label: r.get(2)?,
                    restore_id: r.get(3)?,
                    summary: r.get(4)?,
                    created_at: r.get(5)?,
                })
            })
            .map_err(db_err)?;
        rows.collect::<std::result::Result<_, _>>().map_err(db_err)
    }

    pub fn create_task(
        &self,
        project_id: &str,
        title: &str,
        instruction: &str,
    ) -> Result<ProjectTaskRow> {
        let id = new_id();
        self.conn
            .execute(
                "INSERT INTO project_tasks (id, project_id, title, instruction) VALUES (?1,?2,?3,?4)",
                params![id, project_id, title, instruction],
            )
            .map_err(db_err)?;
        self.get_task(&id)
    }

    pub fn get_task(&self, id: &str) -> Result<ProjectTaskRow> {
        self.conn
            .query_row(
                "SELECT id, project_id, title, instruction, status, provider, model, plan, changes_json, base_checkpoint, result, error, created_at, updated_at FROM project_tasks WHERE id = ?1",
                params![id],
                task_from_row,
            )
            .map_err(|_| HimikoError::NotFound(format!("tarea {id}")))
    }

    pub fn list_tasks(&self, project_id: &str) -> Result<Vec<ProjectTaskRow>> {
        let mut st = self
            .conn
            .prepare("SELECT id, project_id, title, instruction, status, provider, model, plan, changes_json, base_checkpoint, result, error, created_at, updated_at FROM project_tasks WHERE project_id = ?1 ORDER BY created_at DESC, rowid DESC")
            .map_err(db_err)?;
        let rows = st
            .query_map(params![project_id], task_from_row)
            .map_err(db_err)?;
        rows.collect::<std::result::Result<_, _>>().map_err(db_err)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_task(
        &self,
        id: &str,
        status: &str,
        provider: Option<&str>,
        model: Option<&str>,
        plan: Option<&str>,
        changes_json: Option<&str>,
        base_checkpoint: Option<&str>,
        result: Option<&str>,
        error: Option<&str>,
    ) -> Result<()> {
        self.conn
            .execute(
                "UPDATE project_tasks SET status = ?2,
                    provider = COALESCE(?3, provider), model = COALESCE(?4, model),
                    plan = COALESCE(?5, plan), changes_json = COALESCE(?6, changes_json),
                    base_checkpoint = COALESCE(?7, base_checkpoint),
                    result = COALESCE(?8, result), error = ?9,
                    updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?1",
                params![
                    id,
                    status,
                    provider,
                    model,
                    plan,
                    changes_json,
                    base_checkpoint,
                    result,
                    error
                ],
            )
            .map_err(db_err)
            .map(|_| ())
    }

    pub fn create_team_run(&self, task: &str) -> Result<String> {
        let id = new_id();
        self.conn
            .execute(
                "INSERT INTO team_runs (id, task, status) VALUES (?1,?2,'running')",
                params![id, task],
            )
            .map_err(db_err)?;
        Ok(id)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_team_run(
        &self,
        id: &str,
        status: &str,
        provider: Option<&str>,
        model: Option<&str>,
        current_step: u32,
        checkpoint_json: Option<&str>,
        error: Option<&str>,
    ) -> Result<()> {
        self.conn
            .execute(
                "UPDATE team_runs SET status = ?2, provider = COALESCE(?3, provider),
                    model = COALESCE(?4, model), current_step = ?5,
                    checkpoint_json = COALESCE(?6, checkpoint_json), error = ?7,
                    updated_at = CURRENT_TIMESTAMP WHERE id = ?1",
                params![
                    id,
                    status,
                    provider,
                    model,
                    current_step as i64,
                    checkpoint_json,
                    error
                ],
            )
            .map_err(db_err)
            .map(|_| ())
    }

    pub fn get_team_run(&self, id: &str) -> Result<TeamRunRow> {
        self.conn
            .query_row(
                "SELECT id, task, status, provider, model, current_step, checkpoint_json, error, created_at, updated_at FROM team_runs WHERE id = ?1",
                params![id],
                |r| {
                    Ok(TeamRunRow {
                        id: r.get(0)?,
                        task: r.get(1)?,
                        status: r.get(2)?,
                        provider: r.get(3)?,
                        model: r.get(4)?,
                        current_step: r.get::<_, i64>(5)? as u32,
                        checkpoint_json: r.get(6)?,
                        error: r.get(7)?,
                        created_at: r.get(8)?,
                        updated_at: r.get(9)?,
                    })
                },
            )
            .map_err(|_| HimikoError::NotFound(format!("ejecución de equipo {id}")))
    }

    pub fn list_team_runs(&self, limit: u32) -> Result<Vec<TeamRunRow>> {
        let mut st = self
            .conn
            .prepare("SELECT id, task, status, provider, model, current_step, checkpoint_json, error, created_at, updated_at FROM team_runs ORDER BY created_at DESC, rowid DESC LIMIT ?1")
            .map_err(db_err)?;
        let rows = st
            .query_map(params![limit as i64], |r| {
                Ok(TeamRunRow {
                    id: r.get(0)?,
                    task: r.get(1)?,
                    status: r.get(2)?,
                    provider: r.get(3)?,
                    model: r.get(4)?,
                    current_step: r.get::<_, i64>(5)? as u32,
                    checkpoint_json: r.get(6)?,
                    error: r.get(7)?,
                    created_at: r.get(8)?,
                    updated_at: r.get(9)?,
                })
            })
            .map_err(db_err)?;
        rows.collect::<std::result::Result<_, _>>().map_err(db_err)
    }

    pub fn set_autopilot(&self, project_id: &str, goal: &str) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO project_autopilot (project_id, goal, status, cursor, last_task) VALUES (?1,?2,'active',0,NULL)
                 ON CONFLICT(project_id) DO UPDATE SET goal = excluded.goal, status = 'active', cursor = 0, last_task = NULL, updated_at = CURRENT_TIMESTAMP",
                params![project_id, goal],
            )
            .map_err(db_err)
            .map(|_| ())
    }

    pub fn get_autopilot(&self, project_id: &str) -> Result<Option<AutopilotRow>> {
        use rusqlite::OptionalExtension;
        self.conn
            .query_row(
                "SELECT project_id, goal, status, cursor, last_task, updated_at FROM project_autopilot WHERE project_id = ?1",
                params![project_id],
                |r| {
                    Ok(AutopilotRow {
                        project_id: r.get(0)?,
                        goal: r.get(1)?,
                        status: r.get(2)?,
                        cursor: r.get::<_, i64>(3)? as u32,
                        last_task: r.get(4)?,
                        updated_at: r.get(5)?,
                    })
                },
            )
            .optional()
            .map_err(db_err)
    }

    pub fn update_autopilot(
        &self,
        project_id: &str,
        status: &str,
        cursor: Option<u32>,
        last_task: Option<&str>,
    ) -> Result<()> {
        self.conn
            .execute(
                "UPDATE project_autopilot SET status = ?2, cursor = COALESCE(?3, cursor), last_task = COALESCE(?4, last_task), updated_at = CURRENT_TIMESTAMP WHERE project_id = ?1",
                params![project_id, status, cursor.map(|c| c as i64), last_task],
            )
            .map_err(db_err)
            .map(|_| ())
    }

    pub fn delete_autopilot(&self, project_id: &str) -> Result<()> {
        self.conn
            .execute(
                "DELETE FROM project_autopilot WHERE project_id = ?1",
                params![project_id],
            )
            .map_err(db_err)
            .map(|_| ())
    }
}

fn task_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ProjectTaskRow> {
    Ok(ProjectTaskRow {
        id: r.get(0)?,
        project_id: r.get(1)?,
        title: r.get(2)?,
        instruction: r.get(3)?,
        status: r.get(4)?,
        provider: r.get(5)?,
        model: r.get(6)?,
        plan: r.get(7)?,
        changes_json: r.get(8)?,
        base_checkpoint: r.get(9)?,
        result: r.get(10)?,
        error: r.get(11)?,
        created_at: r.get(12)?,
        updated_at: r.get(13)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_from_message_deletes_that_message_and_the_following() {
        let db = Database::open_in_memory().unwrap();
        let c = db.create_conversation("t", None).unwrap();
        db.add_message(&c.id, "user", "uno", None, None).unwrap();
        db.add_message(&c.id, "assistant", "respuesta", None, None)
            .unwrap();
        db.add_message(&c.id, "user", "dos", None, None).unwrap();
        let msgs = db.list_messages(&c.id).unwrap();
        db.truncate_from_message(&c.id, &msgs[2].id).unwrap();
        assert_eq!(db.list_messages(&c.id).unwrap().len(), 2);
        db.truncate_from_message(&c.id, &msgs[0].id).unwrap();
        assert!(db.list_messages(&c.id).unwrap().is_empty());
    }

    #[test]
    fn migrates_to_latest() {
        let db = Database::open_in_memory().unwrap();
        assert_eq!(db.schema_version().unwrap() as usize, MIGRATIONS.len());
    }

    #[test]
    fn project_roundtrip_and_stats() {
        let db = Database::open_in_memory().unwrap();
        db.create_project("demo", "d", "rust", "/tmp/demo").unwrap();
        assert_eq!(db.list_projects().unwrap().len(), 1);
        assert_eq!(db.stats().unwrap().projects, 1);
    }

    #[test]
    fn keys_models_and_chat_persistence() {
        let db = Database::open_in_memory().unwrap();
        db.ensure_provider("groq", "Groq", "u").unwrap();
        let k = db.add_key("groq", "principal", "ref1").unwrap();
        assert!(db.active_key_for("groq").unwrap().is_some());
        db.set_key_status(&k, false).unwrap();
        assert!(db.active_key_for("groq").unwrap().is_none());

        db.upsert_model("groq", "m1", Some(true), Some(8000))
            .unwrap();
        db.upsert_model("groq", "m1", Some(false), None).unwrap();
        let m = db.list_models(None).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].is_free, Some(false));
        db.toggle_favorite("groq/m1").unwrap();
        assert!(db.list_models(Some("groq")).unwrap()[0].favorite);

        let c = db.create_conversation("hola", None).unwrap();
        db.add_message(&c.id, "user", "pregunta única", None, None)
            .unwrap();
        db.add_message(&c.id, "assistant", "respuesta", Some("groq"), Some("m1"))
            .unwrap();
        assert_eq!(db.list_messages(&c.id).unwrap().len(), 2);
        assert_eq!(db.list_conversations(Some("única")).unwrap().len(), 1);
        db.delete_last_assistant_message(&c.id).unwrap();
        assert_eq!(db.list_messages(&c.id).unwrap().len(), 1);
        db.delete_conversation(&c.id).unwrap();
        assert!(db.get_conversation(&c.id).is_err());
    }

    #[test]
    fn reset_provider_availability_clears_previous_checks() {
        let db = Database::open_in_memory().unwrap();
        db.ensure_provider("groq", "Groq", "u").unwrap();
        db.upsert_model("groq", "m1", Some(true), None).unwrap();
        db.set_model_availability("groq", "m1", true, Some(120), None)
            .unwrap();
        let checked = &db.list_models(Some("groq")).unwrap()[0];
        assert_eq!(checked.available, Some(true));
        assert!(checked.last_checked_at.is_some());
        assert!(checked.last_error.is_none());
        assert_eq!(db.reset_provider_availability("groq").unwrap(), 1);
        let m = &db.list_models(Some("groq")).unwrap()[0];
        assert_eq!(m.available, None);
        assert_eq!(m.latency_ms, None);
        assert_eq!(m.last_checked_at, None);
    }

    #[test]
    fn settings_and_model_failure_reason_persist() {
        let db = Database::open_in_memory().unwrap();
        assert_eq!(db.get_setting("auto_selected").unwrap(), None);
        db.set_setting("auto_selected", "groq\u{0}m1").unwrap();
        db.set_setting("auto_selected", "groq\u{0}m2").unwrap();
        assert_eq!(
            db.get_setting("auto_selected").unwrap().as_deref(),
            Some("groq\u{0}m2")
        );
        db.ensure_provider("groq", "Groq", "u").unwrap();
        db.ensure_model("groq", "m1").unwrap();
        db.set_model_availability("groq", "m1", false, None, Some("HTTP 404"))
            .unwrap();
        let m = &db.list_models(Some("groq")).unwrap()[0];
        assert_eq!(m.available, Some(false));
        assert_eq!(m.last_error.as_deref(), Some("HTTP 404"));
        assert!(m.last_checked_at.is_some());
    }
}

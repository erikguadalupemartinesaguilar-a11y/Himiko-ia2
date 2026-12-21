//! Gestor global y persistente de agentes de IA: reservas por tarea y estados
//! disponibles/ocupado/limitado/bloqueado. Es la única fuente de verdad para
//! Chat, Auto AI, AI Team, Projects y el Centro de IA.
use himiko_core::{HimikoError, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Reservation {
    pub agent_key: String,
    pub owner_kind: String,
    pub owner_id: String,
    pub label: String,
    pub acquired_at: i64,
    pub heartbeat_at: i64,
    /// `true` si la reserva ya existía al arrancar (proceso anterior interrumpido).
    pub recovered: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    Available,
    Busy,
    Limited,
    Blocked,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentStatus {
    pub agent_key: String,
    pub state: AgentState,
    pub reason: String,
    /// Fin del bloqueo/límite (epoch en segundos); `None` = hasta que se compruebe de nuevo.
    pub until_epoch: Option<i64>,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentView {
    pub agent_key: String,
    pub state: AgentState,
    pub reason: Option<String>,
    pub until_epoch: Option<i64>,
    pub reservation: Option<Reservation>,
}

fn db_err(e: rusqlite::Error) -> HimikoError {
    HimikoError::Database(e.to_string())
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub struct AgentManager {
    conn: Mutex<Connection>,
}

impl AgentManager {
    pub fn open(path: &str) -> Result<Self> {
        Self::init(Connection::open(path).map_err(db_err)?)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory().map_err(db_err)?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS reservations (
                agent_key TEXT PRIMARY KEY,
                owner_kind TEXT NOT NULL,
                owner_id TEXT NOT NULL,
                label TEXT NOT NULL DEFAULT '',
                acquired_at INTEGER NOT NULL,
                heartbeat_at INTEGER NOT NULL,
                recovered INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS agent_status (
                agent_key TEXT PRIMARY KEY,
                status TEXT NOT NULL,
                reason TEXT NOT NULL DEFAULT '',
                until_epoch INTEGER,
                updated_at INTEGER NOT NULL
             );",
        )
        .map_err(db_err)?;
        // Las reservas que sobreviven a un reinicio pertenecen a un proceso que ya no existe:
        // se conservan (no se liberan solas) y se marcan como recuperadas para revisión manual.
        conn.execute(
            "UPDATE reservations SET recovered = 1 WHERE recovered = 0",
            [],
        )
        .map_err(db_err)?;
        // Los escaneos antiguos creaban filas de estado con clave "proveedor/*": no son
        // agentes reales (no corresponden a ningún modelo) y se eliminan al arrancar.
        conn.execute("DELETE FROM agent_status WHERE agent_key LIKE '%/*'", [])
            .map_err(db_err)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn get_reservation(conn: &Connection, key: &str) -> Result<Option<Reservation>> {
        conn.query_row(
            "SELECT agent_key, owner_kind, owner_id, label, acquired_at, heartbeat_at, recovered
             FROM reservations WHERE agent_key = ?1",
            params![key],
            |r| {
                Ok(Reservation {
                    agent_key: r.get(0)?,
                    owner_kind: r.get(1)?,
                    owner_id: r.get(2)?,
                    label: r.get(3)?,
                    acquired_at: r.get(4)?,
                    heartbeat_at: r.get(5)?,
                    recovered: r.get::<_, i64>(6)? != 0,
                })
            },
        )
        .optional()
        .map_err(db_err)
    }

    fn get_status(conn: &Connection, key: &str) -> Result<Option<AgentStatus>> {
        conn.query_row(
            "SELECT agent_key, status, reason, until_epoch, updated_at FROM agent_status WHERE agent_key = ?1",
            params![key],
            |r| {
                let st: String = r.get(1)?;
                Ok(AgentStatus {
                    agent_key: r.get(0)?,
                    state: match st.as_str() {
                        "limited" => AgentState::Limited,
                        "blocked" => AgentState::Blocked,
                        "busy" => AgentState::Busy,
                        _ => AgentState::Available,
                    },
                    reason: r.get(2)?,
                    until_epoch: r.get(3)?,
                    updated_at: r.get(4)?,
                })
            },
        )
        .optional()
        .map_err(db_err)
    }

    /// Reserva atómica. Es idempotente para el mismo propietario y devuelve `Conflict` si otro
    /// propietario la tiene. Un estado bloqueado/limitado vigente impide reservar.
    pub fn reserve(
        &self,
        agent_key: &str,
        owner_kind: &str,
        owner_id: &str,
        label: &str,
    ) -> Result<Reservation> {
        if agent_key.trim().is_empty() || owner_id.trim().is_empty() {
            return Err(HimikoError::Invalid(
                "agente y propietario son obligatorios".into(),
            ));
        }
        let conn = self.conn.lock().unwrap();
        let t = now();
        if let Some(st) = Self::get_status(&conn, agent_key)? {
            if (st.state == AgentState::Limited || st.state == AgentState::Blocked)
                && st.until_epoch.map(|u| u > t).unwrap_or(true)
            {
                let kind = if st.state == AgentState::Blocked {
                    "bloqueado"
                } else {
                    "limitado"
                };
                return Err(HimikoError::RateLimited(format!(
                    "{agent_key} está {kind}: {}",
                    st.reason
                )));
            }
        }
        if let Some(r) = Self::get_reservation(&conn, agent_key)? {
            if r.owner_id == owner_id {
                conn.execute(
                    "UPDATE reservations SET heartbeat_at = ?2 WHERE agent_key = ?1",
                    params![agent_key, t],
                )
                .map_err(db_err)?;
                return Ok(Reservation {
                    heartbeat_at: t,
                    ..r
                });
            }
            return Err(HimikoError::Conflict(format!(
                "{} está ocupado por {} ({})",
                agent_key,
                if r.label.is_empty() {
                    &r.owner_kind
                } else {
                    &r.label
                },
                if r.recovered {
                    "reserva recuperada tras reinicio"
                } else {
                    "tarea en curso"
                }
            )));
        }
        conn.execute(
            "INSERT INTO reservations (agent_key, owner_kind, owner_id, label, acquired_at, heartbeat_at, recovered)
             VALUES (?1,?2,?3,?4,?5,?5,0)",
            params![agent_key, owner_kind, owner_id, label, t],
        )
        .map_err(db_err)?;
        Ok(Reservation {
            agent_key: agent_key.into(),
            owner_kind: owner_kind.into(),
            owner_id: owner_id.into(),
            label: label.into(),
            acquired_at: t,
            heartbeat_at: t,
            recovered: false,
        })
    }

    pub fn heartbeat(&self, agent_key: &str, owner_id: &str) -> Result<bool> {
        let conn = self.conn.lock().unwrap();
        let n = conn
            .execute(
                "UPDATE reservations SET heartbeat_at = ?3 WHERE agent_key = ?1 AND owner_id = ?2",
                params![agent_key, owner_id, now()],
            )
            .map_err(db_err)?;
        Ok(n > 0)
    }

    /// Libera una reserva. Sin `force`, solo el propietario actual y nunca una reserva recuperada
    /// (para esas hace falta confirmación explícita desde el Centro de IA).
    pub fn release(&self, agent_key: &str, owner_id: Option<&str>, force: bool) -> Result<bool> {
        let conn = self.conn.lock().unwrap();
        let Some(r) = Self::get_reservation(&conn, agent_key)? else {
            return Ok(false);
        };
        if force {
            conn.execute(
                "DELETE FROM reservations WHERE agent_key = ?1",
                params![agent_key],
            )
            .map_err(db_err)?;
            return Ok(true);
        }
        if r.recovered {
            return Err(HimikoError::Conflict(format!(
                "{} tiene una reserva recuperada tras un reinicio; confírmala para liberarla",
                agent_key
            )));
        }
        if let Some(owner) = owner_id {
            if r.owner_id != owner {
                return Err(HimikoError::Conflict(format!(
                    "la reserva de {agent_key} pertenece a otra tarea"
                )));
            }
        }
        conn.execute(
            "DELETE FROM reservations WHERE agent_key = ?1",
            params![agent_key],
        )
        .map_err(db_err)?;
        Ok(true)
    }

    /// Marca limitado/bloqueado hasta `until_epoch` (o hasta nueva comprobación si es `None`).
    pub fn mark_status(
        &self,
        agent_key: &str,
        state: AgentState,
        reason: &str,
        until_epoch: Option<i64>,
    ) -> Result<()> {
        if state == AgentState::Available {
            return self.clear_status(agent_key);
        }
        let s = match state {
            AgentState::Limited => "limited",
            AgentState::Blocked => "blocked",
            AgentState::Busy => "busy",
            AgentState::Available => "available",
        };
        self.conn
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO agent_status (agent_key, status, reason, until_epoch, updated_at)
                 VALUES (?1,?2,?3,?4,?5)
                 ON CONFLICT(agent_key) DO UPDATE SET status=excluded.status, reason=excluded.reason,
                    until_epoch=excluded.until_epoch, updated_at=excluded.updated_at",
                params![agent_key, s, reason, until_epoch, now()],
            )
            .map_err(db_err)?;
        Ok(())
    }

    pub fn clear_status(&self, agent_key: &str) -> Result<()> {
        self.conn
            .lock()
            .unwrap()
            .execute(
                "DELETE FROM agent_status WHERE agent_key = ?1",
                params![agent_key],
            )
            .map_err(db_err)?;
        Ok(())
    }

    /// Al validar o añadir una clave nueva de un proveedor se limpian sus bloqueos/límites.
    pub fn clear_provider_status(&self, provider_id: &str) -> Result<usize> {
        let prefix = format!("{provider_id}/");
        let n = self
            .conn
            .lock()
            .unwrap()
            .execute(
                "DELETE FROM agent_status WHERE agent_key LIKE ?1 || '%'",
                params![prefix],
            )
            .map_err(db_err)?;
        Ok(n)
    }

    /// Estado efectivo de un agente concreto (limpia límites caducados).
    pub fn view(&self, agent_key: &str) -> Result<AgentView> {
        let conn = self.conn.lock().unwrap();
        let t = now();
        let reservation = Self::get_reservation(&conn, agent_key)?;
        let status = Self::get_status(&conn, agent_key)?;
        let (state, reason, until_epoch) = match status {
            Some(s)
                if (s.state == AgentState::Limited || s.state == AgentState::Blocked)
                    && s.until_epoch.map(|u| u > t).unwrap_or(true) =>
            {
                (s.state, Some(s.reason), s.until_epoch)
            }
            _ if reservation.is_some() => (AgentState::Busy, None, None),
            _ => (AgentState::Available, None, None),
        };
        Ok(AgentView {
            agent_key: agent_key.into(),
            state,
            reason,
            until_epoch,
            reservation,
        })
    }

    /// Vista global combinada con las claves conocidas (normalmente todos los modelos).
    pub fn snapshot(&self, keys: &[String]) -> Result<Vec<AgentView>> {
        let mut all: Vec<String> = keys.to_vec();
        {
            let conn = self.conn.lock().unwrap();
            let mut st = conn
                .prepare(
                    "SELECT agent_key FROM reservations UNION SELECT agent_key FROM agent_status",
                )
                .map_err(db_err)?;
            let rows = st
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(db_err)?;
            for k in rows {
                let k = k.map_err(db_err)?;
                if !all.contains(&k) {
                    all.push(k);
                }
            }
            drop(st);
            drop(conn);
        }
        all.sort();
        all.iter().map(|k| self.view(k)).collect()
    }

    /// Todas las reservas actuales (incluidas las recuperadas).
    pub fn reservations(&self) -> Result<Vec<Reservation>> {
        let conn = self.conn.lock().unwrap();
        let mut st = conn
            .prepare("SELECT agent_key, owner_kind, owner_id, label, acquired_at, heartbeat_at, recovered FROM reservations ORDER BY agent_key")
            .map_err(db_err)?;
        let rows = st
            .query_map([], |r| {
                Ok(Reservation {
                    agent_key: r.get(0)?,
                    owner_kind: r.get(1)?,
                    owner_id: r.get(2)?,
                    label: r.get(3)?,
                    acquired_at: r.get(4)?,
                    heartbeat_at: r.get(5)?,
                    recovered: r.get::<_, i64>(6)? != 0,
                })
            })
            .map_err(db_err)?;
        rows.collect::<std::result::Result<_, _>>().map_err(db_err)
    }

    /// Libera únicamente las reservas marcadas como recuperadas tras un reinicio.
    pub fn reset_recovered(&self) -> Result<usize> {
        let n = self
            .conn
            .lock()
            .unwrap()
            .execute("DELETE FROM reservations WHERE recovered = 1", [])
            .map_err(db_err)?;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserve_is_exclusive_and_idempotent_for_owner() {
        let m = AgentManager::open_in_memory().unwrap();
        let r = m.reserve("mock/m1", "chat", "conv1", "Chat").unwrap();
        assert!(!r.recovered);
        assert!(m.reserve("mock/m1", "chat", "conv1", "Chat").is_ok());
        match m.reserve("mock/m1", "team", "run1", "Equipo") {
            Err(HimikoError::Conflict(msg)) => assert!(msg.contains("ocupado")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn release_checks_owner_and_recovered_is_manual() {
        let m = AgentManager::open_in_memory().unwrap();
        m.reserve("mock/m1", "chat", "owner1", "x").unwrap();
        assert!(matches!(
            m.release("mock/m1", Some("otro"), false),
            Err(HimikoError::Conflict(_))
        ));
        assert!(m.release("mock/m1", Some("owner1"), false).unwrap());
        assert!(!m.release("mock/m1", Some("owner1"), false).unwrap());

        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("agents.db");
        let p = path.to_string_lossy().to_string();
        {
            let m = AgentManager::open(&p).unwrap();
            m.reserve("mock/m2", "team", "run", "tarea").unwrap();
        }
        let m2 = AgentManager::open(&p).unwrap();
        let r = m2.reservations().unwrap();
        assert_eq!(r.len(), 1);
        assert!(
            r[0].recovered,
            "las reservas previas al reinicio se marcan recuperadas"
        );
        assert!(matches!(
            m2.release("mock/m2", None, false),
            Err(HimikoError::Conflict(_))
        ));
        assert_eq!(m2.reset_recovered().unwrap(), 1);
        assert!(m2.reservations().unwrap().is_empty());
        assert_eq!(m2.view("mock/m2").unwrap().state, AgentState::Available);
    }

    #[test]
    fn limited_and_blocked_states_gate_reservations() {
        let m = AgentManager::open_in_memory().unwrap();
        m.mark_status("mock/m1", AgentState::Limited, "429", Some(now() + 60))
            .unwrap();
        assert!(matches!(
            m.reserve("mock/m1", "chat", "c", "chat"),
            Err(HimikoError::RateLimited(_))
        ));
        assert_eq!(m.view("mock/m1").unwrap().state, AgentState::Limited);
        assert_eq!(m.clear_provider_status("mock").unwrap(), 1);
        assert!(m.reserve("mock/m1", "chat", "c", "chat").is_ok());
        assert_eq!(m.view("mock/m1").unwrap().state, AgentState::Busy);

        // Un límite caducado no bloquea.
        m.mark_status("mock/m2", AgentState::Blocked, "401", Some(now() - 1))
            .unwrap();
        assert!(m.reserve("mock/m2", "chat", "c", "chat").is_ok());
    }

    #[test]
    fn snapshot_merges_known_keys_and_existing_rows() {
        let m = AgentManager::open_in_memory().unwrap();
        m.reserve("mock/a", "chat", "c1", "Chat").unwrap();
        m.mark_status("mock/b", AgentState::Blocked, "401", None)
            .unwrap();
        let s = m
            .snapshot(&["mock/a".into(), "mock/b".into(), "mock/c".into()])
            .unwrap();
        let state = |k: &str| s.iter().find(|v| v.agent_key == k).unwrap().state;
        assert_eq!(state("mock/a"), AgentState::Busy);
        assert_eq!(state("mock/b"), AgentState::Blocked);
        assert_eq!(state("mock/c"), AgentState::Available);
    }

    #[test]
    fn legacy_provider_wildcard_statuses_are_removed_on_open() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("agents.db").to_string_lossy().to_string();
        {
            let m = AgentManager::open(&p).unwrap();
            // Filas que dejaban los escaneos antiguos: no corresponden a ningún modelo real.
            m.mark_status("mock/*", AgentState::Blocked, "catálogo caído", None)
                .unwrap();
            m.mark_status("mock/m1", AgentState::Blocked, "clave rechazada", None)
                .unwrap();
        }
        let m2 = AgentManager::open(&p).unwrap();
        assert_eq!(m2.view("mock/*").unwrap().state, AgentState::Available);
        assert_eq!(m2.view("mock/m1").unwrap().state, AgentState::Blocked);
    }
}

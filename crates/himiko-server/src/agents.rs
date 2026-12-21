//! Agentes globales y Centro de IA: estado único de todos los modelos, uso local,
//! cuotas informadas por el proveedor, ejecuciones de equipo y liberación manual.
use crate::{agent_key, bad, ApiResult, St};
use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

fn known_agent_keys(st: &St) -> himiko_core::Result<Vec<String>> {
    let db = st.db.lock().unwrap();
    Ok(db
        .list_models(None)?
        .into_iter()
        .map(|m| agent_key(&m.provider_id, &m.name))
        .collect())
}

async fn list(State(st): State<St>) -> ApiResult {
    let keys = known_agent_keys(&st)?;
    let agents = st.agents.snapshot(&keys)?;
    let reservations = st.agents.reservations()?;
    Ok(Json(
        json!({"agents": agents, "reservations": reservations}),
    ))
}

#[derive(Deserialize)]
struct ReleaseBody {
    agent_key: String,
    owner_id: Option<String>,
    force: Option<bool>,
}
async fn release(State(st): State<St>, Json(b): Json<ReleaseBody>) -> ApiResult {
    if b.agent_key.trim().is_empty() {
        return Err(bad("falta agent_key"));
    }
    let released = st.agents.release(
        &b.agent_key,
        b.owner_id.as_deref(),
        b.force.unwrap_or(false),
    )?;
    Ok(Json(json!({"released": released})))
}

async fn reset(State(st): State<St>) -> ApiResult {
    let cleared = st.agents.reset_recovered()?;
    Ok(Json(json!({"cleared": cleared})))
}

/// Permite reintentar un agente limitado/bloqueado sin esperar (p. ej. tras cambiar de red).
#[derive(Deserialize)]
struct ClearBody {
    agent_key: String,
}
async fn clear_status(State(st): State<St>, Json(b): Json<ClearBody>) -> ApiResult {
    let (provider, _) = b
        .agent_key
        .split_once('/')
        .ok_or_else(|| bad("agent_key debe ser proveedor/modelo"))?;
    let n = st.agents.clear_provider_status(provider)?;
    Ok(Json(json!({"cleared": n})))
}

/// Instantánea completa para el Centro de IA. Cada dato indica su origen: nunca se mezclan
/// estimaciones locales con cifras del proveedor ni se inventan cuotas.
async fn ai_center(State(st): State<St>) -> ApiResult {
    let keys = known_agent_keys(&st)?;
    let agents = st.agents.snapshot(&keys)?;
    let (usage, quota, models, keys_rows, customs, runs) = {
        let db = st.db.lock().unwrap();
        (
            db.list_usage()?,
            db.list_quota()?,
            db.list_models(None)?,
            db.list_keys()?,
            db.list_custom_providers()?,
            db.list_team_runs(20)?,
        )
    };

    let mut providers: Vec<Value> = ai_providers::catalog()
        .into_iter()
        .map(|p| {
            json!({
                "id": p.id, "name": p.name, "key_required": p.key_required, "custom": false,
                "keys": keys_rows.iter().filter(|k| k.provider_id == p.id).count(),
                "active_keys": keys_rows.iter().filter(|k| k.provider_id == p.id && k.active).count(),
            })
        })
        .collect();
    for c in customs {
        providers.push(json!({
            "id": c.id, "name": c.name, "key_required": true, "custom": true,
            "keys": keys_rows.iter().filter(|k| k.provider_id == c.id).count(),
            "active_keys": keys_rows.iter().filter(|k| k.provider_id == c.id && k.active).count(),
        }));
    }
    for p in providers.iter_mut() {
        let id = p["id"].as_str().unwrap_or_default().to_string();
        let prefix = format!("{id}/");
        let mine: Vec<_> = agents
            .iter()
            .filter(|a| a.agent_key.starts_with(&prefix))
            .collect();
        p["models"] = json!(models.iter().filter(|m| m.provider_id == id).count());
        p["available"] = json!(mine
            .iter()
            .filter(|a| a.state == agent_manager::AgentState::Available)
            .count());
        p["busy"] = json!(mine
            .iter()
            .filter(|a| a.state == agent_manager::AgentState::Busy)
            .count());
        p["limited"] = json!(mine
            .iter()
            .filter(|a| a.state == agent_manager::AgentState::Limited)
            .count());
        p["blocked"] = json!(mine
            .iter()
            .filter(|a| a.state == agent_manager::AgentState::Blocked)
            .count());
        // Uso agregado por proveedor, separando SIEMPRE la base.
        let sum = |basis: &str, field: &str| -> u64 {
            usage
                .iter()
                .filter(|u| u.provider_id == id && u.basis == basis)
                .map(|u| match field {
                    "tokens_in" => u.tokens_in,
                    "tokens_out" => u.tokens_out,
                    _ => u.requests,
                })
                .sum()
        };
        p["usage_local"] = json!({
            "requests": sum("local", "requests"),
            "tokens_in": sum("local", "tokens_in"),
            "tokens_out": sum("local", "tokens_out"),
        });
        p["usage_provider"] = json!({
            "requests": sum("provider", "requests"),
            "tokens_in": sum("provider", "tokens_in"),
            "tokens_out": sum("provider", "tokens_out"),
        });
    }

    let count_state = |s: agent_manager::AgentState| agents.iter().filter(|a| a.state == s).count();
    let sum_basis = |basis: &str, field: &str| -> u64 {
        usage
            .iter()
            .filter(|u| u.basis == basis)
            .map(|u| match field {
                "tokens_in" => u.tokens_in,
                "tokens_out" => u.tokens_out,
                _ => u.requests,
            })
            .sum()
    };
    Ok(Json(json!({
        "agents": agents,
        "providers": providers,
        "usage": usage,
        "quota": quota,
        "team_runs": runs,
        "totals": {
            "agents": agents.len(),
            "available": count_state(agent_manager::AgentState::Available),
            "busy": count_state(agent_manager::AgentState::Busy),
            "limited": count_state(agent_manager::AgentState::Limited),
            "blocked": count_state(agent_manager::AgentState::Blocked),
            "recovered_reservations": agents.iter().filter(|a| a.reservation.as_ref().map(|r| r.recovered).unwrap_or(false)).count(),
            "usage_local": {
                "requests": sum_basis("local", "requests"),
                "tokens_in": sum_basis("local", "tokens_in"),
                "tokens_out": sum_basis("local", "tokens_out"),
            },
            "usage_provider": {
                "requests": sum_basis("provider", "requests"),
                "tokens_in": sum_basis("provider", "tokens_in"),
                "tokens_out": sum_basis("provider", "tokens_out"),
            },
        }
    })))
}

/// Detalle de una ejecución del equipo (para consultar checkpoints o reanudar).
async fn team_run(State(st): State<St>, Path(id): Path<String>) -> ApiResult {
    let run = st.db.lock().unwrap().get_team_run(&id)?;
    let checkpoint: Value = run
        .checkpoint_json
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_else(|| json!({}));
    Ok(Json(json!({
        "run": run,
        "steps": checkpoint["steps"].clone(),
        "agents": checkpoint["agents"].clone(),
        "allow_paid": checkpoint["allow_paid"].clone(),
    })))
}

/// Ejecuciones del equipo guardadas (incluye agentes y autorización de pago) para poder
/// listarlas y reanudarlas aunque la interfaz se haya recargado.
async fn team_runs(State(st): State<St>) -> ApiResult {
    let runs = st.db.lock().unwrap().list_team_runs(50)?;
    let out: Vec<Value> = runs
        .into_iter()
        .map(|run| {
            let checkpoint: Value = run
                .checkpoint_json
                .as_deref()
                .and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or_else(|| json!({}));
            json!({
                "id": run.id,
                "task": run.task,
                "status": run.status,
                "provider": run.provider,
                "model": run.model,
                "current_step": run.current_step,
                "error": run.error,
                "created_at": run.created_at,
                "updated_at": run.updated_at,
                "steps": checkpoint["steps"].clone(),
                "agents": checkpoint["agents"].clone(),
                "allow_paid": checkpoint["allow_paid"].clone(),
            })
        })
        .collect();
    Ok(Json(json!(out)))
}

pub fn routes() -> Router<St> {
    Router::new()
        .route("/api/agents", get(list))
        .route("/api/agents/release", post(release))
        .route("/api/agents/reset", post(reset))
        .route("/api/agents/clear", post(clear_status))
        .route("/api/ai-center", get(ai_center))
        .route("/api/team/runs", get(team_runs))
        .route("/api/team/runs/:id", get(team_run))
}

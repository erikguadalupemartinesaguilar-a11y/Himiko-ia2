//! GitHub (device flow, repos, PR, Actions) y Git remoto. El token vive solo en el almacén cifrado.
use crate::projects::sandbox;
use crate::{bad, ApiResult, St};
use axum::extract::{Path, Query, State};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use himiko_core::HimikoError;
use serde::Deserialize;
use serde_json::{json, Value};

const TOKEN: &str = "github:token";
const CLIENT_ID: &str = "github:client_id";

fn token(st: &St) -> himiko_core::Result<String> {
    st.secrets
        .get(TOKEN)?
        .ok_or_else(|| HimikoError::Security("GitHub no está conectado".into()))
}
fn valid_repo(r: &str) -> bool {
    let ok = |s: &str| {
        !s.is_empty()
            && s != "."
            && s != ".."
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    };
    matches!(r.split_once('/'), Some((o, n)) if ok(o) && ok(n) && !n.contains('/'))
}
fn valid_ref(r: &str) -> bool {
    !r.is_empty()
        && !r.starts_with('-')
        && r.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c))
        && !r.contains("..")
}

async fn gh(st: &St, req: himiko_core::HttpRequest) -> himiko_core::Result<Value> {
    let body = net::send_ok(&st.http, &req).await?;
    serde_json::from_str(&body).map_err(|e| HimikoError::Invalid(e.to_string()))
}

async fn status(State(st): State<St>) -> ApiResult {
    Ok(Json(
        json!({"connected": st.secrets.get(TOKEN)?.is_some(), "client_id_set": st.secrets.get(CLIENT_ID)?.is_some()}),
    ))
}
#[derive(Deserialize)]
struct ClientBody {
    client_id: String,
}
async fn set_client(State(st): State<St>, Json(b): Json<ClientBody>) -> ApiResult {
    if b.client_id.trim().is_empty() {
        return Err(bad("client_id vacío"));
    }
    st.secrets.put(CLIENT_ID, b.client_id.trim())?;
    Ok(Json(json!({"ok":true})))
}
async fn device_start(State(st): State<St>) -> ApiResult {
    let cid = st.secrets.get(CLIENT_ID)?.ok_or_else(|| {
        bad("configura primero el Client ID de tu GitHub OAuth App (con Device Flow activado)")
    })?;
    let v = gh(
        &st,
        github_manager::device_code_request(&cid, "repo workflow"),
    )
    .await?;
    Ok(Json(
        json!({"device_code":v["device_code"],"user_code":v["user_code"],"verification_uri":v["verification_uri"],"interval":v["interval"],"expires_in":v["expires_in"]}),
    ))
}
#[derive(Deserialize)]
struct PollBody {
    device_code: String,
}
async fn device_poll(State(st): State<St>, Json(b): Json<PollBody>) -> ApiResult {
    use github_manager::DevicePoll::*;
    let cid = st
        .secrets
        .get(CLIENT_ID)?
        .ok_or_else(|| bad("falta el Client ID"))?;
    let body = net::send_ok(
        &st.http,
        &github_manager::device_token_request(&cid, &b.device_code),
    )
    .await?;
    Ok(Json(match github_manager::parse_device_poll(&body)? {
        Token(t) => {
            st.secrets.put(TOKEN, &t)?;
            json!({"state":"connected"})
        }
        Pending => json!({"state":"pending"}),
        SlowDown => json!({"state":"slow_down"}),
        Failed(m) => json!({"state":"failed","message":m}),
    }))
}
async fn logout(State(st): State<St>) -> ApiResult {
    st.secrets.delete(TOKEN)?;
    Ok(Json(json!({"ok":true})))
}
async fn repos(State(st): State<St>) -> ApiResult {
    let v = gh(&st, github_manager::list_repos(&token(&st)?)).await?;
    Ok(Json(json!(v.as_array().cloned().unwrap_or_default().iter().map(|r| json!({"full_name":r["full_name"],"private":r["private"],"default_branch":r["default_branch"],"description":r["description"]})).collect::<Vec<_>>())))
}
#[derive(Deserialize)]
struct NewRepo {
    name: String,
    private: bool,
}
async fn new_repo(State(st): State<St>, Json(b): Json<NewRepo>) -> ApiResult {
    let v = gh(
        &st,
        github_manager::create_repo(&token(&st)?, &b.name, b.private),
    )
    .await?;
    Ok(Json(
        json!({"full_name":v["full_name"],"clone_url":v["clone_url"]}),
    ))
}
#[derive(Deserialize)]
struct RepoQ {
    repo: String,
    run_id: Option<u64>,
}
async fn runs(State(st): State<St>, Query(q): Query<RepoQ>) -> ApiResult {
    if !valid_repo(&q.repo) {
        return Err(bad("repositorio inválido"));
    }
    let t = token(&st)?;
    if let Some(run) = q.run_id {
        let v = gh(&st, github_manager::list_run_artifacts(&t, &q.repo, run)).await?;
        return Ok(Json(json!(v["artifacts"].as_array().cloned().unwrap_or_default().iter().map(|a| json!({"id":a["id"],"name":a["name"],"size":a["size_in_bytes"],"expired":a["expired"]})).collect::<Vec<_>>())));
    }
    let v = gh(&st, github_manager::list_workflow_runs(&t, &q.repo)).await?;
    Ok(Json(json!(v["workflow_runs"].as_array().cloned().unwrap_or_default().iter().map(|r| json!({"id":r["id"],"name":r["name"],"status":r["status"],"conclusion":r["conclusion"],"branch":r["head_branch"],"url":r["html_url"],"created_at":r["created_at"]})).collect::<Vec<_>>())))
}
#[derive(Deserialize)]
struct PrBody {
    repo: String,
    title: String,
    head: String,
    base: String,
    body: Option<String>,
}
async fn pr(State(st): State<St>, Json(b): Json<PrBody>) -> ApiResult {
    if !valid_repo(&b.repo) {
        return Err(bad("repositorio inválido"));
    }
    let v = gh(
        &st,
        github_manager::create_pull_request(
            &token(&st)?,
            &b.repo,
            &b.title,
            &b.head,
            &b.base,
            b.body.as_deref().unwrap_or(""),
        ),
    )
    .await?;
    Ok(Json(json!({"url":v["html_url"],"number":v["number"]})))
}

#[derive(Deserialize)]
struct CloneBody {
    repo: String,
}
async fn clone_repo(State(st): State<St>, Json(b): Json<CloneBody>) -> ApiResult {
    if !valid_repo(&b.repo) {
        return Err(bad("repositorio inválido"));
    }
    let t = token(&st)?;
    let dir = st
        .data_dir
        .join("projects")
        .join(uuid::Uuid::new_v4().to_string());
    let (d2, repo) = (dir.clone(), b.repo.clone());
    std::fs::create_dir_all(&dir).map_err(|e| HimikoError::Security(e.to_string()))?;
    let res = tokio::task::spawn_blocking(move || {
        let url = format!("https://github.com/{repo}.git");
        // Clon completo vía libgit2: los superficiales impedirían el push posterior.
        git_engine::remote::clone(&url, &d2, &t)
    })
    .await
    .map_err(|e| HimikoError::Invalid(e.to_string()))?;
    if let Err(e) = res {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(e.into());
    }
    let name = b.repo.rsplit('/').next().unwrap_or("repo").to_string();
    let p =
        st.db
            .lock()
            .unwrap()
            .create_project(&name, &b.repo, "mixed", &dir.to_string_lossy())?;
    Ok(Json(json!(p)))
}
#[derive(Deserialize)]
struct SyncBody {
    /// `owner/repo`; se fija como `origin` si aún no existe.
    repo: String,
    branch: String,
}
async fn sync(
    State(st): State<St>,
    Path((id, op)): Path<(String, String)>,
    Json(b): Json<SyncBody>,
) -> ApiResult {
    if !valid_repo(&b.repo) || !valid_ref(&b.branch) {
        return Err(bad("repositorio o rama inválidos"));
    }
    if op != "push" && op != "pull" {
        return Err(bad("operación desconocida"));
    }
    let t = token(&st)?;
    let (_, dir) = sandbox(&st, &id)?;
    let out = tokio::task::spawn_blocking(move || {
        let url = format!("https://github.com/{}.git", b.repo);
        git_engine::remote::ensure_origin(&dir, &url)?;
        if op == "push" {
            git_engine::remote::push(&dir, &b.branch, &t)
        } else {
            git_engine::remote::pull_ff_only(&dir, &b.branch, &t)
        }
    })
    .await
    .map_err(|e| HimikoError::Invalid(e.to_string()))??;
    Ok(Json(json!({"output":out})))
}

pub fn routes() -> Router<St> {
    Router::new()
        .route("/api/github/status", get(status))
        .route("/api/github/client-id", post(set_client))
        .route("/api/github/device/start", post(device_start))
        .route("/api/github/device/poll", post(device_poll))
        .route("/api/github/token", delete(logout))
        .route("/api/github/repos", get(repos).post(new_repo))
        .route("/api/github/runs", get(runs))
        .route("/api/github/pr", post(pr))
        .route("/api/github/clone", post(clone_repo))
        .route("/api/projects/:id/git/remote/:op", post(sync))
}

#[cfg(test)]
mod tests {
    use super::{valid_ref, valid_repo};

    #[test]
    fn repo_names_are_strictly_validated() {
        assert!(valid_repo("octocat/Hello-World.rs"));
        for bad in [
            "", "solo", "a/b/c", "../..", "./x", "a/..", "a b/c", "a/b c", "a/b?x=1", "a/b#",
        ] {
            assert!(!valid_repo(bad), "{bad}");
        }
    }

    #[test]
    fn ref_names_cannot_inject_options_or_traverse() {
        assert!(valid_ref("android-apk-build"));
        for bad in ["", "-rf", "a..b", "a b", "a;b"] {
            assert!(!valid_ref(bad), "{bad}");
        }
    }
}

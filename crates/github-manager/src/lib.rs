//! GitHub: constructores de peticiones (Device Flow, repos, PRs, Actions) y protección de secretos.
use himiko_core::{HimikoError, HttpRequest, Result};
use serde_json::{json, Value};

const API: &str = "https://api.github.com";

fn api(method: &str, path: &str, token: &str, body: Option<Value>) -> HttpRequest {
    HttpRequest {
        method: method.into(),
        url: format!("{API}{path}"),
        headers: vec![
            ("Authorization".into(), format!("Bearer {token}")),
            ("Accept".into(), "application/vnd.github+json".into()),
            ("X-GitHub-Api-Version".into(), "2022-11-28".into()),
            ("User-Agent".into(), "himiko-ai-hub".into()),
        ],
        body: body.map(|b| b.to_string()),
    }
}

fn form(url: &str, fields: &[(&str, &str)]) -> HttpRequest {
    HttpRequest {
        method: "POST".into(),
        url: url.into(),
        headers: vec![
            ("Accept".into(), "application/json".into()),
            (
                "Content-Type".into(),
                "application/x-www-form-urlencoded".into(),
            ),
        ],
        body: Some(
            fields
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("&"),
        ),
    }
}

pub fn device_code_request(client_id: &str, scope: &str) -> HttpRequest {
    form(
        "https://github.com/login/device/code",
        &[("client_id", client_id), ("scope", scope)],
    )
}

pub fn device_token_request(client_id: &str, device_code: &str) -> HttpRequest {
    form(
        "https://github.com/login/oauth/access_token",
        &[
            ("client_id", client_id),
            ("device_code", device_code),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ],
    )
}

#[derive(Debug, PartialEq, Eq)]
pub enum DevicePoll {
    Token(String),
    Pending,
    SlowDown,
    Failed(String),
}

pub fn parse_device_poll(body: &str) -> Result<DevicePoll> {
    let v: Value = serde_json::from_str(body).map_err(|e| HimikoError::NotFound(e.to_string()))?;
    if let Some(t) = v["access_token"].as_str() {
        return Ok(DevicePoll::Token(t.into()));
    }
    Ok(match v["error"].as_str() {
        Some("authorization_pending") => DevicePoll::Pending,
        Some("slow_down") => DevicePoll::SlowDown,
        Some(e) => DevicePoll::Failed(e.into()),
        None => DevicePoll::Failed("respuesta desconocida".into()),
    })
}

pub fn list_repos(token: &str) -> HttpRequest {
    api("GET", "/user/repos?per_page=100&sort=updated", token, None)
}

pub fn create_repo(token: &str, name: &str, private: bool) -> HttpRequest {
    api(
        "POST",
        "/user/repos",
        token,
        Some(json!({ "name": name, "private": private })),
    )
}

pub fn create_pull_request(
    token: &str,
    repo: &str,
    title: &str,
    head: &str,
    base: &str,
    body: &str,
) -> HttpRequest {
    api(
        "POST",
        &format!("/repos/{repo}/pulls"),
        token,
        Some(json!({ "title": title, "head": head, "base": base, "body": body })),
    )
}

pub fn list_workflow_runs(token: &str, repo: &str) -> HttpRequest {
    api(
        "GET",
        &format!("/repos/{repo}/actions/runs?per_page=20"),
        token,
        None,
    )
}
pub fn list_run_artifacts(token: &str, repo: &str, run_id: u64) -> HttpRequest {
    api(
        "GET",
        &format!("/repos/{repo}/actions/runs/{run_id}/artifacts"),
        token,
        None,
    )
}
pub fn download_artifact(token: &str, repo: &str, artifact_id: u64) -> HttpRequest {
    api(
        "GET",
        &format!("/repos/{repo}/actions/artifacts/{artifact_id}/zip"),
        token,
        None,
    )
}
pub fn dispatch_workflow(
    token: &str,
    repo: &str,
    workflow_file: &str,
    git_ref: &str,
) -> HttpRequest {
    api(
        "POST",
        &format!("/repos/{repo}/actions/workflows/{workflow_file}/dispatches"),
        token,
        Some(json!({ "ref": git_ref })),
    )
}

/// Una ejecución solo cuenta como APK listo si terminó con éxito y hay artefactos reales.
pub fn run_has_artifacts(artifacts_body: &str) -> bool {
    serde_json::from_str::<Value>(artifacts_body)
        .ok()
        .and_then(|v| v["total_count"].as_u64())
        .map(|n| n > 0)
        .unwrap_or(false)
}

/// Rutas que nunca deben subirse a un repositorio.
pub fn is_secret_path(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    name == ".env"
        || name.starts_with(".env.")
        || name.ends_with(".jks")
        || name.ends_with(".keystore")
        || name.ends_with(".pem")
        || name.ends_with(".p12")
        || name == "keystore.properties"
        || name == "local.properties"
        || name.starts_with("id_rsa")
        || name == "credentials.json"
}

pub fn filter_pushable(paths: &[String]) -> (Vec<&String>, Vec<&String>) {
    paths.iter().partition(|p| !is_secret_path(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_flow_requests() {
        let r = device_code_request("cid", "repo workflow");
        assert_eq!(r.url, "https://github.com/login/device/code");
        assert!(r.body.unwrap().contains("client_id=cid"));
        assert!(device_token_request("c", "d")
            .body
            .unwrap()
            .contains("grant_type=urn:ietf"));
    }

    #[test]
    fn parses_poll_states() {
        assert_eq!(
            parse_device_poll(r#"{"access_token":"t"}"#).unwrap(),
            DevicePoll::Token("t".into())
        );
        assert_eq!(
            parse_device_poll(r#"{"error":"authorization_pending"}"#).unwrap(),
            DevicePoll::Pending
        );
        assert_eq!(
            parse_device_poll(r#"{"error":"slow_down"}"#).unwrap(),
            DevicePoll::SlowDown
        );
        assert_eq!(
            parse_device_poll(r#"{"error":"expired_token"}"#).unwrap(),
            DevicePoll::Failed("expired_token".into())
        );
    }

    #[test]
    fn api_requests() {
        let r = create_pull_request("t", "o/r", "T", "feat", "main", "b");
        assert_eq!(r.url, "https://api.github.com/repos/o/r/pulls");
        assert!(r
            .headers
            .iter()
            .any(|(k, v)| k == "Authorization" && v == "Bearer t"));
        assert!(dispatch_workflow("t", "o/r", "build.yml", "main")
            .url
            .ends_with("/workflows/build.yml/dispatches"));
    }

    #[test]
    fn artifacts_check() {
        assert!(run_has_artifacts(r#"{"total_count":1}"#));
        assert!(!run_has_artifacts(r#"{"total_count":0}"#));
        assert!(!run_has_artifacts("basura"));
    }

    #[test]
    fn secrets_never_pushed() {
        let paths: Vec<String> = [
            "src/a.rs",
            ".env",
            "app/release.jks",
            "keystore.properties",
            "config/.env.local",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let (ok, blocked) = filter_pushable(&paths);
        assert_eq!(ok.len(), 1);
        assert_eq!(blocked.len(), 4);
    }
}

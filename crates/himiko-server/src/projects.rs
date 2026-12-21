use crate::{bad, complete, ApiError, ApiResult, St};
use ai_providers::ChatMessage;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use coding_agent::{Approval, ChangeSet, FileChange};
use file_manager::Sandbox;
use git_engine::Repo;
use himiko_core::HimikoError;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

pub(crate) fn sandbox(st: &St, id: &str) -> himiko_core::Result<(Sandbox, std::path::PathBuf)> {
    let p = st.db.lock().unwrap().get_project(id)?;
    let path = std::path::PathBuf::from(p.path);
    Ok((Sandbox::new(&path)?, path))
}

#[derive(Deserialize)]
struct NewProject {
    name: String,
    description: Option<String>,
    language: Option<String>,
}
async fn create(State(st): State<St>, Json(b): Json<NewProject>) -> ApiResult {
    let name = b.name.trim();
    if name.is_empty() || name.len() > 80 {
        return Err(bad("nombre de proyecto inválido"));
    }
    let dir = st
        .data_dir
        .join("projects")
        .join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&dir).map_err(|e| HimikoError::Security(e.to_string()))?;
    let sb = Sandbox::new(&dir)?;
    sb.write("README.md", &format!("# {name}\n"))?;
    let p = st.db.lock().unwrap().create_project(
        name,
        b.description.as_deref().unwrap_or(""),
        b.language.as_deref().unwrap_or("rust"),
        &dir.to_string_lossy(),
    )?;
    Ok(Json(json!(p)))
}
async fn list(State(st): State<St>) -> ApiResult {
    Ok(Json(json!(st.db.lock().unwrap().list_projects()?)))
}
async fn remove(State(st): State<St>, Path(id): Path<String>) -> ApiResult {
    let p = st.db.lock().unwrap().get_project(&id)?;
    st.db.lock().unwrap().delete_project(&id)?;
    // Solo se borra el directorio si está dentro del almacén propio de la app.
    let root = st.data_dir.join("projects");
    if let (Ok(c), Ok(r)) = (std::fs::canonicalize(&p.path), std::fs::canonicalize(&root)) {
        if c.starts_with(&r) && c != r {
            let _ = std::fs::remove_dir_all(c);
        }
    }
    Ok(Json(json!({"ok":true})))
}

async fn tree(State(st): State<St>, Path(id): Path<String>) -> ApiResult {
    let (sb, _) = sandbox(&st, &id)?;
    Ok(Json(json!(sb
        .tree()?
        .into_iter()
        .map(|e| json!({"path":e.path,"is_dir":e.is_dir}))
        .collect::<Vec<_>>())))
}

#[derive(Deserialize)]
struct PathQ {
    path: String,
}
async fn read_file(
    State(st): State<St>,
    Path(id): Path<String>,
    Query(q): Query<PathQ>,
) -> ApiResult {
    let (sb, _) = sandbox(&st, &id)?;
    Ok(Json(json!({"path":q.path,"content":sb.read(&q.path)?})))
}
#[derive(Deserialize)]
struct WriteBody {
    content: String,
}
async fn write_file(
    State(st): State<St>,
    Path(id): Path<String>,
    Query(q): Query<PathQ>,
    Json(b): Json<WriteBody>,
) -> ApiResult {
    let (sb, _) = sandbox(&st, &id)?;
    sb.write(&q.path, &b.content)?;
    Ok(Json(json!({"ok":true})))
}
async fn delete_file(
    State(st): State<St>,
    Path(id): Path<String>,
    Query(q): Query<PathQ>,
) -> ApiResult {
    let (sb, _) = sandbox(&st, &id)?;
    sb.delete(&q.path)?;
    Ok(Json(json!({"ok":true})))
}
#[derive(Deserialize)]
struct Rename {
    from: String,
    to: String,
}
async fn rename(State(st): State<St>, Path(id): Path<String>, Json(b): Json<Rename>) -> ApiResult {
    sandbox(&st, &id)?.0.rename(&b.from, &b.to)?;
    Ok(Json(json!({"ok":true})))
}
async fn mkdir(State(st): State<St>, Path(id): Path<String>, Json(b): Json<PathQ>) -> ApiResult {
    sandbox(&st, &id)?.0.create_dir(&b.path)?;
    Ok(Json(json!({"ok":true})))
}

#[derive(Deserialize)]
struct SearchQ {
    q: String,
    content: Option<bool>,
}
async fn search(
    State(st): State<St>,
    Path(id): Path<String>,
    Query(q): Query<SearchQ>,
) -> ApiResult {
    let (sb, _) = sandbox(&st, &id)?;
    if q.content.unwrap_or(false) {
        let r = sb.search_content(&q.q)?;
        Ok(Json(json!(r
            .into_iter()
            .map(|(p, l, t)| json!({"path":p,"line":l,"text":t}))
            .collect::<Vec<_>>())))
    } else {
        Ok(Json(json!(sb
            .search_name(&q.q)?
            .into_iter()
            .map(|p| json!({"path":p}))
            .collect::<Vec<_>>())))
    }
}

async fn export(State(st): State<St>, Path(id): Path<String>) -> ApiResult<impl IntoResponse> {
    let (sb, _) = sandbox(&st, &id)?;
    Ok((
        [(header::CONTENT_TYPE, "application/zip")],
        project_manager::export_zip(&sb)?,
    ))
}
async fn import(State(st): State<St>, Path(id): Path<String>, body: Bytes) -> ApiResult {
    let (sb, _) = sandbox(&st, &id)?;
    Ok(Json(
        json!({"files": project_manager::import_zip(&sb, &body)?}),
    ))
}

// ---------- Coding Agent ----------

#[derive(Deserialize, Clone)]
struct Change {
    path: String,
    content: Option<String>,
}
fn to_set(c: Vec<Change>) -> ChangeSet {
    ChangeSet {
        changes: c
            .into_iter()
            .map(|c| FileChange {
                path: c.path,
                new_content: c.content,
            })
            .collect(),
    }
}

#[derive(Deserialize)]
struct ProposeBody {
    provider: String,
    model: String,
    instruction: String,
    /// Archivos que el usuario autoriza a enviar al proveedor.
    share_files: Vec<String>,
    consent: bool,
}
async fn propose(
    State(st): State<St>,
    Path(id): Path<String>,
    Json(b): Json<ProposeBody>,
) -> ApiResult {
    if !b.consent {
        return Err(HimikoError::Security(
            "Debes autorizar el envío de los archivos al proveedor de IA".into(),
        )
        .into());
    }
    let (sb, _) = sandbox(&st, &id)?;
    let mut ctx = String::new();
    for f in &b.share_files {
        ctx.push_str(&format!(
            "=== {f} ===\n{}\n",
            sb.read(f).unwrap_or_default()
        ));
    }
    let prompt = format!(
        "Eres un agente de programación. Instrucción:\n{}\n\nArchivos:\n{ctx}\n\
         Responde SOLO con JSON: {{\"summary\":\"...\",\"changes\":[{{\"path\":\"ruta/relativa\",\"content\":\"contenido COMPLETO nuevo del archivo\"}}]}}. \
         Usa \"content\": null solo para eliminar. Sin texto fuera del JSON.",
        b.instruction
    );
    let (text, _) = complete(
        &st,
        &b.provider,
        &b.model,
        &[ChatMessage {
            role: "user".into(),
            content: prompt,
        }],
    )
    .await?;
    let (s, e) = (text.find('{'), text.rfind('}'));
    let json_text = match (s, e) {
        (Some(s), Some(e)) if e > s => &text[s..=e],
        _ => return Err(bad("el modelo no devolvió un JSON de cambios")),
    };
    let v: Value = serde_json::from_str(json_text).map_err(|_| bad("JSON de cambios inválido"))?;
    let changes: Vec<Change> = serde_json::from_value(v["changes"].clone())
        .map_err(|_| bad("lista de cambios inválida"))?;
    let cs = to_set(changes);
    for c in &cs.changes {
        sb.resolve(&c.path)?;
    }
    let diff = coding_agent::preview_diff(&sb, &cs)?;
    Ok(Json(json!({
        "summary": v["summary"],
        "diff": diff,
        "changes": cs.changes.iter().map(|c| json!({"path":c.path,"content":c.new_content})).collect::<Vec<_>>()
    })))
}

#[derive(Deserialize)]
struct ApplyBody {
    changes: Vec<Change>,
    approved: bool,
    allow_delete: Option<bool>,
}
async fn apply(
    State(st): State<St>,
    Path(id): Path<String>,
    Json(b): Json<ApplyBody>,
) -> ApiResult {
    let (sb, _) = sandbox(&st, &id)?;
    let restore_id = format!("r{}", uuid::Uuid::new_v4().simple());
    let cs = to_set(b.changes);
    coding_agent::apply(
        &sb,
        &cs,
        &Approval {
            approved: b.approved,
            allow_delete: b.allow_delete.unwrap_or(false),
        },
        &restore_id,
    )?;
    Ok(Json(json!({"restore_id":restore_id})))
}
#[derive(Deserialize)]
struct UndoBody {
    changes: Vec<Change>,
    restore_id: String,
}
async fn undo(State(st): State<St>, Path(id): Path<String>, Json(b): Json<UndoBody>) -> ApiResult {
    let (sb, _) = sandbox(&st, &id)?;
    coding_agent::undo(&sb, &to_set(b.changes), &b.restore_id)?;
    Ok(Json(json!({"ok":true})))
}

// ---------- Git local ----------

async fn git_info(State(st): State<St>, Path(id): Path<String>) -> ApiResult {
    let (_, path) = sandbox(&st, &id)?;
    let Ok(r) = Repo::open(&path) else {
        return Ok(Json(json!({"initialized":false})));
    };
    Ok(Json(json!({
        "initialized": true,
        "status": r.status()?.into_iter().map(|(p, s)| json!({"path":p,"state":s})).collect::<Vec<_>>(),
        "log": r.log(30).unwrap_or_default().into_iter().map(|(i, m)| json!({"id":i,"message":m})).collect::<Vec<_>>(),
        "branches": r.branches().unwrap_or_default(),
        "diff": r.diff_workdir().unwrap_or_default(),
    })))
}
async fn git_init(State(st): State<St>, Path(id): Path<String>) -> ApiResult {
    Repo::init(&sandbox(&st, &id)?.1)?;
    Ok(Json(json!({"ok":true})))
}
#[derive(Deserialize)]
struct CommitBody {
    message: String,
    author: Option<String>,
    email: Option<String>,
}
async fn git_commit(
    State(st): State<St>,
    Path(id): Path<String>,
    Json(b): Json<CommitBody>,
) -> ApiResult {
    if b.message.trim().is_empty() {
        return Err(bad("el mensaje del commit está vacío"));
    }
    let r = Repo::open(&sandbox(&st, &id)?.1)?;
    r.add_all()?;
    let oid = r.commit(
        &b.message,
        b.author.as_deref().unwrap_or("HIMIKO"),
        b.email.as_deref().unwrap_or("himiko@localhost"),
    )?;
    Ok(Json(json!({"id":oid})))
}
#[derive(Deserialize)]
struct BranchBody {
    name: String,
}
async fn git_branch(
    State(st): State<St>,
    Path(id): Path<String>,
    Json(b): Json<BranchBody>,
) -> ApiResult {
    Repo::open(&sandbox(&st, &id)?.1)?.create_branch(&b.name)?;
    Ok(Json(json!({"ok":true})))
}
async fn git_checkout(
    State(st): State<St>,
    Path(id): Path<String>,
    Json(b): Json<BranchBody>,
) -> ApiResult {
    Repo::open(&sandbox(&st, &id)?.1)?.checkout(&b.name)?;
    Ok(Json(json!({"ok":true})))
}

// ---------- Terminal controlada y APK ----------

#[derive(Deserialize)]
struct TermBody {
    command: String,
}
async fn term(State(st): State<St>, Path(id): Path<String>, Json(b): Json<TermBody>) -> ApiResult {
    let (_, path) = sandbox(&st, &id)?;
    let out = tokio::task::spawn_blocking(move || {
        terminal::run(
            &path,
            &b.command,
            Duration::from_secs(120),
            &AtomicBool::new(false),
        )
    })
    .await
    .map_err(|e| HimikoError::Invalid(e.to_string()))??;
    Ok(Json(
        json!({"stdout":out.stdout,"stderr":out.stderr,"exit_code":out.exit_code,"timed_out":out.timed_out,"cancelled":out.cancelled,"truncated":out.truncated}),
    ))
}
async fn term_info() -> Json<Value> {
    Json(
        json!({"allowed": terminal::ALLOWED, "tools": terminal::detect_capabilities().into_iter().map(|(n, ok)| json!({"name":n,"available":ok})).collect::<Vec<_>>()}),
    )
}

async fn apk_detect(State(st): State<St>, Path(id): Path<String>) -> ApiResult {
    let (sb, _) = sandbox(&st, &id)?;
    Ok(Json(match apk_builder::detect(&sb) {
        Some(p) => {
            json!({"android":true,"gradle_wrapper":p.has_gradle_wrapper,"kotlin_dsl":p.kotlin_dsl,"modules":p.modules})
        }
        None => json!({"android":false}),
    }))
}
#[derive(Deserialize)]
struct WfBody {
    release: bool,
    run_tests: bool,
    rust_android: bool,
}
async fn apk_workflow(
    State(st): State<St>,
    Path(id): Path<String>,
    Json(b): Json<WfBody>,
) -> ApiResult {
    let (sb, _) = sandbox(&st, &id)?;
    let yml = apk_builder::generate_workflow(&apk_builder::WorkflowOptions {
        release: b.release,
        run_tests: b.run_tests,
        rust_android: b.rust_android,
        ..Default::default()
    });
    let rel = if b.release {
        ".github/workflows/android-release.yml"
    } else {
        ".github/workflows/android-debug.yml"
    };
    sb.write(rel, &yml)?;
    Ok(Json(json!({"path":rel,"yaml":yml})))
}

// ---------- Checkpoints, tareas por lenguaje natural, pruebas y autopilot ----------

fn snapshot_project(
    st: &St,
    sb: &Sandbox,
    project_id: &str,
    label: &str,
    summary: &str,
) -> himiko_core::Result<database::CheckpointRow> {
    let files: Vec<String> = sb
        .tree()?
        .into_iter()
        .filter(|e| !e.is_dir)
        .map(|e| e.path)
        .collect();
    let restore_id = format!("cp{}", uuid::Uuid::new_v4().simple());
    project_manager::create_restore_point(sb, &restore_id, &files)?;
    st.db
        .lock()
        .unwrap()
        .add_checkpoint(project_id, label, &restore_id, summary)
}

async fn list_checkpoints(State(st): State<St>, Path(id): Path<String>) -> ApiResult {
    st.db.lock().unwrap().get_project(&id)?;
    Ok(Json(json!(st.db.lock().unwrap().list_checkpoints(&id)?)))
}

#[derive(Deserialize)]
struct CheckpointBody {
    label: Option<String>,
    summary: Option<String>,
}
async fn create_checkpoint(
    State(st): State<St>,
    Path(id): Path<String>,
    Json(b): Json<CheckpointBody>,
) -> ApiResult {
    let (sb, _) = sandbox(&st, &id)?;
    let label = b.label.unwrap_or_else(|| "Punto manual".into());
    let cp = snapshot_project(&st, &sb, &id, &label, b.summary.as_deref().unwrap_or(""))?;
    Ok(Json(json!(cp)))
}

/// Restaura un checkpoint. Antes guarda el estado actual como checkpoint de seguridad.
async fn restore_checkpoint(
    State(st): State<St>,
    Path((id, cp_id)): Path<(String, String)>,
) -> ApiResult {
    let (sb, _) = sandbox(&st, &id)?;
    let cp = {
        let db = st.db.lock().unwrap();
        let cp = db.get_checkpoint(&cp_id)?;
        if cp.project_id != id {
            return Err(bad("el checkpoint no pertenece a este proyecto"));
        }
        cp
    };
    let safety = snapshot_project(
        &st,
        &sb,
        &id,
        "Antes de restaurar",
        &format!("Restauración de «{}»", cp.label),
    )?;
    let restored = project_manager::restore(&sb, &cp.restore_id)?;
    // El checkpoint representa el proyecto completo: elimina también los archivos creados después.
    let manifest = sb.read(&format!(".himiko/versions/{}/manifest.txt", cp.restore_id))?;
    let saved: std::collections::HashSet<&str> =
        manifest.lines().filter(|l| !l.is_empty()).collect();
    let mut removed = vec![];
    for e in sb.tree()? {
        if !e.is_dir && !saved.contains(e.path.as_str()) {
            sb.delete(&e.path)?;
            removed.push(e.path);
        }
    }
    Ok(Json(
        json!({"restored": restored, "removed": removed, "checkpoint": cp, "safety_checkpoint": safety}),
    ))
}

fn detect_test_command(sb: &Sandbox) -> Option<&'static str> {
    if sb.read("Cargo.toml").is_ok() {
        Some("cargo test")
    } else if sb.resolve("gradlew").map(|p| p.exists()).unwrap_or(false) {
        Some("./gradlew test")
    } else if sb.read("package.json").is_ok() {
        Some("node --test")
    } else if sb.read("pyproject.toml").is_ok() || sb.read("pytest.ini").is_ok() {
        Some("python3 -m pytest")
    } else {
        None
    }
}

async fn run_tests_for(sb: &Sandbox, command: Option<&str>) -> himiko_core::Result<Value> {
    let detected = detect_test_command(sb);
    let cmd = command
        .map(String::from)
        .or_else(|| detected.map(String::from));
    let Some(cmd) = cmd else {
        return Ok(json!({
            "ran": false, "detected": false, "command": null,
            "message": "No se detectó un ejecutor de pruebas (Cargo.toml, gradlew, package.json o pyproject.toml). Puedes indicar un comando permitido manualmente."
        }));
    };
    let dir = sb.root().to_path_buf();
    let cmd2 = cmd.clone();
    let out = tokio::task::spawn_blocking(move || {
        terminal::run(
            &dir,
            &cmd2,
            Duration::from_secs(120),
            &AtomicBool::new(false),
        )
    })
    .await
    .map_err(|e| HimikoError::Invalid(e.to_string()))??;
    let ok = !out.timed_out && out.exit_code == Some(0);
    Ok(json!({
        "ran": true, "detected": command.is_none(), "command": cmd, "ok": ok,
        "exit_code": out.exit_code, "stdout": out.stdout, "stderr": out.stderr,
        "timed_out": out.timed_out, "truncated": out.truncated
    }))
}

#[derive(Deserialize)]
struct TestBody {
    command: Option<String>,
}
async fn run_tests(
    State(st): State<St>,
    Path(id): Path<String>,
    Json(b): Json<TestBody>,
) -> ApiResult {
    let (sb, _) = sandbox(&st, &id)?;
    let cmd = b
        .command
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty());
    Ok(Json(run_tests_for(&sb, cmd).await?))
}

#[derive(Deserialize)]
struct TaskBody {
    title: Option<String>,
    instruction: String,
    provider: Option<String>,
    model: Option<String>,
    mode: Option<String>,
    allow_paid: Option<bool>,
    share_files: Option<Vec<String>>,
    /// Autorización explícita para enviar el contexto del proyecto al proveedor.
    consent: bool,
}

struct Generated {
    summary: String,
    steps: Vec<String>,
    changes: Vec<Change>,
    done: bool,
    provider: String,
    model: String,
    switched_from: Option<String>,
}

/// Genera una propuesta JSON (diagnóstico + cambios) usando el gestor global de agentes:
/// reserva el modelo, prueba respaldos disponibles y libera siempre al terminar.
#[allow(clippy::too_many_arguments)]
async fn generate(
    st: &St,
    sb: &Sandbox,
    instruction: &str,
    extra_context: &str,
    share_files: &[String],
    provider: Option<&str>,
    model: Option<&str>,
    mode: &str,
    allow_paid: bool,
) -> himiko_core::Result<Generated> {
    let mut ctx = String::new();
    let entries: Vec<_> = sb.tree()?.into_iter().take(160).collect();
    ctx.push_str("Árbol del proyecto:\n");
    for e in entries {
        ctx.push_str(&format!("{}{}\n", e.path, if e.is_dir { "/" } else { "" }));
    }
    let mut budget = 120_000usize;
    for f in share_files {
        if let Ok(content) = sb.read(f) {
            let take: String = content.chars().take(budget).collect();
            budget = budget.saturating_sub(take.chars().count());
            ctx.push_str(&format!("\n=== {f} ===\n{take}\n"));
            if budget == 0 {
                break;
            }
        }
    }
    if !extra_context.is_empty() {
        ctx.push_str("\nContexto adicional:\n");
        ctx.push_str(extra_context);
    }
    let prompt = format!(
        "Eres un agente de programación que trabaja dentro de un proyecto aislado. Instrucción:\n{instruction}\n\n{ctx}\n\
Responde SOLO con JSON válido con esta forma: \
{{\"summary\":\"resumen breve\",\"steps\":[\"paso 1\",\"paso 2\"],\"done\":false,\"changes\":[{{\"path\":\"ruta/relativa\",\"content\":\"contenido COMPLETO nuevo del archivo\"}}]}}. \
Usa \"content\": null solo para eliminar un archivo. Si la tarea ya está terminada o no requiere cambios usa \"done\": true y \"changes\": []. Sin texto fuera del JSON."
    );
    let msgs = [ChatMessage {
        role: "user".into(),
        content: prompt,
    }];

    let mut targets: Vec<(String, String)> = vec![];
    if let (Some(p), Some(m)) = (
        provider.filter(|p| !p.is_empty() && *p != "auto"),
        model.filter(|m| !m.is_empty()),
    ) {
        targets.push((p.to_string(), m.to_string()));
    }
    if let Ok(cands) = crate::candidates(st) {
        let ranked = auto_ai::rank(&cands, crate::parse_mode(mode), allow_paid);
        for c in ranked.into_iter().take(3) {
            let t = (c.model.provider.clone(), c.model.info.id.clone());
            if !targets.contains(&t) {
                targets.push(t);
            }
        }
    }
    if targets.is_empty() {
        return Err(HimikoError::Invalid(
            "No hay modelos verificados y libres. Escanea y prueba modelos primero.".into(),
        ));
    }
    let owner_id = format!("project-{}", uuid::Uuid::new_v4());
    let mut last_err = HimikoError::Invalid("sin modelos disponibles".into());
    let mut switched_from: Option<String> = None;
    for (prov, mod_) in &targets {
        let key = crate::agent_key(prov, mod_);
        match st.agents.reserve(&key, "project", &owner_id, "Proyecto") {
            Ok(_) => {}
            Err(e @ (HimikoError::Conflict(_) | HimikoError::RateLimited(_))) => {
                switched_from = Some(key);
                last_err = e;
                continue;
            }
            Err(e) => {
                last_err = e;
                break;
            }
        }
        match crate::complete(st, prov, mod_, &msgs).await {
            Ok((text, _)) => {
                let _ = st.agents.release(&key, Some(&owner_id), false);
                let (s, e) = (text.find('{'), text.rfind('}'));
                let Some((s, e)) = s.zip(e).filter(|(s, e)| e > s) else {
                    last_err =
                        HimikoError::Invalid("el modelo no devolvió un JSON de cambios".into());
                    continue;
                };
                let Ok(v) = serde_json::from_str::<Value>(&text[s..=e]) else {
                    last_err = HimikoError::Invalid("JSON de cambios inválido".into());
                    continue;
                };
                let raw_changes = if v["changes"].is_null() {
                    json!([])
                } else {
                    v["changes"].clone()
                };
                let changes: Vec<Change> = match serde_json::from_value(raw_changes) {
                    Ok(c) => c,
                    Err(_) => {
                        last_err = HimikoError::Invalid("lista de cambios inválida".into());
                        continue;
                    }
                };
                for c in &changes {
                    if c.path.starts_with(".himiko") || c.path.starts_with(".git") {
                        return Err(HimikoError::Security(format!(
                            "el agente no puede modificar la carpeta interna {}",
                            c.path
                        )));
                    }
                    sb.resolve(&c.path)?;
                }
                let steps: Vec<String> = v["steps"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                return Ok(Generated {
                    summary: v["summary"].as_str().unwrap_or("").to_string(),
                    steps,
                    changes,
                    done: v["done"].as_bool().unwrap_or(false),
                    provider: prov.clone(),
                    model: mod_.clone(),
                    switched_from,
                });
            }
            Err(e) => {
                let _ = st.agents.release(&key, Some(&owner_id), false);
                crate::note_failure(st, prov, mod_, &e);
                switched_from = Some(key);
                last_err = e;
            }
        }
    }
    Err(last_err)
}

async fn create_task(
    State(st): State<St>,
    Path(id): Path<String>,
    Json(b): Json<TaskBody>,
) -> ApiResult {
    if b.instruction.trim().is_empty() {
        return Err(bad("la instrucción está vacía"));
    }
    if !b.consent {
        return Err(HimikoError::Security(
            "Debes autorizar el envío del contexto del proyecto al proveedor de IA".into(),
        )
        .into());
    }
    let (sb, _) = sandbox(&st, &id)?;
    let title: String = b
        .title
        .clone()
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| b.instruction.chars().take(60).collect());
    let task = st
        .db
        .lock()
        .unwrap()
        .create_task(&id, &title, &b.instruction)?;
    let share = b.share_files.unwrap_or_default();
    let gen = generate(
        &st,
        &sb,
        &b.instruction,
        "",
        &share,
        b.provider.as_deref(),
        b.model.as_deref(),
        b.mode.as_deref().unwrap_or("auto"),
        b.allow_paid.unwrap_or(false),
    )
    .await;
    let gen = match gen {
        Ok(g) => g,
        Err(e) => {
            let _ = st.db.lock().unwrap().update_task(
                &task.id,
                "failed",
                None,
                None,
                None,
                None,
                None,
                None,
                Some(&e.to_string()),
            );
            return Err(e.into());
        }
    };
    if !gen.done && gen.changes.is_empty() {
        let _ = st.db.lock().unwrap().update_task(
            &task.id,
            "failed",
            Some(&gen.provider),
            Some(&gen.model),
            None,
            None,
            None,
            None,
            Some("el modelo no propuso cambios"),
        );
        return Err(bad("el modelo no propuso cambios"));
    }
    let plan = if gen.steps.is_empty() {
        gen.summary.clone()
    } else {
        format!("{}\n{}", gen.summary, gen.steps.join("\n"))
    };
    let changes_json = serde_json::to_string(
        &gen.changes
            .iter()
            .map(|c| json!({"path":c.path,"content":c.content}))
            .collect::<Vec<_>>(),
    )
    .unwrap_or_else(|_| "[]".into());
    {
        let db = st.db.lock().unwrap();
        db.update_task(
            &task.id,
            "proposed",
            Some(&gen.provider),
            Some(&gen.model),
            Some(&plan),
            Some(&changes_json),
            None,
            None,
            Some(""),
        )?;
    }
    let diff = coding_agent::preview_diff(&sb, &to_set(gen.changes.clone()))?;
    let task = st.db.lock().unwrap().get_task(&task.id)?;
    Ok(Json(json!({
        "task": task, "diff": diff, "switched_from": gen.switched_from, "done": gen.done,
        "changes": gen.changes.iter().map(|c| json!({"path":c.path,"content":c.content.clone()})).collect::<Vec<_>>()
    })))
}

async fn list_tasks(State(st): State<St>, Path(id): Path<String>) -> ApiResult {
    st.db.lock().unwrap().get_project(&id)?;
    Ok(Json(json!(st.db.lock().unwrap().list_tasks(&id)?)))
}

fn task_changes(task: &database::ProjectTaskRow) -> himiko_core::Result<Vec<Change>> {
    let raw = task.changes_json.as_deref().unwrap_or("[]");
    serde_json::from_str(raw)
        .map_err(|e| HimikoError::Invalid(format!("cambios guardados inválidos: {e}")))
}

#[derive(Deserialize)]
struct ApplyTaskBody {
    approved: bool,
    allow_delete: Option<bool>,
    run_tests: Option<bool>,
}

async fn apply_task(
    State(st): State<St>,
    Path((id, tid)): Path<(String, String)>,
    Json(b): Json<ApplyTaskBody>,
) -> ApiResult {
    if !b.approved {
        return Err(
            HimikoError::Security("los cambios requieren aprobación del usuario".into()).into(),
        );
    }
    let (sb, _) = sandbox(&st, &id)?;
    let task = {
        let db = st.db.lock().unwrap();
        let t = db.get_task(&tid)?;
        if t.project_id != id {
            return Err(bad("la tarea no pertenece a este proyecto"));
        }
        if matches!(t.status.as_str(), "applied" | "rejected") {
            return Err(HimikoError::Conflict(format!("la tarea ya está {}", t.status)).into());
        }
        t
    };
    let changes = task_changes(&task)?;
    let cs = to_set(changes.clone());
    let restore_id = format!("task{}", uuid::Uuid::new_v4().simple());
    coding_agent::apply(
        &sb,
        &cs,
        &Approval {
            approved: true,
            allow_delete: b.allow_delete.unwrap_or(false),
        },
        &restore_id,
    )?;
    let cp = {
        let db = st.db.lock().unwrap();
        let cp = db.add_checkpoint(
            &id,
            &format!("Antes de aplicar: {}", task.title),
            &restore_id,
            &format!("Tarea {} (aprobada por el usuario)", task.id),
        )?;
        db.update_task(
            &tid,
            "applied",
            task.provider.as_deref(),
            task.model.as_deref(),
            None,
            None,
            Some(&cp.id),
            None,
            Some(""),
        )?;
        cp
    };
    let tests = if b.run_tests.unwrap_or(true) {
        Some(run_tests_for(&sb, None).await?)
    } else {
        None
    };
    if let Some(t) = &tests {
        let _ = st.db.lock().unwrap().update_task(
            &tid,
            "applied",
            None,
            None,
            None,
            None,
            None,
            Some(&t.to_string()),
            Some(""),
        );
    }
    let task = st.db.lock().unwrap().get_task(&tid)?;
    Ok(Json(
        json!({"task": task, "checkpoint": cp, "tests": tests}),
    ))
}

#[derive(Deserialize)]
struct RejectTaskBody {
    reason: Option<String>,
}
async fn reject_task(
    State(st): State<St>,
    Path((id, tid)): Path<(String, String)>,
    Json(b): Json<RejectTaskBody>,
) -> ApiResult {
    let db = st.db.lock().unwrap();
    let t = db.get_task(&tid)?;
    if t.project_id != id {
        return Err(bad("la tarea no pertenece a este proyecto"));
    }
    if matches!(t.status.as_str(), "applied" | "rejected") {
        return Err(HimikoError::Conflict(format!("la tarea ya está {}", t.status)).into());
    }
    let reason = b
        .reason
        .unwrap_or_else(|| "rechazada por el usuario".into());
    db.update_task(
        &tid,
        "rejected",
        None,
        None,
        None,
        None,
        None,
        None,
        Some(&reason),
    )?;
    Ok(Json(json!(db.get_task(&tid)?)))
}

#[derive(Deserialize)]
struct AutopilotBody {
    goal: String,
}
async fn set_autopilot(
    State(st): State<St>,
    Path(id): Path<String>,
    Json(b): Json<AutopilotBody>,
) -> ApiResult {
    if b.goal.trim().is_empty() {
        return Err(bad("el objetivo del autopilot está vacío"));
    }
    st.db.lock().unwrap().get_project(&id)?;
    st.db.lock().unwrap().set_autopilot(&id, b.goal.trim())?;
    Ok(Json(json!(st.db.lock().unwrap().get_autopilot(&id)?)))
}

async fn get_autopilot(State(st): State<St>, Path(id): Path<String>) -> ApiResult {
    st.db.lock().unwrap().get_project(&id)?;
    let ap = st.db.lock().unwrap().get_autopilot(&id)?;
    let tasks = st.db.lock().unwrap().list_tasks(&id)?;
    Ok(Json(json!({"autopilot": ap, "tasks": tasks})))
}

async fn delete_autopilot(State(st): State<St>, Path(id): Path<String>) -> ApiResult {
    st.db.lock().unwrap().delete_autopilot(&id)?;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct ContinueBody {
    consent: bool,
    auto_apply: Option<bool>,
    allow_delete: Option<bool>,
    run_tests: Option<bool>,
    provider: Option<String>,
    model: Option<String>,
    mode: Option<String>,
    allow_paid: Option<bool>,
}
/// Genera la siguiente tarea del autopilot. Con `auto_apply` aplica y prueba en el mismo paso;
/// sin él deja la propuesta pendiente de aprobación. No repite tareas ya aplicadas.
async fn continue_autopilot(
    State(st): State<St>,
    Path(id): Path<String>,
    Json(b): Json<ContinueBody>,
) -> ApiResult {
    if !b.consent {
        return Err(HimikoError::Security(
            "Debes autorizar el envío del contexto del proyecto al proveedor de IA".into(),
        )
        .into());
    }
    let (sb, _) = sandbox(&st, &id)?;
    let (ap, prior) = {
        let db = st.db.lock().unwrap();
        let ap = db
            .get_autopilot(&id)?
            .ok_or_else(|| bad("el autopilot no está configurado en este proyecto"))?;
        if ap.status == "completed" {
            return Ok(Json(json!({"done": true, "autopilot": ap})));
        }
        let tasks = db.list_tasks(&id)?;
        let prior: Vec<String> = tasks
            .iter()
            .take(10)
            .rev()
            .map(|t| {
                format!(
                    "- [{}] {}: {}",
                    t.status,
                    t.title,
                    t.result
                        .as_deref()
                        .unwrap_or("")
                        .chars()
                        .take(160)
                        .collect::<String>()
                )
            })
            .collect();
        (ap, prior)
    };
    let prior_text = if prior.is_empty() {
        "(ninguno)".to_string()
    } else {
        prior.join("\n")
    };
    let cursor = ap.cursor;
    let instruction = format!(
        "Objetivo del autopilot: {}\nIteración {}. Trabajo previo:\n{prior_text}\nContinúa con el siguiente paso útil. Si el objetivo ya está cumplido responde done=true y changes=[].",
        ap.goal,
        cursor + 1,
    );
    let gen = generate(
        &st,
        &sb,
        &instruction,
        &format!("Objetivo: {}", ap.goal),
        &[],
        b.provider.as_deref(),
        b.model.as_deref(),
        b.mode.as_deref().unwrap_or("auto"),
        b.allow_paid.unwrap_or(false),
    )
    .await
    .map_err(|e| {
        let _ = st
            .db
            .lock()
            .unwrap()
            .update_autopilot(&id, "paused", None, None);
        ApiError(e)
    })?;
    if gen.done || gen.changes.is_empty() {
        st.db
            .lock()
            .unwrap()
            .update_autopilot(&id, "completed", Some(cursor + 1), None)?;
        let ap = st.db.lock().unwrap().get_autopilot(&id)?;
        return Ok(Json(
            json!({"done": true, "summary": gen.summary, "autopilot": ap}),
        ));
    }
    let title: String = gen.summary.chars().take(80).collect();
    let task = st
        .db
        .lock()
        .unwrap()
        .create_task(&id, &title, &instruction)?;
    let plan = if gen.steps.is_empty() {
        gen.summary.clone()
    } else {
        format!("{}\n{}", gen.summary, gen.steps.join("\n"))
    };
    let changes_json = serde_json::to_string(
        &gen.changes
            .iter()
            .map(|c| json!({"path":c.path,"content":c.content}))
            .collect::<Vec<_>>(),
    )
    .unwrap_or_else(|_| "[]".into());
    st.db.lock().unwrap().update_task(
        &task.id,
        "proposed",
        Some(&gen.provider),
        Some(&gen.model),
        Some(&plan),
        Some(&changes_json),
        None,
        None,
        Some(""),
    )?;
    let mut ap_row = st.db.lock().unwrap().get_autopilot(&id)?.unwrap_or(ap);
    if b.auto_apply.unwrap_or(false) {
        let cs = to_set(gen.changes.clone());
        let restore_id = format!("auto{}", uuid::Uuid::new_v4().simple());
        let applied = coding_agent::apply(
            &sb,
            &cs,
            &Approval {
                approved: true,
                allow_delete: b.allow_delete.unwrap_or(false),
            },
            &restore_id,
        );
        match applied {
            Ok(_) => {
                let cp = {
                    let db = st.db.lock().unwrap();
                    let cp = db.add_checkpoint(
                        &id,
                        &format!("Antes de aplicar: {title}"),
                        &restore_id,
                        "Autopilot",
                    )?;
                    db.update_task(
                        &task.id,
                        "applied",
                        None,
                        None,
                        None,
                        None,
                        Some(&cp.id),
                        None,
                        Some(""),
                    )?;
                    cp
                };
                let tests = if b.run_tests.unwrap_or(true) {
                    Some(run_tests_for(&sb, None).await?)
                } else {
                    None
                };
                if let Some(t) = &tests {
                    let _ = st.db.lock().unwrap().update_task(
                        &task.id,
                        "applied",
                        None,
                        None,
                        None,
                        None,
                        None,
                        Some(&t.to_string()),
                        Some(""),
                    );
                }
                let _ = cp;
                st.db.lock().unwrap().update_autopilot(
                    &id,
                    "active",
                    Some(cursor + 1),
                    Some(&task.id),
                )?;
                ap_row = st.db.lock().unwrap().get_autopilot(&id)?.unwrap_or(ap_row);
                let task = st.db.lock().unwrap().get_task(&task.id)?;
                return Ok(Json(json!({
                    "done": false, "applied": true, "task": task, "tests": tests,
                    "autopilot": ap_row, "switched_from": gen.switched_from
                })));
            }
            Err(e) => {
                let _ = st.db.lock().unwrap().update_task(
                    &task.id,
                    "failed",
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    Some(&e.to_string()),
                );
                let _ = st
                    .db
                    .lock()
                    .unwrap()
                    .update_autopilot(&id, "paused", None, Some(&task.id));
                return Err(e.into());
            }
        }
    }
    st.db
        .lock()
        .unwrap()
        .update_autopilot(&id, "active", Some(cursor + 1), Some(&task.id))?;
    ap_row = st.db.lock().unwrap().get_autopilot(&id)?.unwrap_or(ap_row);
    let task = st.db.lock().unwrap().get_task(&task.id)?;
    let diff = coding_agent::preview_diff(&sb, &to_set(gen.changes.clone()))?;
    Ok(Json(json!({
        "done": false, "applied": false, "needs_approval": true, "task": task, "diff": diff,
        "autopilot": ap_row, "switched_from": gen.switched_from
    })))
}

pub fn routes() -> Router<St> {
    Router::new()
        .route("/api/projects", get(list).post(create))
        .route("/api/projects/:id", axum::routing::delete(remove))
        .route("/api/projects/:id/tree", get(tree))
        .route(
            "/api/projects/:id/file",
            get(read_file).put(write_file).delete(delete_file),
        )
        .route(
            "/api/projects/:id/checkpoints",
            get(list_checkpoints).post(create_checkpoint),
        )
        .route(
            "/api/projects/:id/checkpoints/:cid/restore",
            post(restore_checkpoint),
        )
        .route("/api/projects/:id/tasks", get(list_tasks).post(create_task))
        .route("/api/projects/:id/tasks/:tid/apply", post(apply_task))
        .route("/api/projects/:id/tasks/:tid/reject", post(reject_task))
        .route("/api/projects/:id/tests", post(run_tests))
        .route(
            "/api/projects/:id/autopilot",
            get(get_autopilot)
                .post(set_autopilot)
                .delete(delete_autopilot),
        )
        .route(
            "/api/projects/:id/autopilot/continue",
            post(continue_autopilot),
        )
        .route("/api/projects/:id/rename", post(rename))
        .route("/api/projects/:id/mkdir", post(mkdir))
        .route("/api/projects/:id/search", get(search))
        .route("/api/projects/:id/export", get(export))
        .route(
            "/api/projects/:id/import",
            post(import).layer(axum::extract::DefaultBodyLimit::max(64 * 1024 * 1024)),
        )
        .route("/api/projects/:id/agent/propose", post(propose))
        .route("/api/projects/:id/agent/apply", post(apply))
        .route("/api/projects/:id/agent/undo", post(undo))
        .route("/api/projects/:id/git", get(git_info))
        .route("/api/projects/:id/git/init", post(git_init))
        .route("/api/projects/:id/git/commit", post(git_commit))
        .route("/api/projects/:id/git/branch", post(git_branch))
        .route("/api/projects/:id/git/checkout", post(git_checkout))
        .route("/api/projects/:id/terminal", post(term))
        .route("/api/terminal/info", get(term_info))
        .route("/api/projects/:id/apk", get(apk_detect))
        .route("/api/projects/:id/apk/workflow", post(apk_workflow))
}

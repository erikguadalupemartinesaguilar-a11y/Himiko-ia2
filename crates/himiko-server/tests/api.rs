//! Prueba de integración de extremo a extremo con un proveedor OpenAI-compatible simulado en local.
use himiko_server::{router, AppState};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

async fn read_request(s: &mut TcpStream) -> String {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    loop {
        let n = s.read(&mut tmp).await.unwrap();
        buf.extend_from_slice(&tmp[..n]);
        let text = String::from_utf8_lossy(&buf).to_string();
        if let Some(pos) = text.find("\r\n\r\n") {
            let len = text[..pos]
                .to_lowercase()
                .split("content-length:")
                .nth(1)
                .and_then(|r| r.lines().next()?.trim().parse::<usize>().ok())
                .unwrap_or(0);
            if buf.len() >= pos + 4 + len || n == 0 {
                return text;
            }
        }
        if n == 0 {
            return text;
        }
    }
}

async fn spawn_provider() -> String {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = l.accept().await.unwrap();
            tokio::spawn(async move {
                let req = read_request(&mut s).await;
                let authorized = req.contains("Bearer sk-test");
                let (status, ctype, body) = if !authorized {
                    (
                        "401 Unauthorized",
                        "application/json",
                        r#"{"error":"bad key"}"#.to_string(),
                    )
                } else if req.starts_with("GET /v1/models") {
                    (
                        "200 OK",
                        "application/json",
                        r#"{"data":[{"id":"mock-coder"},{"id":"mock-small"}]}"#.to_string(),
                    )
                } else if req.contains("\"stream\":true") {
                    (
                        "200 OK",
                        "text/event-stream",
                        "data: {\"choices\":[{\"delta\":{\"content\":\"Hola \"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"mundo\"}}]}\n\ndata: [DONE]\n\n".to_string(),
                    )
                } else if req.contains("elimina b.txt") && !req.contains("Objetivo del autopilot") {
                    // Propuesta que elimina un archivo (content = null).
                    let content = serde_json::json!({
                        "summary": "elimina src/b.txt",
                        "steps": ["eliminar src/b.txt"],
                        "done": false,
                        "changes": [{"path": "src/b.txt", "content": null}]
                    })
                    .to_string();
                    (
                        "200 OK",
                        "application/json",
                        serde_json::json!({"choices":[{"message":{"content": content}}]})
                            .to_string(),
                    )
                } else if req.contains("\\\"changes\\\"") {
                    // Propuesta JSON del agente para tareas de proyecto / autopilot.
                    let content = serde_json::json!({
                        "summary": "crea b.txt",
                        "steps": ["crear src/b.txt"],
                        "done": false,
                        "changes": [{"path": "src/b.txt", "content": "generado\n"}]
                    })
                    .to_string();
                    (
                        "200 OK",
                        "application/json",
                        serde_json::json!({"choices":[{"message":{"content": content}}]})
                            .to_string(),
                    )
                } else {
                    (
                        "200 OK",
                        "application/json",
                        r#"{"choices":[{"message":{"content":"respuesta completa"}}]}"#.to_string(),
                    )
                };
                let r = format!("HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = s.write_all(r.as_bytes()).await;
            });
        }
    });
    format!("http://{addr}/v1")
}

struct Api {
    base: String,
    c: reqwest::Client,
}
impl Api {
    async fn req(&self, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
        let mut r = self
            .c
            .request(method.parse().unwrap(), format!("{}{path}", self.base));
        if let Some(b) = body {
            r = r
                .header("content-type", "application/json")
                .body(b.to_string());
        }
        let resp = r.send().await.unwrap();
        (resp.status().as_u16(), resp.text().await.unwrap())
    }
    async fn json(&self, method: &str, path: &str, body: Option<&str>) -> serde_json::Value {
        let (s, t) = self.req(method, path, body).await;
        assert!(s < 300, "{method} {path} -> {s}: {t}");
        serde_json::from_str(&t).unwrap()
    }
}

async fn start() -> (Api, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let st = AppState::open(dir.path()).unwrap();
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, router(st)).await.unwrap() });
    (
        Api {
            base,
            c: reqwest::Client::new(),
        },
        dir,
    )
}

#[tokio::test]
async fn full_provider_chat_flow() {
    let provider = spawn_provider().await;
    let (api, dir) = start().await;

    // proveedor propio + clave (cifrada) + validación real
    api.json(
        "POST",
        "/api/providers/custom",
        Some(&format!(
            r#"{{"id":"mock","name":"Mock","base_url":"{provider}","protocol":"openai"}}"#
        )),
    )
    .await;
    let bad = api
        .json(
            "POST",
            "/api/keys",
            Some(r#"{"provider":"mock","label":"mala","key":"sk-wrong"}"#),
        )
        .await;
    let bad_id = bad["id"].as_str().unwrap();
    assert_eq!(
        api.json("POST", &format!("/api/keys/{bad_id}/check"), None)
            .await["valid"],
        false
    );
    let good = api
        .json(
            "POST",
            "/api/keys",
            Some(r#"{"provider":"mock","label":"buena","key":"sk-test"}"#),
        )
        .await;
    let good_id = good["id"].as_str().unwrap();
    assert_eq!(
        api.json("POST", &format!("/api/keys/{good_id}/check"), None)
            .await["valid"],
        true
    );

    // la clave nunca se expone ni se guarda en claro
    let keys = api.req("GET", "/api/keys", None).await.1;
    assert!(!keys.contains("sk-test") && keys.contains("*******"));
    for f in ["secrets.enc.json", "himiko.db"] {
        let raw = std::fs::read(dir.path().join(f)).unwrap();
        assert!(
            !String::from_utf8_lossy(&raw).contains("sk-test"),
            "{f} contiene la clave en claro"
        );
    }

    // catálogo y comprobación de disponibilidad
    assert_eq!(
        api.json("POST", "/api/models/scan", Some(r#"{"provider":"mock"}"#))
            .await["count"],
        2
    );
    let chk = api
        .json(
            "POST",
            "/api/models/check",
            Some(r#"{"provider":"mock","model":"mock-coder"}"#),
        )
        .await;
    assert_eq!(chk["available"], true);

    // chat con streaming y persistencia
    let (s, sse) = api
        .req(
            "POST",
            "/api/chat",
            Some(r#"{"provider":"mock","model":"mock-coder","message":"hola"}"#),
        )
        .await;
    assert_eq!(s, 200);
    assert!(
        sse.contains("event: delta") && sse.contains("Hola ") && sse.contains("event: done"),
        "{sse}"
    );
    let convs = api.json("GET", "/api/conversations", None).await;
    let cid = convs[0]["id"].as_str().unwrap().to_string();
    let c = api
        .json("GET", &format!("/api/conversations/{cid}"), None)
        .await;
    assert_eq!(c["messages"].as_array().unwrap().len(), 2);
    assert_eq!(c["messages"][1]["content"], "Hola mundo");

    // AUTO AI elige entre modelos con clave activa
    let (_, sse) = api.req("POST", "/api/chat", Some(&format!(r#"{{"provider":"auto","mode":"coding","allow_paid":true,"conversation_id":"{cid}","message":"otra"}}"#))).await;
    assert!(
        sse.contains("event: model") && sse.contains("event: done"),
        "{sse}"
    );

    // Multi AI eliminado: la ruta ya no existe
    assert_eq!(
        api.req(
            "POST",
            "/api/multi",
            Some(r#"{"message":"x","targets":[]}"#)
        )
        .await
        .0,
        404
    );

    // AI Team con registro persistente y reanudación sin repetir pasos
    let t = api.json("POST", "/api/team", Some(r#"{"task":"t","agents":[{"name":"A","role":"planificar","provider":"mock","model":"mock-coder"},{"name":"B","role":"revisar","provider":"mock","model":"mock-small"}]}"#)).await;
    assert_eq!(t.as_array().unwrap().len(), 2);
    let run_id = t[0]["run_id"].as_str().unwrap();
    // Reanudar un equipo ya completado devuelve los mismos pasos sin volver a llamar al proveedor.
    let again = api
        .json(
            "POST",
            "/api/team",
            Some(&format!(
                r#"{{"task":"t","run_id":"{run_id}","agents":[{{"name":"A","role":"planificar","provider":"mock","model":"mock-coder"}},{{"name":"B","role":"revisar","provider":"mock","model":"mock-small"}}]}}"#
            )),
        )
        .await;
    assert_eq!(again.as_array().unwrap().len(), 2);
    assert_eq!(again[0]["text"], t[0]["text"]);
    let detail = api
        .json("GET", &format!("/api/team/runs/{run_id}"), None)
        .await;
    assert_eq!(detail["run"]["status"], "completed");
    assert_eq!(detail["agents"].as_array().unwrap().len(), 2);

    // AI Team: sin autorización de pago, el modo automático no elige modelos de precio
    // desconocido/de pago; con allow_paid=true sí, y la ejecución guarda sus agentes.
    let (s, _) = api
        .req(
            "POST",
            "/api/team",
            Some(r#"{"task":"auto","agents":[{"name":"Auto","role":"planificar","provider":"","model":""}],"allow_paid":false}"#),
        )
        .await;
    assert_eq!(
        s, 400,
        "el modo automático no debe usar modelos de pago sin autorización"
    );
    let auto = api
        .json(
            "POST",
            "/api/team",
            Some(r#"{"task":"auto","agents":[{"name":"Auto","role":"planificar","provider":"","model":""}],"allow_paid":true}"#),
        )
        .await;
    assert_eq!(auto.as_array().unwrap().len(), 1);
    assert_eq!(auto[0]["provider"], "mock");
    assert_eq!(auto[0]["model"], "mock-coder");
    let auto_run = auto[0]["run_id"].as_str().unwrap();
    let runs = api.json("GET", "/api/team/runs", None).await;
    let saved = runs
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == auto_run)
        .expect("la ejecución debe aparecer en /api/team/runs");
    assert_eq!(saved["agents"][0]["provider"], "mock");
    assert_eq!(saved["agents"][0]["model"], "mock-coder");
    assert_eq!(saved["allow_paid"], true);
    // Reanudar indicando solo el run_id (sin agentes) usa los guardados en el checkpoint.
    let resumed = api
        .json(
            "POST",
            "/api/team",
            Some(&format!(r#"{{"task":"","run_id":"{auto_run}"}}"#)),
        )
        .await;
    assert_eq!(resumed.as_array().unwrap().len(), 1);
    assert_eq!(resumed[0]["text"], auto[0]["text"]);

    // Estados globales, uso local y Centro de IA
    let agents = api.json("GET", "/api/agents", None).await;
    assert_eq!(agents["reservations"].as_array().unwrap().len(), 0);
    assert!(agents["agents"]
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a["agent_key"] == "mock/mock-coder" && a["state"] == "available"));
    let center = api.json("GET", "/api/ai-center", None).await;
    assert_eq!(center["totals"]["busy"], 0);
    assert!(
        center["totals"]["usage_local"]["requests"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert!(center["usage"]
        .as_array()
        .unwrap()
        .iter()
        .any(|u| u["basis"] == "local"));
    assert!(
        center["quota"]
            .as_array()
            .unwrap()
            .iter()
            .all(|q| q["reported"] == false),
        "el mock no informa cuotas: no se inventan"
    );
    let models = api.json("GET", "/api/models", None).await;
    assert_eq!(models[0]["price_kind"], "unknown");

    // errores: sin clave activa -> mensaje claro
    api.json("DELETE", &format!("/api/keys/{good_id}"), None)
        .await;
    api.json("DELETE", &format!("/api/keys/{bad_id}"), None)
        .await;
    let (s, body) = api
        .req(
            "POST",
            "/api/chat",
            Some(r#"{"provider":"mock","model":"mock-coder","message":"hola"}"#),
        )
        .await;
    assert_eq!(s, 200); // el error llega como evento SSE
    assert!(body.contains("event: error"), "{body}");

    api.json("DELETE", &format!("/api/conversations/{cid}"), None)
        .await;
    assert_eq!(
        api.req("GET", &format!("/api/conversations/{cid}"), None)
            .await
            .0,
        404
    );
}

#[tokio::test]
async fn project_files_agent_git_and_terminal() {
    let provider = spawn_provider().await;
    let (api, _d) = start().await;
    let p = api
        .json(
            "POST",
            "/api/projects",
            Some(r#"{"name":"demo","language":"rust"}"#),
        )
        .await;
    let id = p["id"].as_str().unwrap();

    api.json(
        "PUT",
        &format!("/api/projects/{id}/file?path=src/a.txt"),
        Some(r#"{"content":"uno\n"}"#),
    )
    .await;
    assert_eq!(
        api.json(
            "GET",
            &format!("/api/projects/{id}/file?path=src/a.txt"),
            None
        )
        .await["content"],
        "uno\n"
    );
    // el sandbox rechaza salir de la raíz
    assert_eq!(
        api.req(
            "GET",
            &format!("/api/projects/{id}/file?path=../../etc/passwd"),
            None
        )
        .await
        .0,
        403
    );
    let found = api
        .json(
            "GET",
            &format!("/api/projects/{id}/search?q=uno&content=true"),
            None,
        )
        .await;
    assert_eq!(found.as_array().unwrap().len(), 1);

    // agente: sin consentimiento no se envía nada; sin aprobación no se aplica
    let (s, _) = api.req("POST", &format!("/api/projects/{id}/agent/propose"), Some(r#"{"provider":"mock","model":"m","instruction":"x","share_files":["src/a.txt"],"consent":false}"#)).await;
    assert_eq!(s, 403);
    let changes =
        r#"[{"path":"src/a.txt","content":"dos\n"},{"path":"src/b.txt","content":"nuevo\n"}]"#;
    let (s, _) = api
        .req(
            "POST",
            &format!("/api/projects/{id}/agent/apply"),
            Some(&format!(r#"{{"changes":{changes},"approved":false}}"#)),
        )
        .await;
    assert_eq!(s, 403);
    let ap = api
        .json(
            "POST",
            &format!("/api/projects/{id}/agent/apply"),
            Some(&format!(r#"{{"changes":{changes},"approved":true}}"#)),
        )
        .await;
    assert_eq!(
        api.json(
            "GET",
            &format!("/api/projects/{id}/file?path=src/a.txt"),
            None
        )
        .await["content"],
        "dos\n"
    );
    api.json(
        "POST",
        &format!("/api/projects/{id}/agent/undo"),
        Some(&format!(
            r#"{{"changes":{changes},"restore_id":"{}"}}"#,
            ap["restore_id"].as_str().unwrap()
        )),
    )
    .await;
    assert_eq!(
        api.json(
            "GET",
            &format!("/api/projects/{id}/file?path=src/a.txt"),
            None
        )
        .await["content"],
        "uno\n"
    );
    assert_eq!(
        api.req(
            "GET",
            &format!("/api/projects/{id}/file?path=src/b.txt"),
            None
        )
        .await
        .0,
        404
    );
    let _ = provider;

    // git local
    assert_eq!(
        api.json("GET", &format!("/api/projects/{id}/git"), None)
            .await["initialized"],
        false
    );
    api.json("POST", &format!("/api/projects/{id}/git/init"), None)
        .await;
    api.json(
        "POST",
        &format!("/api/projects/{id}/git/commit"),
        Some(r#"{"message":"inicial"}"#),
    )
    .await;
    let g = api
        .json("GET", &format!("/api/projects/{id}/git"), None)
        .await;
    assert_eq!(g["log"][0]["message"].as_str().unwrap().trim(), "inicial");

    // terminal controlada
    let t = api
        .json(
            "POST",
            &format!("/api/projects/{id}/terminal"),
            Some(r#"{"command":"echo hola"}"#),
        )
        .await;
    assert_eq!(t["stdout"].as_str().unwrap().trim(), "hola");
    // ls y cat son internos: funcionan igual en Windows, Linux y Android
    let t = api
        .json(
            "POST",
            &format!("/api/projects/{id}/terminal"),
            Some(r#"{"command":"cat src/a.txt"}"#),
        )
        .await;
    assert_eq!(t["stdout"].as_str().unwrap(), "uno\n");
    let t = api
        .json(
            "POST",
            &format!("/api/projects/{id}/terminal"),
            Some(r#"{"command":"ls src"}"#),
        )
        .await;
    assert!(t["stdout"].as_str().unwrap().contains("a.txt"));
    for bad in [
        r#"{"command":"cat ../x"}"#,
        r#"{"command":"cat C:\\Windows\\win.ini"}"#,
        r#"{"command":"ls ..\\.."}"#,
    ] {
        assert_eq!(
            api.req("POST", &format!("/api/projects/{id}/terminal"), Some(bad))
                .await
                .0,
            403,
            "{bad}"
        );
    }
    // una herramienta que falta no es un "404" de la ruta: es una petición inválida con mensaje claro
    assert_eq!(
        api.req(
            "POST",
            &format!("/api/projects/{id}/terminal"),
            Some(r#"{"command":"./gradlew --version"}"#)
        )
        .await
        .0,
        400
    );
    assert_eq!(
        api.req(
            "POST",
            &format!("/api/projects/{id}/terminal"),
            Some(r#"{"command":"rm -rf /"}"#)
        )
        .await
        .0,
        403
    );
    assert_eq!(
        api.req(
            "POST",
            &format!("/api/projects/{id}/terminal"),
            Some(r#"{"command":"echo a; echo b"}"#)
        )
        .await
        .0,
        403
    );

    // workflow de APK
    let w = api
        .json(
            "POST",
            &format!("/api/projects/{id}/apk/workflow"),
            Some(r#"{"release":false,"run_tests":true,"rust_android":false}"#),
        )
        .await;
    assert!(w["yaml"].as_str().unwrap().contains("assembleDebug"));
    api.json("DELETE", &format!("/api/projects/{id}"), None)
        .await;
}

#[tokio::test]
async fn project_tasks_autopilot_checkpoints_and_tests() {
    let provider = spawn_provider().await;
    let (api, _d) = start().await;
    api.json(
        "POST",
        "/api/providers/custom",
        Some(&format!(
            r#"{{"id":"mock","name":"Mock","base_url":"{provider}","protocol":"openai"}}"#
        )),
    )
    .await;
    api.json(
        "POST",
        "/api/keys",
        Some(r#"{"provider":"mock","label":"principal","key":"sk-test"}"#),
    )
    .await;
    let p = api
        .json(
            "POST",
            "/api/projects",
            Some(r#"{"name":"demo","language":"rust"}"#),
        )
        .await;
    let id = p["id"].as_str().unwrap();
    api.json(
        "PUT",
        &format!("/api/projects/{id}/file?path=src/a.txt"),
        Some(r#"{"content":"uno\n"}"#),
    )
    .await;

    // El agente propone cambios sin aplicarlos
    let created = api
        .json(
            "POST",
            &format!("/api/projects/{id}/tasks"),
            Some(r#"{"instruction":"crea b.txt","provider":"mock","model":"mock-coder","share_files":["src/a.txt"],"consent":true}"#),
        )
        .await;
    let tid = created["task"]["id"].as_str().unwrap();
    assert_eq!(created["task"]["status"], "proposed");
    assert!(created["diff"].as_str().unwrap().contains("b.txt"));
    assert_eq!(
        api.req(
            "GET",
            &format!("/api/projects/{id}/file?path=src/b.txt"),
            None
        )
        .await
        .0,
        404,
        "proponer no debe escribir archivos"
    );
    // Aplicar con aprobación explícita crea archivo y checkpoint; no se puede aplicar dos veces
    let applied = api
        .json(
            "POST",
            &format!("/api/projects/{id}/tasks/{tid}/apply"),
            Some(r#"{"approved":true,"run_tests":false}"#),
        )
        .await;
    assert_eq!(applied["task"]["status"], "applied");
    assert_eq!(
        api.json(
            "GET",
            &format!("/api/projects/{id}/file?path=src/b.txt"),
            None
        )
        .await["content"],
        "generado\n"
    );
    assert_eq!(
        api.req(
            "POST",
            &format!("/api/projects/{id}/tasks/{tid}/apply"),
            Some(r#"{"approved":true}"#)
        )
        .await
        .0,
        409
    );
    assert_eq!(
        api.req(
            "POST",
            &format!("/api/projects/{id}/tasks/{tid}/reject"),
            Some("{}")
        )
        .await
        .0,
        409
    );

    // Rechazar una propuesta pendiente no toca archivos.
    let to_reject = api
        .json(
            "POST",
            &format!("/api/projects/{id}/tasks"),
            Some(r#"{"instruction":"crea b.txt","provider":"mock","model":"mock-coder","consent":true}"#),
        )
        .await;
    let rtid = to_reject["task"]["id"].as_str().unwrap();
    let rejected = api
        .json(
            "POST",
            &format!("/api/projects/{id}/tasks/{rtid}/reject"),
            Some(r#"{"reason":"Rechazada por el usuario"}"#),
        )
        .await;
    assert_eq!(rejected["status"], "rejected");
    assert_eq!(
        api.json(
            "GET",
            &format!("/api/projects/{id}/file?path=src/b.txt"),
            None
        )
        .await["content"],
        "generado\n",
        "rechazar no debe modificar archivos"
    );

    // Una propuesta que elimina archivos exige allow_delete=true de forma explícita.
    let del_task = api
        .json(
            "POST",
            &format!("/api/projects/{id}/tasks"),
            Some(r#"{"instruction":"elimina b.txt","provider":"mock","model":"mock-coder","consent":true}"#),
        )
        .await;
    let dtid = del_task["task"]["id"].as_str().unwrap();
    assert!(del_task["task"]["changes_json"]
        .as_str()
        .unwrap()
        .contains("\"content\":null"));
    let (s, body) = api
        .req(
            "POST",
            &format!("/api/projects/{id}/tasks/{dtid}/apply"),
            Some(r#"{"approved":true,"run_tests":false}"#),
        )
        .await;
    assert_eq!(s, 403, "sin allow_delete no se puede eliminar: {body}");
    assert_eq!(
        api.req(
            "GET",
            &format!("/api/projects/{id}/file?path=src/b.txt"),
            None
        )
        .await
        .0,
        200,
        "el archivo debe seguir existiendo tras el rechazo de seguridad"
    );
    let del_applied = api
        .json(
            "POST",
            &format!("/api/projects/{id}/tasks/{dtid}/apply"),
            Some(r#"{"approved":true,"allow_delete":true,"run_tests":false}"#),
        )
        .await;
    assert_eq!(del_applied["task"]["status"], "applied");
    assert_eq!(
        api.req(
            "GET",
            &format!("/api/projects/{id}/file?path=src/b.txt"),
            None
        )
        .await
        .0,
        404,
        "con allow_delete=true el archivo se elimina"
    );

    // Pruebas: comando permitido real
    let tests = api
        .json(
            "POST",
            &format!("/api/projects/{id}/tests"),
            Some(r#"{"command":"echo ok"}"#),
        )
        .await;
    assert_eq!(tests["ran"], true);
    assert_eq!(tests["ok"], true);
    assert_eq!(tests["stdout"].as_str().unwrap().trim(), "ok");

    // Checkpoints: crear, modificar, restaurar incluyendo borrar archivos nuevos
    let cp = api
        .json(
            "POST",
            &format!("/api/projects/{id}/checkpoints"),
            Some(r#"{"label":"manual"}"#),
        )
        .await;
    let cpid = cp["id"].as_str().unwrap();
    api.json(
        "PUT",
        &format!("/api/projects/{id}/file?path=src/a.txt"),
        Some(r#"{"content":"dos\n"}"#),
    )
    .await;
    api.json(
        "PUT",
        &format!("/api/projects/{id}/file?path=src/c.txt"),
        Some(r#"{"content":"nuevo\n"}"#),
    )
    .await;
    let rr = api
        .json(
            "POST",
            &format!("/api/projects/{id}/checkpoints/{cpid}/restore"),
            Some("{}"),
        )
        .await;
    assert!(rr["safety_checkpoint"]["id"].as_str().is_some());
    assert_eq!(
        api.json(
            "GET",
            &format!("/api/projects/{id}/file?path=src/a.txt"),
            None
        )
        .await["content"],
        "uno\n"
    );
    assert_eq!(
        api.req(
            "GET",
            &format!("/api/projects/{id}/file?path=src/c.txt"),
            None
        )
        .await
        .0,
        404
    );

    // Autopilot: genera y (con auto_apply) aplica sin aprobación manual
    api.json(
        "POST",
        &format!("/api/projects/{id}/autopilot"),
        Some(r#"{"goal":"crea b.txt"}"#),
    )
    .await;
    let step = api
        .json(
            "POST",
            &format!("/api/projects/{id}/autopilot/continue"),
            Some(r#"{"consent":true,"auto_apply":true,"run_tests":false,"provider":"mock","model":"mock-coder"}"#),
        )
        .await;
    assert_eq!(step["applied"], true);
    assert_eq!(step["autopilot"]["status"], "active");
    assert_eq!(step["autopilot"]["cursor"], 1);
    assert_eq!(step["task"]["status"], "applied");
    let ap = api
        .json("GET", &format!("/api/projects/{id}/autopilot"), None)
        .await;
    assert_eq!(ap["autopilot"]["cursor"], 1);
    assert!(ap["tasks"].as_array().unwrap().len() >= 2);
}

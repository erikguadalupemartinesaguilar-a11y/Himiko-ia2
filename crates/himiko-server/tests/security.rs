//! La API local solo debe responder a la app (token) y al origen de la propia interfaz.
use himiko_server::{router, secured_router, AppState};

async fn serve(secured: Option<&str>) -> (String, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).unwrap();
    let app = match secured {
        Some(t) => secured_router(state, t.to_string()),
        None => router(state),
    };
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (format!("http://{addr}"), dir)
}

#[tokio::test]
async fn sin_token_se_rechaza_y_con_token_funciona() {
    let (base, _d) = serve(Some("secreto-de-prueba")).await;
    let c = reqwest::Client::new();

    // /api/health es público (sirve para saber si el núcleo ya arrancó).
    assert_eq!(
        c.get(format!("{base}/api/health"))
            .send()
            .await
            .unwrap()
            .status(),
        200
    );

    let r = c.get(format!("{base}/api/keys")).send().await.unwrap();
    assert_eq!(r.status(), 401);
    let r = c
        .get(format!("{base}/api/keys"))
        .header("x-himiko-token", "otro")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
    let r = c
        .get(format!("{base}/api/keys"))
        .header("x-himiko-token", "secreto-de-prueba")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    // Operaciones peligrosas también quedan cerradas sin token.
    let r = c
        .post(format!("{base}/api/projects"))
        .header("content-type", "application/json")
        .body(r#"{"name":"x"}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
}

#[tokio::test]
async fn cors_solo_permite_la_interfaz_de_la_app() {
    let (base, _d) = serve(Some("t")).await;
    let c = reqwest::Client::new();
    let preflight = |origin: &'static str| {
        c.request(reqwest::Method::OPTIONS, format!("{base}/api/keys"))
            .header("Origin", origin)
            .header("Access-Control-Request-Method", "GET")
            .header("Access-Control-Request-Headers", "x-himiko-token")
            .send()
    };
    let ok = preflight("http://tauri.localhost").await.unwrap();
    assert_eq!(ok.status(), 200);
    assert_eq!(
        ok.headers().get("access-control-allow-origin").unwrap(),
        "http://tauri.localhost"
    );
    let evil = preflight("http://evil.example").await.unwrap();
    assert!(evil.headers().get("access-control-allow-origin").is_none());
}

#[tokio::test]
async fn cors_permite_put_para_guardar_archivos_desde_la_interfaz() {
    // La interfaz guarda archivos con PUT desde otro origen que el núcleo (tauri.localhost →
    // 127.0.0.1:8787): sin PUT en la preflight, el editor no podría guardar en la app.
    let (base, _d) = serve(Some("t")).await;
    let c = reqwest::Client::new();
    let r = c
        .request(
            reqwest::Method::OPTIONS,
            format!("{base}/api/projects/x/file"),
        )
        .header("Origin", "http://tauri.localhost")
        .header("Access-Control-Request-Method", "PUT")
        .header(
            "Access-Control-Request-Headers",
            "content-type,x-himiko-token",
        )
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let methods = r
        .headers()
        .get("access-control-allow-methods")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(methods.contains("PUT"), "{methods}");
}

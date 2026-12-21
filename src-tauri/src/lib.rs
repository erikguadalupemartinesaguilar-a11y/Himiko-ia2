use tauri::{Manager, RunEvent};

/// Arranca el núcleo Rust (API local) dentro de la app; la interfaz lo usa por 127.0.0.1:8787.
fn start_core(data_dir: std::path::PathBuf, token: String) {
    std::thread::spawn(move || {
        let rt = match tokio::runtime::Runtime::new() {
            Ok(rt) => rt,
            Err(e) => {
                eprintln!("HIMIKO: fallo al crear runtime tokio: {e}");
                return;
            }
        };
        rt.block_on(async {
            let state = match himiko_server::AppState::open(&data_dir) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("HIMIKO: fallo al abrir estado: {e}");
                    return;
                }
            };
            // Reintentos de bind por si el puerto está en TIME_WAIT
            let mut listener = None;
            for i in 0..5 {
                match tokio::net::TcpListener::bind("127.0.0.1:8787").await {
                    Ok(l) => {
                        listener = Some(l);
                        break;
                    }
                    Err(e) => {
                        eprintln!("HIMIKO: reintento bind {i}/5: {e}");
                        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                    }
                }
            }
            let Some(listener) = listener else {
                eprintln!("HIMIKO: puerto 8787 permanentemente ocupado");
                return;
            };
            if let Err(e) = axum::serve(listener, himiko_server::secured_router(state, token)).await
            {
                eprintln!("HIMIKO: servidor detenido por error: {e}");
            }
        });
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Token aleatorio por arranque: en Android cualquier otra app puede abrir 127.0.0.1:8787, así que
    // la API solo responde a quien lo presente. Solo lo conoce el núcleo y la WebView de esta app.
    let token = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let app = tauri::Builder::default()
        .setup(move |app| {
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            start_core(dir, token.clone());
            // La ventana se crea aquí (y no en tauri.conf.json) para inyectar el token antes de que
            // cargue la interfaz.
            tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::default())
                .title("HIMIKO IA")
                .initialization_script(format!("window.__HIMIKO_TOKEN__ = {token:?};"))
                .build()?;
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error al iniciar HIMIKO IA");

    app.run(|_app_handle, event| {
        if let RunEvent::Exit = event {
            println!("HIMIKO: cerrando aplicación...");
        }
    });
}

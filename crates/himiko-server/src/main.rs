use std::net::SocketAddr;
use std::path::PathBuf;

#[tokio::main]
async fn main() {
    let dir = PathBuf::from(std::env::var("HIMIKO_DATA").unwrap_or_else(|_| "./data".into()));
    let addr = std::env::var("HIMIKO_ADDR").unwrap_or_else(|_| "127.0.0.1:8787".into());
    // Con HIMIKO_API_TOKEN la API exige la cabecera `x-himiko-token`.
    let token = std::env::var("HIMIKO_API_TOKEN")
        .ok()
        .filter(|t| !t.is_empty());
    // Sin token la API no tiene autenticación: solo puede escuchar en la interfaz local.
    let parsed: SocketAddr = addr
        .parse()
        .unwrap_or_else(|e| panic!("HIMIKO_ADDR inválida ({addr}): {e}"));
    if token.is_none() && !parsed.ip().is_loopback() {
        panic!(
            "HIMIKO_ADDR={addr} no es local: defínelo en 127.0.0.1 o configura HIMIKO_API_TOKEN"
        );
    }
    let state = himiko_server::AppState::open(&dir).expect("no se pudo abrir el almacenamiento");
    let listener = tokio::net::TcpListener::bind(parsed)
        .await
        .expect("puerto ocupado");
    eprintln!(
        "HIMIKO core escuchando en http://{addr} (datos en {})",
        dir.display()
    );
    let app = match token {
        Some(t) => himiko_server::secured_router(state, t),
        None => himiko_server::router(state),
    };
    axum::serve(listener, app).await.unwrap();
}

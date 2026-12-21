//! Ejecutor HTTP real (reqwest + rustls): peticiones, reintentos con espera y streaming SSE cancelable.
use futures_util::StreamExt;
use himiko_core::{HimikoError, HttpRequest, Result};
use std::time::Duration;
pub use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone)]
pub struct Response {
    pub status: u16,
    pub body: String,
    /// Cabeceras normalizadas a minúsculas (p. ej. cuota `x-ratelimit-*` del proveedor).
    pub headers: Vec<(String, String)>,
}

fn collect_headers(resp: &reqwest::Response) -> Vec<(String, String)> {
    resp.headers()
        .iter()
        .map(|(k, v)| {
            (
                k.as_str().to_ascii_lowercase(),
                v.to_str().unwrap_or_default().to_string(),
            )
        })
        .collect()
}

pub fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .user_agent("himiko-ai-hub")
        .build()
        .expect("cliente HTTP")
}

fn build(c: &reqwest::Client, r: &HttpRequest) -> Result<reqwest::RequestBuilder> {
    let m = reqwest::Method::from_bytes(r.method.as_bytes())
        .map_err(|e| HimikoError::Network(e.to_string()))?;
    let mut b = c.request(m, &r.url);
    for (k, v) in &r.headers {
        b = b.header(k, v);
    }
    Ok(match &r.body {
        Some(body) => b.body(body.clone()),
        None => b,
    })
}

fn net_err(e: reqwest::Error) -> HimikoError {
    // Se omite la URL: puede contener datos sensibles.
    HimikoError::Network(e.without_url().to_string())
}

/// Tiempo máximo de una petición completa que no es streaming. Sin él, un servidor que acepta la
/// conexión y no responde (habitual en redes móviles) dejaría la petición colgada para siempre.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

pub async fn send(c: &reqwest::Client, r: &HttpRequest) -> Result<Response> {
    let req = build(c, r)?;
    let fut = async {
        let resp = req.send().await.map_err(net_err)?;
        let status = resp.status().as_u16();
        let headers = collect_headers(&resp);
        let body = resp.text().await.map_err(net_err)?;
        Ok::<Response, HimikoError>(Response {
            status,
            body,
            headers,
        })
    };
    tokio::time::timeout(REQUEST_TIMEOUT, fut)
        .await
        .map_err(|_| HimikoError::Network("tiempo de espera agotado".into()))?
}

/// Devuelve error `Http` si el estado no es 2xx.
pub async fn send_ok(c: &reqwest::Client, r: &HttpRequest) -> Result<String> {
    let resp = send(c, r).await?;
    if (200..300).contains(&resp.status) {
        Ok(resp.body)
    } else {
        Err(HimikoError::Http {
            status: resp.status,
            body: resp.body,
        })
    }
}

/// Reintenta 429/5xx y fallos de conexión con espera exponencial.
/// Úsese solo con peticiones seguras de repetir (lecturas o con idempotencia garantizada).
pub async fn send_with_retry(
    c: &reqwest::Client,
    r: &HttpRequest,
    retries: u32,
    base: Duration,
) -> Result<Response> {
    let mut attempt = 0;
    loop {
        let res = send(c, r).await;
        let retryable = match &res {
            Ok(x) => x.status == 429 || x.status >= 500,
            Err(HimikoError::Network(_)) => true,
            Err(_) => false,
        };
        if !retryable || attempt >= retries {
            return res;
        }
        tokio::time::sleep(base * 2u32.pow(attempt)).await;
        attempt += 1;
    }
}

/// Lee la respuesta línea a línea (SSE). `on_line` devuelve `false` para detener.
/// Cancelar el token corta la conexión. No se reintenta: un stream a medias no es seguro de repetir.
pub async fn stream_lines<F>(
    c: &reqwest::Client,
    r: &HttpRequest,
    cancel: &CancellationToken,
    on_line: F,
) -> Result<()>
where
    F: FnMut(&str) -> bool,
{
    stream_lines_with_headers(c, r, cancel, |_| {}, on_line).await
}

/// Igual que `stream_lines`, pero expone las cabeceras HTTP de la respuesta (cuotas informadas).
pub async fn stream_lines_with_headers<H, F>(
    c: &reqwest::Client,
    r: &HttpRequest,
    cancel: &CancellationToken,
    on_headers: H,
    mut on_line: F,
) -> Result<()>
where
    H: FnOnce(&[(String, String)]),
    F: FnMut(&str) -> bool,
{
    let resp = build(c, r)?.send().await.map_err(net_err)?;
    let status = resp.status().as_u16();
    let headers = collect_headers(&resp);
    on_headers(&headers);
    if !(200..300).contains(&status) {
        return Err(HimikoError::Http {
            status,
            body: resp.text().await.unwrap_or_default(),
        });
    }
    let mut bytes = resp.bytes_stream();
    let mut buf: Vec<u8> = Vec::new();
    loop {
        tokio::select! {
            _ = cancel.cancelled() => return Err(HimikoError::Cancelled),
            next = bytes.next() => match next {
                None => break,
                Some(chunk) => {
                    buf.extend_from_slice(&chunk.map_err(net_err)?);
                    while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
                        let line: Vec<u8> = buf.drain(..=pos).collect();
                        let line = String::from_utf8_lossy(&line);
                        if !on_line(line.trim_end_matches(['\n', '\r'])) { return Ok(()); }
                    }
                }
            }
        }
    }
    if !buf.is_empty() {
        on_line(String::from_utf8_lossy(&buf).trim_end());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// Servidor local mínimo: responde con cada elemento de `responses` en orden.
    async fn mock(responses: Vec<String>) -> (String, Arc<AtomicUsize>) {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let h = hits.clone();
        tokio::spawn(async move {
            loop {
                let (mut s, _) = l.accept().await.unwrap();
                let i = h.fetch_add(1, Ordering::SeqCst).min(responses.len() - 1);
                let resp = responses[i].clone();
                tokio::spawn(async move {
                    let mut b = [0u8; 4096];
                    let _ = s.read(&mut b).await;
                    let _ = s.write_all(resp.as_bytes()).await;
                    let _ = s.shutdown().await;
                });
            }
        });
        (format!("http://{addr}"), hits)
    }

    fn http(status: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }
    fn get(url: String) -> HttpRequest {
        HttpRequest {
            method: "GET".into(),
            url,
            headers: vec![("X-Test".into(), "1".into())],
            body: None,
        }
    }

    #[tokio::test]
    async fn send_returns_status_and_body() {
        let (url, _) = mock(vec![http("200 OK", "hola")]).await;
        let r = send(&client(), &get(url)).await.unwrap();
        assert_eq!((r.status, r.body.as_str()), (200, "hola"));
    }

    #[tokio::test]
    async fn send_ok_maps_http_errors() {
        let (url, _) = mock(vec![http("401 Unauthorized", "bad key")]).await;
        match send_ok(&client(), &get(url)).await {
            Err(HimikoError::Http { status, body }) => {
                assert_eq!((status, body.as_str()), (401, "bad key"))
            }
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn retries_429_then_succeeds() {
        let (url, hits) = mock(vec![
            http("429 Too Many Requests", "slow"),
            http("200 OK", "ok"),
        ])
        .await;
        let r = send_with_retry(&client(), &get(url), 3, Duration::from_millis(5))
            .await
            .unwrap();
        assert_eq!(r.status, 200);
        assert_eq!(hits.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn does_not_retry_client_errors() {
        let (url, hits) = mock(vec![http("400 Bad Request", "x")]).await;
        let r = send_with_retry(&client(), &get(url), 3, Duration::from_millis(5))
            .await
            .unwrap();
        assert_eq!(r.status, 400);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn streams_lines() {
        let (url, _) = mock(vec![http("200 OK", "data: a\n\ndata: b\ndata: [DONE]\n")]).await;
        let mut got = vec![];
        stream_lines(&client(), &get(url), &CancellationToken::new(), |l| {
            got.push(l.to_string());
            true
        })
        .await
        .unwrap();
        assert_eq!(got, vec!["data: a", "", "data: b", "data: [DONE]"]);
    }

    #[tokio::test]
    async fn stream_can_be_cancelled() {
        // Servidor que envía una línea y se queda abierto.
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move {
            let (mut s, _) = l.accept().await.unwrap();
            let mut b = [0u8; 1024];
            let _ = s.read(&mut b).await;
            let _ = s
                .write_all(
                    b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n8\r\ndata: x\n\r\n",
                )
                .await;
            tokio::time::sleep(Duration::from_secs(30)).await;
        });
        let token = CancellationToken::new();
        let t2 = token.clone();
        let res = stream_lines(&client(), &get(url), &token, move |_| {
            t2.cancel();
            true
        })
        .await;
        assert!(matches!(res, Err(HimikoError::Cancelled)));
    }

    #[tokio::test]
    async fn connection_failure_is_network_error() {
        let res = send(&client(), &get("http://127.0.0.1:1".into())).await;
        assert!(matches!(res, Err(HimikoError::Network(_))));
    }
}

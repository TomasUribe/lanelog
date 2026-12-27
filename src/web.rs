//! Serves the app's pages and data to this computer only.
use crate::bluetooth::{self, Bluetooth};
use anyhow::{ensure, Result};
use axum::{
    body::Bytes, extract::{DefaultBodyLimit, Request, State}, http::{header, Method, StatusCode, Uri},
    middleware::{self, Next}, response::{IntoResponse, Response}, routing::{any, get}, Json, Router,
};
use chrono::Local;
use lanelog::api::{App, Call, Reply, Task};

/// Other websites open in the same browser must not be able to read or change anything here.
async fn only_this_computer(r: Request, next: Next) -> Response {
    let host = r.headers().get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("");
    let name = host.rsplit_once(':').map_or(host, |(n, _)| n);
    let changes = !matches!(*r.method(), Method::GET | Method::HEAD);
    if !matches!(name, "127.0.0.1" | "localhost" | "[::1]") || changes && !r.headers().contains_key("x-lanelog") {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut out = next.run(r).await;
    let h = out.headers_mut();
    h.insert(header::CONTENT_SECURITY_POLICY, "default-src 'self'; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'".parse().unwrap());
    h.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    h.insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    out
}

/// Does one Bluetooth task from finding the goggles to hanging up.
pub async fn goggles(app: &App, task: Task) -> Result<String> {
    match task {
        Task::Scan => {
            let found = bluetooth::scan(std::time::Duration::from_secs(20)).await?;
            let n = found.len();
            app.job().found = found;
            ensure!(n > 0, "No goggles found. Turn them on and keep them close");
            Ok("Goggles found".into())
        }
        Task::Pair => {
            let ask = app.clone();
            let f = bluetooth::pair(|code| async move {
                let (tx, rx) = futures::channel::oneshot::channel();
                { let mut j = ask.job(); (j.code, j.reply) = (Some(code), Some(tx)); }
                rx.await.unwrap_or(false)
            }).await?;
            app.job().found = vec![f];
            Ok("Paired".into())
        }
        task => {
            let mut link = Bluetooth::connect().await?;
            let r = app.run(&mut link, task, Local::now().timestamp()).await;
            link.close().await;
            r
        }
    }
}

async fn api(State(app): State<App>, method: Method, uri: Uri, body: Bytes) -> Response {
    let path = uri.path_and_query().map_or("", |p| p.as_str()).trim_start_matches("/api/").to_string();
    let a = app.clone();
    let reply = tokio::task::spawn_blocking(move || a.handle(&Call { method: method.as_str(), path: &path, body: &body, now: Local::now().fixed_offset() })).await;
    match reply {
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        Ok(Reply::Json(status, v)) => (StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), Json(v)).into_response(),
        Ok(Reply::File { mime, name, data }) => {
            let safe: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c)).collect();
            ([(header::CONTENT_TYPE, mime.to_string()), (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{safe}\""))], data).into_response()
        }
        Ok(Reply::Start(task)) => {
            let (app, a) = (app.clone(), app);
            let work = tokio::spawn(async move { goggles(&a, task).await });
            tokio::spawn(async move { app.finish(work.await.unwrap_or_else(|_| Err(anyhow::anyhow!("something went wrong inside LaneLog")))) });
            Json(serde_json::json!({})).into_response()
        }
    }
}

pub fn router(app: App) -> Router {
    let page = |kind: &'static str, body: &'static str| get(move || async move { ([(header::CONTENT_TYPE, kind)], body) });
    Router::new()
        .route("/", page("text/html; charset=utf-8", include_str!("../ui/index.html")))
        .route("/app.js", page("text/javascript; charset=utf-8", include_str!("../ui/app.js")))
        .route("/licences.txt", page("text/plain; charset=utf-8", include_str!("../ui/licences.txt")))
        .route("/engine.js", page("text/javascript; charset=utf-8", include_str!("../ui/engine.js")))
        .route("/style.css", page("text/css; charset=utf-8", include_str!("../ui/style.css")))
        .route("/api/{*path}", any(api))
        .layer(DefaultBodyLimit::max(300 << 20))
        .layer(middleware::from_fn(only_this_computer))
        .with_state(app)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use tower::ServiceExt;

    #[tokio::test]
    async fn refuses_other_websites() {
        let dir = std::env::temp_dir().join(format!("lanelog-test-{}", std::process::id()));
        let app = App::new(crate::open(&dir).unwrap(), "desktop");
        let call = |method: &str, path: &str, host: &str, ours: bool, body: &str| {
            let mut r = Request::builder().method(method).uri(path).header("host", host);
            if ours { r = r.header("x-lanelog", "1") }
            let r = r.body(Body::from(body.to_string())).unwrap();
            let app = app.clone();
            async move { router(app).oneshot(r).await.unwrap().status().as_u16() }
        };
        assert_eq!(call("GET", "/api/overview", "127.0.0.1:7878", false, "").await, 200);
        assert_eq!(call("GET", "/api/overview", "evil.example", false, "").await, 403);
        assert_eq!(call("PUT", "/api/settings", "localhost:1", false, "{}").await, 403);
        assert_eq!(call("PUT", "/api/settings", "localhost:1", true, "{}").await, 200);
        assert_eq!(call("GET", "/api/backup", "localhost", false, "").await, 200);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

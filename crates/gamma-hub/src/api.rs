//! The hub's HTTP and WebSocket API (loopback only, token required).

use crate::events::Event;
use crate::jobs::RunRequest;
use crate::projects::{ProjectState, file_tree};
use crate::state::Hub;
use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use gamma_core::refs::ObjRef;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

pub struct ApiError(StatusCode, pub String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error": self.1}))).into_response()
    }
}

impl<E: Into<anyhow::Error>> From<E> for ApiError {
    fn from(e: E) -> Self {
        let e: anyhow::Error = e.into();
        let msg = format!("{e:#}");
        let code = if msg.starts_with("no ")
            || msg.contains("not found")
            || msg.contains("does not exist")
        {
            StatusCode::NOT_FOUND
        } else {
            StatusCode::BAD_REQUEST
        };
        ApiError(code, msg)
    }
}

type R<T> = Result<T, ApiError>;
type Q = Query<HashMap<String, String>>;

fn bad(msg: impl Into<String>) -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, msg.into())
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> R<T> {
    match tokio::task::spawn_blocking(f).await {
        Ok(r) => r.map_err(ApiError::from),
        Err(e) => Err(ApiError(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("internal error: {e}"),
        )),
    }
}

fn bin(data: Vec<u8>) -> Response {
    ([(header::CONTENT_TYPE, "application/octet-stream")], data).into_response()
}

fn png(data: Vec<u8>) -> Response {
    (
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        data,
    )
        .into_response()
}

async fn auth(State(hub): State<Hub>, req: Request, next: Next) -> Response {
    // DNS rebinding: only loopback host names
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    let hostname = host.rsplit_once(':').map(|(h, _)| h).unwrap_or(host);
    let public = hub
        .public_hosts
        .read()
        .unwrap()
        .iter()
        .any(|h| h.eq_ignore_ascii_case(hostname));
    if !matches!(hostname, "127.0.0.1" | "localhost" | "[::1]" | "") && !public {
        return (StatusCode::FORBIDDEN, "forbidden host").into_response();
    }
    // behind a proxy that adds the token, a page of another site must not reach the
    // hub through the person's browser: requests that name an origin come from this one
    if public
        && let Some(origin) = req
            .headers()
            .get(header::ORIGIN)
            .and_then(|o| o.to_str().ok())
    {
        let o = origin
            .strip_prefix("https://")
            .or_else(|| origin.strip_prefix("http://"))
            .unwrap_or("");
        if !o.eq_ignore_ascii_case(host) {
            return (StatusCode::FORBIDDEN, "forbidden origin").into_response();
        }
    }
    let path = req.uri().path();
    if !(path.starts_with("/api/") || path == "/mcp") {
        return next.run(req).await;
    }
    let ok_header = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .map(|s| s == format!("Bearer {}", hub.token))
        .unwrap_or(false);
    let ok_query = req
        .uri()
        .query()
        .map(|q| q.split('&').any(|kv| kv == format!("token={}", hub.token)))
        .unwrap_or(false);
    if !(ok_header || ok_query) {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer")],
            Json(json!({"error": "missing or wrong token"})),
        )
            .into_response();
    }
    next.run(req).await
}

pub fn router(hub: Hub) -> Router {
    router_with(hub, Router::new())
}

/// The hub's routes and `extra` ones (the MCP endpoint, which the `gamma`
/// program adds), behind the same checks of host, origin and token.
pub fn router_with(hub: Hub, extra: Router<Hub>) -> Router {
    let api = Router::new()
        .merge(extra)
        .route("/api/show", get(show_get))
        .route("/api/p/{id}/terminals", get(terminals).post(terminal_open))
        .route(
            "/api/p/{id}/terminals/{tid}",
            axum::routing::delete(terminal_close),
        )
        .route("/api/p/{id}/terminals/{tid}/ws", get(terminal_ws))
        .route("/api/p/{id}/show", post(show_post))
        .route("/api/connect", get(connect_list))
        .route(
            "/api/connect/{harness}",
            post(connect_add).delete(connect_remove),
        )
        .route("/api/hub", get(hub_info))
        .route("/api/open", post(open))
        .route("/api/examples", get(examples_list))
        .route("/api/examples/{name}/preview.png", get(example_preview))
        .route("/api/examples/{name}/open", post(example_open))
        .route("/api/import", post(import_file))
        .route("/api/import/upload", post(import_upload))
        .route("/api/import/inspect", get(import_inspect))
        .route("/api/p/{id}/export", get(export_sizes).post(export_file))
        .route("/api/p/{id}/export.gm", get(export_download))
        .route("/api/init", post(init))
        .route("/api/jobs", get(jobs))
        .route("/api/jobs/{id}", get(job))
        .route("/api/jobs/{id}/cancel", post(job_cancel))
        .route("/api/jobs/{id}/slice", get(job_slice))
        .route("/api/remotes", get(remotes).post(remote_add))
        .route("/api/remotes/{name}", axum::routing::delete(remote_remove))
        .route("/api/remotes/{name}/test", post(remote_test))
        .route("/api/remotes/{name}/install", post(remote_install))
        .route(
            "/api/agents/providers",
            get(|hub: State<Hub>| async move {
                let cfg = hub.config.lock().unwrap().agent.clone();
                Json(crate::agent::providers(&cfg))
            }),
        )
        .route("/api/config", get(config_get).put(config_put))
        .route("/api/p/{id}", get(project_info))
        .route("/api/p/{id}/files", get(files))
        .route("/api/p/{id}/file", get(file_get).put(file_put))
        .route("/api/p/{id}/raw", get(file_raw))
        .route("/api/p/{id}/build", post(build))
        .route("/api/p/{id}/autobuild", post(autobuild))
        .route("/api/p/{id}/layout", get(layout))
        .route("/api/p/{id}/layout/mesh", get(layout_mesh))
        .route("/api/p/{id}/layout/outline", get(layout_outline))
        .route("/api/p/{id}/layout/mesh3d", get(layout_mesh3d))
        .route("/api/p/{id}/layout/pick", get(layout_pick))
        .route("/api/p/{id}/layout/gap", get(layout_gap))
        .route("/api/p/{id}/layout/query", get(layout_query))
        .route("/api/p/{id}/stack", get(stack_get).put(stack_put))
        .route("/api/p/{id}/sims", get(sims))
        .route("/api/p/{id}/sims/{name}/setup", get(sim_setup))
        .route("/api/p/{id}/sims/{name}/slice", get(sim_slice))
        .route("/api/p/{id}/sims/{name}/run", post(sim_run))
        .route("/api/p/{id}/sims/{name}/mode", get(sim_mode))
        .route("/api/p/{id}/runs", get(runs))
        .route("/api/p/{id}/runs/{sim}/{run}/{what}", get(run_view))
        .route("/api/p/{id}/runs/{sim}/{run}/export", post(run_export))
        .route("/api/p/{id}/check", get(check))
        .route("/api/p/{id}/render", get(render))
        .route(
            "/api/p/{id}/selection",
            get(selection_get).post(selection_set),
        )
        .route(
            "/api/p/{id}/checkpoints",
            get(checkpoints).post(checkpoint_create),
        )
        .route("/api/p/{id}/checkpoints/diff", get(checkpoint_diff))
        .route("/api/p/{id}/comments", get(comments).post(comment_add))
        .route("/api/p/{id}/events", get(events))
        .route("/api/p/{id}/ws", get(ws))
        .route("/api/p/{id}/agent", get(agent_status))
        .route("/api/p/{id}/agent/start", post(agent_start))
        .route("/api/p/{id}/agent/send", post(agent_send))
        .route("/api/p/{id}/agent/stop", post(agent_stop))
        .route("/api/p/{id}/agent/permission", post(agent_permission))
        .route("/api/p/{id}/circuits", get(circuits))
        .route("/api/p/{id}/circuits/{name}", get(circuit))
        .route("/api/p/{id}/circuits/{name}/run", post(circuit_run))
        .route("/api/p/{id}/circuits/{name}/results", get(circuit_results))
        .route("/api/engines", get(engines))
        .route("/api/p/{id}/studies", get(studies))
        .route("/api/p/{id}/studies/{name}", get(study))
        .route("/api/p/{id}/studies/{name}/run", post(study_run))
        .route("/api/p/{id}/studies/{name}/results", get(study_results))
        .route("/api/p/{id}/studies/{name}/field", get(study_field))
        .route("/api/p/{id}/studies/{name}/material", post(study_material))
        .route("/api/p/{id}/films", get(films_list).post(film_create))
        .route("/api/p/{id}/films/{name}/render", post(film_render))
        .route("/api/p/{id}/films/{name}/frame", get(film_frame))
        .route("/api/p/{id}/films/{name}/video", get(film_video))
        .route("/api/films/jobs", get(film_jobs))
        .route("/api/films/jobs/{job}", get(film_job))
        .route("/api/films/jobs/{job}/cancel", post(film_cancel))
        .route("/api/p/{id}/pdks", get(pdks_list))
        .route("/api/p/{id}/pdks/use", post(pdk_use))
        .route("/api/p/{id}/pdks/install", post(pdk_install))
        .route("/api/p/{id}/pdks/show", post(pdk_show))
        .route("/api/p/{id}/pdks/{module}", get(pdk_info))
        .route("/api/p/{id}/pdks/{module}/thumbnails", post(pdk_thumbnails))
        .route("/api/p/{id}/pdks/{module}/cells/{cell}", get(pdk_cell))
        .route(
            "/api/p/{id}/pdks/{module}/cells/{cell}/render",
            get(pdk_render),
        )
        .route("/api/p/{id}/netlist/place", post(netlist_place));
    let mut app = api.with_state(hub.clone());
    if let Some(dir) = &hub.ui_dir {
        app = app.fallback_service(
            tower_http::services::ServeDir::new(dir).append_index_html_on_directories(true),
        );
    } else {
        app = app.fallback(|| async {
            (
                StatusCode::NOT_FOUND,
                "gamma hub: no interface folder configured (API under /api)",
            )
        });
    }
    app.layer(middleware::from_fn_with_state(hub.clone(), auth))
        .layer(
            tower_http::cors::CorsLayer::new()
                .allow_origin(tower_http::cors::Any)
                .allow_headers(tower_http::cors::Any)
                .allow_methods(tower_http::cors::Any),
        )
}

/// What an agent last asked the windows to show (`window=1`: a window that
/// shows no project asks, and will follow it).
async fn show_get(State(hub): State<Hub>, Query(q): Q) -> Json<Value> {
    Json(crate::show::current(&hub, q.contains_key("window")))
}

/// Put the project, and the view the body names, in front of the person.
async fn show_post(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(request): Json<Value>,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    if let Some(v) = request["view"].as_str()
        && !crate::show::VIEWS.iter().any(|(n, _)| *n == v)
    {
        let known: Vec<&str> = crate::show::VIEWS.iter().map(|(n, _)| *n).collect();
        return Err(bad(format!(
            "unknown view {v}; one of {}",
            known.join(", ")
        )));
    }
    let actor = actor(&headers);
    blocking(move || Ok(Json(crate::show::show(&hub, &ps, &actor, request)))).await
}

/// The project's terminals, whether this hub runs any, and the agent
/// harnesses installed here with the command that starts each.
async fn terminals(State(hub): State<Hub>, Path(id): Path<String>) -> R<Json<Value>> {
    proj(&hub, &id)?;
    let why = crate::terminal::unavailable(&hub);
    let h = hub.clone();
    let harnesses = blocking(move || Ok(crate::terminal::harnesses(&h))).await?;
    Ok(Json(json!({
        "available": why.is_none(),
        "reason": why,
        "terminals": hub.terminals.list(&id),
        "harnesses": harnesses,
    })))
}

/// The agent harnesses and apps gamma connects on this computer, whether
/// each is installed and has gamma's tools, and the entry any other MCP
/// client adds to its servers.
async fn connect_list(State(hub): State<Hub>) -> R<Json<Value>> {
    let why = crate::connect::unavailable(&hub);
    blocking(move || {
        let at = crate::connect::Places::of_this_user()?;
        Ok(Json(json!({
            "available": why.is_none(),
            "reason": why,
            "targets": if why.is_none() { crate::connect::list(&hub.worker, &at) } else { vec![] },
            "entry": serde_json::to_string_pretty(&crate::connect::entry(&hub.worker))?,
        })))
    })
    .await
}

async fn connect_change(hub: Hub, harness: String, remove: bool) -> R<Json<Value>> {
    if let Some(why) = crate::connect::unavailable(&hub) {
        return Err(ApiError(StatusCode::FORBIDDEN, why.into()));
    }
    blocking(move || {
        let at = crate::connect::Places::of_this_user()?;
        let said = crate::connect::connect(&harness, &hub.worker, &at, remove)?
            .ok_or_else(|| anyhow::anyhow!("gamma has no way to connect {harness} by name"))?;
        Ok(Json(json!({
            "message": said,
            "targets": crate::connect::list(&hub.worker, &at),
        })))
    })
    .await
}

async fn connect_add(State(hub): State<Hub>, Path(harness): Path<String>) -> R<Json<Value>> {
    connect_change(hub, harness, false).await
}

async fn connect_remove(State(hub): State<Hub>, Path(harness): Path<String>) -> R<Json<Value>> {
    connect_change(hub, harness, true).await
}

#[derive(Deserialize)]
struct TerminalReq {
    #[serde(default)]
    cols: Option<u16>,
    #[serde(default)]
    rows: Option<u16>,
    /// A command to type into the new terminal.
    #[serde(default)]
    run: Option<String>,
}

async fn terminal_open(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    Json(r): Json<TerminalReq>,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    if let Some(why) = crate::terminal::unavailable(&hub) {
        return Err(ApiError(StatusCode::FORBIDDEN, why.into()));
    }
    let root = ps.root();
    blocking(move || {
        let t = hub.terminals.open(
            &hub,
            &id,
            &root,
            r.cols.unwrap_or(100),
            r.rows.unwrap_or(30),
            r.run.as_deref(),
        )?;
        Ok(Json(json!({"id": t.id, "title": t.title})))
    })
    .await
}

async fn terminal_close(
    State(hub): State<Hub>,
    Path((id, tid)): Path<(String, String)>,
) -> R<Json<Value>> {
    blocking(move || {
        hub.terminals.close(&id, &tid)?;
        Ok(Json(json!({"closed": tid})))
    })
    .await
}

/// A terminal's stream: what it prints as binary messages (first what it
/// printed last), `{"exited": true}` when its shell has ended; what is typed
/// comes as binary messages and a new size as `{"resize": [cols, rows]}`.
async fn terminal_ws(
    State(hub): State<Hub>,
    Path((id, tid)): Path<(String, String)>,
    ws: WebSocketUpgrade,
) -> R<Response> {
    if let Some(why) = crate::terminal::unavailable(&hub) {
        return Err(ApiError(StatusCode::FORBIDDEN, why.into()));
    }
    let t = hub
        .terminals
        .get(&id, &tid)
        .map_err(|e| ApiError(StatusCode::NOT_FOUND, format!("{e:#}")))?;
    Ok(ws.on_upgrade(move |sock| terminal_loop(sock, t)))
}

async fn terminal_loop(mut sock: WebSocket, t: Arc<crate::terminal::Terminal>) {
    const ENDED: &str = r#"{"exited":true}"#;
    let (recent, mut rx) = t.attach();
    if !recent.is_empty() && sock.send(Message::Binary(recent.into())).await.is_err() {
        return;
    }
    if t.exited() && sock.send(Message::Text(ENDED.into())).await.is_err() {
        return;
    }
    loop {
        tokio::select! {
            out = rx.recv() => {
                let sent = match out {
                    Ok(b) if b.is_empty() => sock.send(Message::Text(ENDED.into())).await,
                    Ok(b) => sock.send(Message::Binary(b.to_vec().into())).await,
                    // this window fell behind: clear it and show what was printed last
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        let (recent, again) = t.attach();
                        rx = again;
                        let mut all = b"\x1bc".to_vec();
                        all.extend(recent);
                        sock.send(Message::Binary(all.into())).await
                    }
                    Err(_) => return,
                };
                if sent.is_err() { return; }
            }
            m = sock.recv() => match m {
                Some(Ok(Message::Binary(b))) => t.write(b.to_vec()),
                Some(Ok(Message::Text(s))) => {
                    if let Ok(v) = serde_json::from_str::<Value>(s.as_str())
                        && let (Some(c), Some(r)) = (v["resize"][0].as_u64(), v["resize"][1].as_u64())
                    {
                        t.resize(c.min(600) as u16, r.min(400) as u16);
                    }
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
                _ => {}
            }
        }
    }
}

fn actor(h: &HeaderMap) -> String {
    h.get("x-gamma-actor")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("person")
        .to_string()
}

fn proj(hub: &Hub, id: &str) -> R<Arc<ProjectState>> {
    Ok(hub.project(id)?)
}

async fn hub_info(State(hub): State<Hub>) -> Json<Value> {
    Json(hub.info())
}

async fn examples_list(State(hub): State<Hub>) -> R<Json<Value>> {
    blocking(move || {
        let mut rows = Vec::new();
        for name in crate::examples::names() {
            let p = gamma_core::Project::open(&crate::examples::directory(&hub, name)?)?;
            let m = &p.manifest;
            let ids = m
                .simulations
                .iter()
                .map(|s| s.solver.as_str())
                .chain(m.circuits.iter().map(|_| "quantum"))
                .chain(m.studies.iter().map(|s| s.engine.as_str()))
                .collect::<std::collections::BTreeSet<_>>();
            let mut engines = Vec::new();
            for id in ids {
                let s = gamma_sim::solvers::get(id)
                    .ok_or_else(|| anyhow::anyhow!("unknown example solver {id}"))?;
                let installed = if !s.external {
                    s.available
                } else if id == "quantum" {
                    quantum_engine(&hub, Some(&p)).is_some()
                } else {
                    study_engine(&hub, Some(&p), gamma_studies::Kind::parse(id)?).is_some()
                };
                engines.push(json!({"id": id, "engine": s.engine, "installed": installed}));
            }
            rows.push(
                json!({"name":name, "title":m.project.name, "description":m.project.description,
                "engines":engines, "picture":format!("/api/examples/{name}/preview.png")}),
            );
        }
        Ok(Json(json!(rows)))
    })
    .await
}

async fn example_preview(State(hub): State<Hub>, Path(name): Path<String>) -> R<Response> {
    let path = crate::examples::directory(&hub, &name)?.join("preview.png");
    Ok(png(tokio::fs::read(path)
        .await
        .map_err(anyhow::Error::from)?))
}

async fn example_open(
    State(hub): State<Hub>,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> R<Json<Value>> {
    let actor = actor(&headers);
    blocking(move || Ok(Json(crate::examples::open(&hub, &name, &actor)?.info()))).await
}

#[derive(Deserialize)]
struct OpenReq {
    path: String,
}

async fn open(State(hub): State<Hub>, Json(r): Json<OpenReq>) -> R<Json<Value>> {
    let h = hub.clone();
    let ps = blocking(move || {
        let p = std::path::Path::new(&r.path);
        let root = gamma_core::Project::discover(p)?.root;
        Ok(root)
    })
    .await?;
    let ps = hub.open(&ps)?;
    let _ = h;
    Ok(Json(ps.info()))
}

// --- project files (.gm) -------------------------------------------------------

#[derive(Deserialize)]
struct ImportReq {
    /// A .gm file on this machine.
    path: String,
    /// The new project folder (default: a free folder named after the project
    /// in the projects folder, or in `parent`).
    #[serde(default)]
    to: Option<String>,
    #[serde(default)]
    parent: Option<String>,
}

/// Import a .gm file into a new folder and open the project.
fn import_into(
    hub: &Hub,
    file: &std::path::Path,
    to: Option<String>,
    parent: Option<String>,
) -> anyhow::Result<std::path::PathBuf> {
    let m = crate::archive::inspect(file)?;
    let dest = match to {
        Some(t) => std::path::PathBuf::from(t),
        None => {
            let parent = parent
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| hub.config.lock().unwrap().projects_dir());
            crate::archive::free_folder(&parent, &m.name)
        }
    };
    crate::archive::import(file, &dest)?;
    Ok(dest)
}

async fn import_file(State(hub): State<Hub>, Json(r): Json<ImportReq>) -> R<Json<Value>> {
    let h = hub.clone();
    let root =
        blocking(move || import_into(&h, std::path::Path::new(&r.path), r.to, r.parent)).await?;
    let ps = hub.open(&root)?;
    ps.log.push(
        "person",
        "project.imported",
        json!({"root": root, "file": std::path::Path::new(&root).file_name()}),
    );
    Ok(Json(ps.info()))
}

/// Import a .gm file sent in the request body (from a browser on any device).
async fn import_upload(
    State(hub): State<Hub>,
    Query(q): Q,
    body: axum::body::Body,
) -> R<Json<Value>> {
    use futures::StreamExt;
    use std::io::Write;
    let name = q
        .get("name")
        .map(|n| {
            std::path::Path::new(n)
                .file_name()
                .map(|f| f.to_string_lossy().to_string())
                .unwrap_or_default()
        })
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| format!("upload.{}", crate::archive::EXT));
    let dir = tempfile::tempdir().map_err(|e| bad(e.to_string()))?;
    let path = dir.path().join(&name);
    {
        let mut f = std::fs::File::create(&path).map_err(|e| bad(e.to_string()))?;
        let mut stream = body.into_data_stream();
        let mut total = 0u64;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| bad(format!("receiving the file: {e}")))?;
            total += chunk.len() as u64;
            if total > 64 << 30 {
                return Err(bad("the file is larger than 64 GiB"));
            }
            f.write_all(&chunk).map_err(|e| bad(e.to_string()))?;
        }
    }
    let h = hub.clone();
    let p2 = path.clone();
    let parent = q.get("parent").cloned();
    let root = blocking(move || import_into(&h, &p2, None, parent)).await?;
    drop(dir);
    let ps = hub.open(&root)?;
    ps.log.push(
        "person",
        "project.imported",
        json!({"root": root, "file": name}),
    );
    Ok(Json(ps.info()))
}

async fn import_inspect(Query(q): Q) -> R<Json<Value>> {
    let path = q
        .get("path")
        .cloned()
        .ok_or_else(|| bad("path is required"))?;
    let m = blocking(move || crate::archive::inspect(std::path::Path::new(&path))).await?;
    Ok(Json(json!(m)))
}

async fn export_sizes(State(hub): State<Hub>, Path(id): Path<String>) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let root = ps.root();
    let mut v = blocking(move || crate::archive::sizes(&root)).await?;
    v["default_path"] = json!(default_export_path(&ps));
    Ok(Json(v))
}

/// Where an export goes when no path is given: the Downloads folder.
fn default_export_path(ps: &ProjectState) -> std::path::PathBuf {
    let root = ps.root();
    let dir = dirs::download_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(std::env::temp_dir);
    let base = root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "project".into());
    let mut p = dir.join(format!("{base}.{}", crate::archive::EXT));
    let mut i = 2;
    while p.exists() {
        p = dir.join(format!("{base}-{i}.{}", crate::archive::EXT));
        i += 1;
    }
    p
}

#[derive(Deserialize)]
struct ProjectExportReq {
    #[serde(default)]
    path: Option<String>,
    #[serde(flatten)]
    options: crate::archive::Options,
}

async fn export_file(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(r): Json<ProjectExportReq>,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let out = r
        .path
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| default_export_path(&ps));
    let root = ps.root();
    let v = blocking(move || crate::archive::export(&root, &out, r.options)).await?;
    ps.log.push(&actor(&headers), "project.exported", v.clone());
    Ok(Json(v))
}

fn flag(q: &HashMap<String, String>, k: &str, default: bool) -> bool {
    q.get(k)
        .map(|v| matches!(v.as_str(), "1" | "true" | "yes"))
        .unwrap_or(default)
}

/// The project as a .gm file, downloaded (a browser on another device).
async fn export_download(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    Query(q): Q,
) -> R<Response> {
    let ps = proj(&hub, &id)?;
    let opts = crate::archive::Options {
        build: flag(&q, "build", true),
        results: flag(&q, "results", false),
        history: flag(&q, "history", true),
    };
    let root = ps.root();
    let name = root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "project".into());
    let (dir, path) = blocking(move || {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join(format!("{name}.{}", crate::archive::EXT));
        crate::archive::export(&root, &path, opts)?;
        Ok((dir, path))
    })
    .await?;
    let file = tokio::fs::File::open(&path)
        .await
        .map_err(|e| bad(e.to_string()))?;
    let len = file.metadata().await.map_err(|e| bad(e.to_string()))?.len();
    // the temporary folder goes when the download has been sent
    let stream = futures::stream::unfold((file, dir), |(mut f, dir)| async move {
        use tokio::io::AsyncReadExt;
        let mut buf = vec![0u8; 1 << 16];
        match f.read(&mut buf).await {
            Ok(0) => None,
            Ok(n) => {
                buf.truncate(n);
                Some((Ok::<_, std::io::Error>(Bytes::from(buf)), (f, dir)))
            }
            Err(e) => Some((Err(e), (f, dir))),
        }
    });
    let fname = path.file_name().unwrap().to_string_lossy().to_string();
    let mut resp = Response::new(axum::body::Body::from_stream(stream));
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        "application/vnd.gamma.project+zip".parse().unwrap(),
    );
    h.insert(header::CONTENT_LENGTH, len.into());
    h.insert(
        header::CONTENT_DISPOSITION,
        format!("attachment; filename=\"{}\"", fname.replace('"', ""))
            .parse()
            .map_err(|_| bad("file name"))?,
    );
    Ok(resp)
}

#[derive(Deserialize)]
struct InitReq {
    /// The new project's folder (default: a free folder named after the
    /// project in the projects folder).
    #[serde(default)]
    path: Option<String>,
    name: Option<String>,
    /// Start from a plain GDS file (any design tool), with an optional stack and ports file.
    gds: Option<String>,
    stack: Option<String>,
    ports: Option<String>,
}

async fn init(State(hub): State<Hub>, Json(r): Json<InitReq>) -> R<Json<Value>> {
    let root = match (&r.path, &r.name) {
        (Some(p), _) if !p.trim().is_empty() => std::path::PathBuf::from(p),
        (_, Some(n)) if !n.trim().is_empty() => {
            crate::archive::free_folder(&hub.config.lock().unwrap().projects_dir(), n)
        }
        _ => return Err(bad("a new project needs a name or a folder")),
    };
    let root2 = root.clone();
    blocking(move || match &r.gds {
        Some(g) => {
            std::fs::create_dir_all(&root2)?;
            crate::projects::init_from_gds(
                &root2,
                r.name.as_deref(),
                std::path::Path::new(g),
                r.stack.as_deref().map(std::path::Path::new),
                r.ports.as_deref().map(std::path::Path::new),
            )
        }
        None => crate::projects::init_project(&root2, r.name.as_deref()),
    })
    .await?;
    let ps = hub.open(&root)?;
    Ok(Json(ps.info()))
}

async fn jobs(State(hub): State<Hub>) -> Json<Value> {
    Json(json!(hub.jobs.list()))
}

async fn job(State(hub): State<Hub>, Path(id): Path<String>) -> R<Json<Value>> {
    Ok(Json(json!(hub.jobs.get(&id).ok_or_else(|| ApiError(
        StatusCode::NOT_FOUND,
        "no such job".into()
    ))?)))
}

async fn job_cancel(State(hub): State<Hub>, Path(id): Path<String>) -> R<Json<Value>> {
    Ok(Json(json!(hub.jobs.cancel(&id)?)))
}

async fn job_slice(State(hub): State<Hub>, Path(id): Path<String>) -> R<Json<Value>> {
    Ok(Json(hub.jobs.last_slice(&id).unwrap_or(Value::Null)))
}

async fn remotes(State(hub): State<Hub>) -> Json<Value> {
    Json(json!(hub.remotes(None)))
}

async fn remote_add(
    State(hub): State<Hub>,
    Json(r): Json<gamma_core::project::RemoteCfg>,
) -> R<Json<Value>> {
    if r.name.is_empty() || r.ssh.is_empty() {
        return Err(bad("a remote needs a name and an ssh target"));
    }
    let mut c = hub.config.lock().unwrap();
    c.remotes.retain(|x| x.name != r.name);
    c.remotes.push(r.clone());
    c.save()?;
    Ok(Json(json!(r)))
}

async fn remote_remove(State(hub): State<Hub>, Path(name): Path<String>) -> R<Json<Value>> {
    let mut c = hub.config.lock().unwrap();
    c.remotes.retain(|x| x.name != name);
    c.save()?;
    Ok(Json(json!({"removed": name})))
}

async fn remote_test(State(hub): State<Hub>, Path(name): Path<String>) -> R<Json<Value>> {
    let r = hub.remote(&name, None)?;
    Ok(Json(crate::remote::test(&r).await?))
}

#[derive(Deserialize)]
struct InstallReq {
    binary: String,
}

async fn remote_install(
    State(hub): State<Hub>,
    Path(name): Path<String>,
    Json(b): Json<InstallReq>,
) -> R<Json<Value>> {
    let r = hub.remote(&name, None)?;
    Ok(Json(
        crate::remote::install(&r, std::path::Path::new(&b.binary)).await?,
    ))
}

async fn config_get(State(hub): State<Hub>) -> Json<Value> {
    Json(json!(*hub.config.lock().unwrap()))
}

async fn config_put(
    State(hub): State<Hub>,
    Json(c): Json<crate::config::UserConfig>,
) -> R<Json<Value>> {
    c.save()?;
    *hub.config.lock().unwrap() = c.clone();
    Ok(Json(json!(c)))
}

async fn project_info(State(hub): State<Hub>, Path(id): Path<String>) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let mut v = ps.info();
    v["agent"] = hub.agents.status(&ps);
    v["checkpoints"] = json!(crate::git::list(&ps.root()).unwrap_or_default().len());
    Ok(Json(v))
}

async fn files(State(hub): State<Hub>, Path(id): Path<String>) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let root = ps.root();
    Ok(Json(json!(blocking(move || Ok(file_tree(&root))).await?)))
}

async fn file_get(State(hub): State<Hub>, Path(id): Path<String>, Query(q): Q) -> R<Response> {
    let ps = proj(&hub, &id)?;
    let p = ps.safe_path(q.get("path").ok_or_else(|| bad("path required"))?)?;
    let data = tokio::fs::read(&p)
        .await
        .map_err(|e| ApiError(StatusCode::NOT_FOUND, format!("{}: {e}", p.display())))?;
    if data.len() > 8 << 20 {
        return Err(bad("file larger than 8 MB"));
    }
    Ok(([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], data).into_response())
}

/// A project file as itself (pictures and documents a page shows): its type from
/// the name, sandboxed so that an SVG or HTML file runs nothing.
async fn file_raw(State(hub): State<Hub>, Path(id): Path<String>, Query(q): Q) -> R<Response> {
    let ps = proj(&hub, &id)?;
    let p = ps.safe_path(q.get("path").ok_or_else(|| bad("path required"))?)?;
    // and not through a link to somewhere else
    let inside = tokio::fs::canonicalize(&p)
        .await
        .ok()
        .zip(tokio::fs::canonicalize(ps.root()).await.ok());
    if !inside.is_some_and(|(f, r)| f.starts_with(r)) {
        return Err(ApiError(
            StatusCode::NOT_FOUND,
            "no such file in the project".into(),
        ));
    }
    let meta = tokio::fs::metadata(&p)
        .await
        .map_err(|e| ApiError(StatusCode::NOT_FOUND, format!("{}: {e}", p.display())))?;
    if meta.len() > 64 << 20 {
        return Err(bad("file larger than 64 MB"));
    }
    let data = tokio::fs::read(&p)
        .await
        .map_err(|e| ApiError(StatusCode::NOT_FOUND, format!("{}: {e}", p.display())))?;
    let ext = p
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mut resp = data.into_response();
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, raw_type(&ext).parse().unwrap());
    h.insert("x-content-type-options", "nosniff".parse().unwrap());
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        "default-src 'none'; img-src data:; style-src 'unsafe-inline'; sandbox"
            .parse()
            .unwrap(),
    );
    h.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    Ok(resp)
}

fn raw_type(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "mp4" => "video/mp4",
        "json" => "application/json",
        "md" | "txt" | "py" | "toml" | "csv" | "log" | "tex" | "rs" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

async fn file_put(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(q): Q,
    body: Bytes,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let rel = q.get("path").ok_or_else(|| bad("path required"))?.clone();
    let p = ps.safe_path(&rel)?;
    // The project file is read back at once: whoever wrote it (an agent, most
    // often) builds or simulates next, before the watcher has seen the change.
    // One that would not be a project is refused and nothing is written.
    let manifest = p == ps.root().join(gamma_core::project::MANIFEST);
    if manifest {
        let text = std::str::from_utf8(&body).map_err(|_| bad("gamma.toml is text"))?;
        toml::from_str::<gamma_core::project::Manifest>(text)
            .map_err(anyhow::Error::from)
            .and_then(|m| m.validate())
            .map_err(|e| {
                bad(format!(
                    "gamma.toml was not written, it would not be a project: {e:#}"
                ))
            })?;
    }
    gamma_core::fsutil::atomic_write(&p, &body)?;
    ps.log.push(
        &actor(&headers),
        "file.written",
        json!({"path": rel, "bytes": body.len()}),
    );
    if manifest {
        ps.reload_manifest()?;
        ps.log.push("hub", "project.changed", json!({}));
    } else {
        ps.invalidate_all();
    }
    Ok(Json(json!({"written": rel})))
}

#[derive(Deserialize)]
struct BuildReq {
    #[serde(default = "all")]
    target: String,
}
fn all() -> String {
    "all".into()
}

async fn build(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(b): Json<BuildReq>,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let out = ps.build(&b.target, &actor(&headers)).await?;
    Ok(Json(json!(out)))
}

#[derive(Deserialize)]
struct OnReq {
    on: bool,
}

async fn autobuild(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    Json(b): Json<OnReq>,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    if b.on {
        // turning automatic builds on trusts an imported project's scripts
        crate::archive::trust(&ps.root())?;
    }
    ps.autobuild
        .store(b.on, std::sync::atomic::Ordering::Relaxed);
    Ok(Json(json!({"autobuild": b.on})))
}

fn layer_key(q: &HashMap<String, String>) -> R<(u16, u16)> {
    let s = q
        .get("layer")
        .ok_or_else(|| bad("layer required (e.g. 1/0)"))?;
    let (a, b) = s.split_once('/').unwrap_or((s, "0"));
    Ok((
        a.parse().map_err(|_| bad("bad layer"))?,
        b.parse().map_err(|_| bad("bad layer"))?,
    ))
}

async fn layout(State(hub): State<Hub>, Path(id): Path<String>) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    blocking(move || {
        let l = ps.layout()?;
        let stack = ps.stack();
        Ok(Json(match l {
            Some(l) => json!({"layout": l.summary(stack.as_deref()), "stack": stack.as_deref()}),
            None => json!({"layout": null, "stack": stack.as_deref()}),
        }))
    })
    .await
}

async fn layout_mesh(State(hub): State<Hub>, Path(id): Path<String>, Query(q): Q) -> R<Response> {
    let ps = proj(&hub, &id)?;
    let key = layer_key(&q)?;
    let data = blocking(move || {
        ps.layout()?
            .and_then(|l| l.layer_mesh_bytes(key))
            .ok_or_else(|| anyhow::anyhow!("no layer {}/{}", key.0, key.1))
    })
    .await?;
    Ok(bin(data))
}

async fn layout_outline(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    Query(q): Q,
) -> R<Response> {
    let ps = proj(&hub, &id)?;
    let key = layer_key(&q)?;
    let data = blocking(move || {
        ps.layout()?
            .and_then(|l| l.layer_outline_bytes(key))
            .ok_or_else(|| anyhow::anyhow!("no layer {}/{}", key.0, key.1))
    })
    .await?;
    Ok(bin(data))
}

async fn layout_mesh3d(State(hub): State<Hub>, Path(id): Path<String>, Query(q): Q) -> R<Response> {
    let ps = proj(&hub, &id)?;
    let key = layer_key(&q)?;
    let data = blocking(move || {
        let l = ps.layout()?.ok_or_else(|| anyhow::anyhow!("no layout"))?;
        let stack = ps
            .stack()
            .ok_or_else(|| anyhow::anyhow!("no layer stack"))?;
        let sl = stack
            .layer_for(key.0, key.1)
            .ok_or_else(|| anyhow::anyhow!("layer {}/{} is not in the stack", key.0, key.1))?;
        let ld = l.layer(key).ok_or_else(|| anyhow::anyhow!("no layer"))?;
        let mut m = gamma_core::geom::Mesh::default();
        for p in &ld.polygons {
            m.extrude(p, sl.zmin, sl.zmax());
        }
        let mut out = Vec::with_capacity(8 + m.positions.len() * 8 + m.indices.len() * 4);
        out.extend(((m.positions.len() / 3) as u32).to_le_bytes());
        out.extend((m.indices.len() as u32).to_le_bytes());
        for v in &m.positions {
            out.extend(v.to_le_bytes());
        }
        for v in &m.normals {
            out.extend(v.to_le_bytes());
        }
        for v in &m.indices {
            out.extend(v.to_le_bytes());
        }
        Ok(out)
    })
    .await?;
    Ok(bin(data))
}

async fn layout_pick(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    Query(q): Q,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let x: f64 = q
        .get("x")
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| bad("x required"))?;
    let y: f64 = q
        .get("y")
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| bad("y required"))?;
    let tol: f64 = q.get("tol").and_then(|v| v.parse().ok()).unwrap_or(0.05);
    blocking(move || {
        let l = ps.layout()?.ok_or_else(|| anyhow::anyhow!("no layout"))?;
        Ok(Json(json!(l.pick([x, y], tol, ps.stack().as_deref()))))
    })
    .await
}

async fn layout_gap(State(hub): State<Hub>, Path(id): Path<String>, Query(q): Q) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let a = q
        .get("a")
        .and_then(|s| ObjRef::parse(s))
        .ok_or_else(|| bad("a=poly:L/D#i required"))?;
    let b = q
        .get("b")
        .and_then(|s| ObjRef::parse(s))
        .ok_or_else(|| bad("b=poly:L/D#i required"))?;
    blocking(move || {
        let l = ps.layout()?.ok_or_else(|| anyhow::anyhow!("no layout"))?;
        let k = |r: &ObjRef| match r {
            ObjRef::Poly {
                layer,
                datatype,
                index,
            } => Ok(((*layer, *datatype), *index)),
            _ => Err(anyhow::anyhow!("gap needs two polygon references")),
        };
        let (d, p, q) = l
            .gap(k(&a)?, k(&b)?)
            .ok_or_else(|| anyhow::anyhow!("no such polygon"))?;
        Ok(Json(json!({"distance_um": d, "from": p, "to": q})))
    })
    .await
}

async fn layout_query(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    Query(q): Q,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let key = layer_key(&q)?;
    let f = |k: &str| q.get(k).and_then(|v| v.parse::<f64>().ok());
    let b = gamma_core::geom::BBox {
        min: [f("x0").unwrap_or(f64::MIN), f("y0").unwrap_or(f64::MIN)],
        max: [f("x1").unwrap_or(f64::MAX), f("y1").unwrap_or(f64::MAX)],
    };
    let limit: usize = q.get("limit").and_then(|v| v.parse().ok()).unwrap_or(200);
    blocking(move || {
        let l = ps.layout()?.ok_or_else(|| anyhow::anyhow!("no layout"))?;
        let ld = l.layer(key).ok_or_else(|| anyhow::anyhow!("no layer {}/{}", key.0, key.1))?;
        let idx = l.query(key, &b);
        let polys: Vec<Value> = idx
            .iter()
            .take(limit)
            .map(|&i| json!({"reference": format!("poly:{}/{}#{}", key.0, key.1, i), "cell": ld.owners.get(i), "bbox": ld.bboxes[i], "vertices": ld.polygons[i].len(), "area_um2": gamma_core::geom::signed_area(&ld.polygons[i]).abs()}))
            .collect();
        Ok(Json(json!({"count": idx.len(), "polygons": polys})))
    })
    .await
}

async fn stack_get(State(hub): State<Hub>, Path(id): Path<String>) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    Ok(Json(json!(ps.stack().as_deref())))
}

async fn stack_put(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(s): Json<gamma_core::Stack>,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let _guard = ps.build_lock.lock().await;
    let p = ps.snapshot();
    let path = p
        .manifest
        .layout
        .as_ref()
        .map(|l| p.path(&l.stack))
        .unwrap_or_else(|| p.root.join("stack.toml"));
    gamma_core::fsutil::atomic_write(&path, s.to_toml().as_bytes())?;
    ps.invalidate_stack();
    ps.log.push(&actor(&headers), "stack.changed", json!({}));
    Ok(Json(json!(s)))
}

async fn sims(State(hub): State<Hub>, Path(id): Path<String>) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let p = ps.snapshot();
    let v: Vec<Value> = p
        .manifest
        .simulations
        .iter()
        .map(|s| json!({"name": s.name, "solver": if s.solver.is_empty() { "fdtd" } else { s.solver.as_str() }, "spec": s.spec, "generator": s.generator, "device": s.device, "description": s.description, "built": p.path(&s.spec).is_file(), "preview": s.preview.is_some()}))
        .collect();
    Ok(Json(json!(v)))
}

fn preview(q: &HashMap<String, String>) -> bool {
    q.get("preview")
        .map(|v| v == "1" || v == "true")
        .unwrap_or(false)
}

async fn sim_setup(
    State(hub): State<Hub>,
    Path((id, name)): Path<(String, String)>,
    Query(q): Q,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let pv = preview(&q);
    let devices = hub.devices();
    let mut remotes: Vec<Value> = hub
        .remotes(Some(&ps))
        .iter()
        .map(|r| json!({"name": r.name, "ssh": r.ssh}))
        .collect();
    let h2 = hub.clone();
    let mut s = blocking(move || {
        let sim = ps.sim(&name, pv)?;
        let mut v = serde_json::to_value(gamma_sim::setup::summarize(&name, &sim, &devices)?)?;
        // remote estimates from the throughput measured on each host's GPUs
        let tp = h2.throughput.lock().unwrap().clone();
        let cells = v["grid"]["cells"].as_f64().unwrap_or(0.0);
        let steps = v["grid"]["steps"].as_f64().unwrap_or(0.0);
        if let Some(est) = v["estimates"].as_array_mut() {
            for (k, t) in tp.iter().filter(|(k, _)| k.starts_with("remote:")) {
                est.push(
                    json!({"device": k, "name": k, "seconds": cells * steps / t, "fits": null}),
                );
            }
        }
        Ok(v)
    })
    .await?;
    s["remotes"] = json!(std::mem::take(&mut remotes));
    Ok(Json(s))
}

async fn sim_slice(
    State(hub): State<Hub>,
    Path((id, name)): Path<(String, String)>,
    Query(q): Q,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let pv = preview(&q);
    let axis: usize = q.get("axis").and_then(|v| v.parse().ok()).unwrap_or(2);
    let coord: Option<f64> = q.get("coord").and_then(|v| v.parse().ok());
    let max: usize = q.get("max").and_then(|v| v.parse().ok()).unwrap_or(1600);
    blocking(move || {
        let sim = ps.sim(&name, pv)?;
        let c = coord.unwrap_or_else(|| {
            let d = gamma_sim::runner::SliceRequest::default_for(&sim);
            if d.axis == axis {
                d.coord
            } else {
                0.5 * (sim.region.min[axis] + sim.region.max[axis])
            }
        });
        let s = gamma_sim::setup::eps_slice(&sim, axis.min(2), c, max)?;
        let mut v = serde_json::to_value(&s)?;
        // pack the samples as base64 f32 to keep the response small
        use base64::Engine;
        let mut b = Vec::with_capacity(s.eps.len() * 4);
        for x in &s.eps {
            b.extend(x.to_le_bytes());
        }
        v["eps"] = json!(base64::engine::general_purpose::STANDARD.encode(b));
        let mut m = Vec::with_capacity(s.medium.len() * 2);
        for x in &s.medium {
            m.extend(x.to_le_bytes());
        }
        v["medium"] = json!(base64::engine::general_purpose::STANDARD.encode(m));
        Ok(Json(v))
    })
    .await
}

async fn sim_mode(
    State(hub): State<Hub>,
    Path((id, name)): Path<(String, String)>,
    Query(q): Q,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let obj = q
        .get("object")
        .cloned()
        .ok_or_else(|| bad("object=<mode source or monitor name> required"))?;
    let index: usize = q.get("mode").and_then(|v| v.parse().ok()).unwrap_or(0);
    let pv = preview(&q);
    blocking(move || {
        let sim = ps.sim(&name, pv)?;
        let m = gamma_sim::setup::mode_profile(&sim, &obj, index)?;
        let mut v = serde_json::to_value(&m)?;
        use base64::Engine;
        let mut b = Vec::with_capacity(m.intensity.len() * 4);
        for x in &m.intensity {
            b.extend(x.to_le_bytes());
        }
        v["intensity"] = json!(base64::engine::general_purpose::STANDARD.encode(b));
        Ok(Json(v))
    })
    .await
}

#[derive(Deserialize)]
struct RunReq {
    #[serde(default)]
    device: Option<String>,
    #[serde(default)]
    host: Option<String>,
    #[serde(default)]
    preview: bool,
    #[serde(default)]
    slice: Option<String>,
}

async fn sim_run(
    State(hub): State<Hub>,
    Path((id, name)): Path<(String, String)>,
    headers: HeaderMap,
    Json(r): Json<RunReq>,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let cfg = ps.snapshot().sim(&name)?.clone();
    let mut device = r
        .device
        .or(cfg.device.clone())
        .unwrap_or_else(|| "cpu".into());
    let mut host = r.host.clone();
    // `remote:<host>/<device>` in the manifest or request
    if let Some(rest) = device.strip_prefix("remote:") {
        let (h, d) = rest.split_once('/').unwrap_or((rest, "cuda:0"));
        host = Some(h.to_string());
        device = d.to_string();
    }
    let host = match host {
        Some(h) => Some(hub.remote(&h, Some(&ps))?),
        None => {
            gamma_sim::devices::Device::parse(&device)?;
            None
        }
    };
    let job = hub.jobs.submit(
        ps.clone(),
        RunRequest {
            sim: name,
            device,
            host,
            preview: r.preview,
            actor: actor(&headers),
            slice: r.slice,
        },
        hub.worker.clone(),
    )?;
    // record measured throughput when it finishes
    let h2 = hub.clone();
    let jid = job.id.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            let Some(j) = h2.jobs.get(&jid) else { break };
            match j.status {
                crate::jobs::Status::Done => {
                    if let Some(p) = &j.progress {
                        if let Some(r) = p["mcells_per_s"].as_f64() {
                            let key = match &j.host {
                                Some(h) => format!("remote:{h}/{}", j.device),
                                None => h2
                                    .devices
                                    .iter()
                                    .find(|d| d.id == j.device)
                                    .map(|d| d.throughput_key())
                                    .unwrap_or(j.device.clone()),
                            };
                            h2.record_throughput(&key, r * 1e6);
                        }
                    }
                    break;
                }
                crate::jobs::Status::Failed | crate::jobs::Status::Cancelled => break,
                _ => {}
            }
        }
    });
    Ok(Json(json!(job)))
}

async fn runs(State(hub): State<Hub>, Path(id): Path<String>, Query(q): Q) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let sim = q.get("sim").cloned();
    Ok(Json(json!(
        blocking(move || Ok(ps.runs(sim.as_deref()))).await?
    )))
}

async fn run_view(
    State(hub): State<Hub>,
    Path((id, sim, run, what)): Path<(String, String, String, String)>,
    Query(q): Q,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    blocking(move || {
        use gamma_sim::results as r;
        let spec = ps.run_spec(&sim, &run)?;
        let path = ps.run_dir(&sim, &run)?.join("results.json");
        let l = r::Loaded::read(&path, &spec)?;
        let mon = || {
            q.get("monitor")
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("monitor required"))
        };
        let fi: usize = q.get("f").and_then(|v| v.parse().ok()).unwrap_or(0);
        Ok(Json(match what.as_str() {
            "overview" => json!(r::overview(&l)?),
            "spectrum" => json!(r::spectrum(&l, &mon()?)?),
            "sparams" => json!(r::sparams(&l)?),
            "field" => {
                let f = r::field_map(
                    &l,
                    &mon()?,
                    q.get("q").map(|s| s.as_str()).unwrap_or("|E|2"),
                    fi,
                )?;
                let mut v = serde_json::to_value(&f)?;
                use base64::Engine;
                let mut b = Vec::with_capacity(f.data.len() * 4);
                for x in &f.data {
                    b.extend(x.to_le_bytes());
                }
                v["data"] = json!(base64::engine::general_purpose::STANDARD.encode(b));
                v
            }
            "time" => json!(r::time_series(&l, &mon()?)?),
            "decay" => json!(r::energy_decay(&l)),
            "farfield" => json!(r::far_field(&l, &mon()?, fi)?),
            other => anyhow::bail!("unknown result view '{other}'"),
        }))
    })
    .await
}

#[derive(Deserialize)]
struct ExportReq {
    #[serde(default = "touchstone")]
    format: String,
}
fn touchstone() -> String {
    "touchstone".into()
}

async fn run_export(
    State(hub): State<Hub>,
    Path((id, sim, run)): Path<(String, String, String)>,
    headers: HeaderMap,
    Json(r): Json<ExportReq>,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let a = actor(&headers);
    let ps2 = ps.clone();
    let (path, text) =
        blocking(move || crate::projects::export_sparams(&ps2, &sim, &run, &r.format)).await?;
    let rel = path
        .strip_prefix(ps.root())
        .unwrap_or(&path)
        .to_string_lossy()
        .to_string();
    ps.log.push(&a, "results.exported", json!({"path": rel}));
    Ok(Json(json!({"path": rel, "text": text})))
}

async fn check(State(hub): State<Hub>, Path(id): Path<String>) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    blocking(move || {
        let p = ps.snapshot();
        let layout = ps.layout().ok().flatten();
        let stack = ps.stack();
        let mut f = gamma_core::checks::project_checks(&p, layout.as_deref(), stack.as_deref());
        if let (Some(l), Some(s)) = (&layout, &stack) {
            f.extend(gamma_core::checks::drc(l, s));
        }
        for s in &p.manifest.simulations {
            if let Ok(sim) = ps.sim(&s.name, false) {
                f.extend(gamma_sim::checks::check(
                    &s.name,
                    &sim,
                    layout.as_deref(),
                    stack.as_deref(),
                ));
            }
        }
        let errors = f
            .iter()
            .filter(|x| x.severity == gamma_core::checks::Severity::Error)
            .count();
        ps.log.push(
            "hub",
            "check.done",
            json!({"findings": f.len(), "errors": errors}),
        );
        Ok(Json(json!({"findings": f, "errors": errors})))
    })
    .await
}

async fn render(State(hub): State<Hub>, Path(id): Path<String>, Query(q): Q) -> R<Response> {
    let ps = proj(&hub, &id)?;
    let view = q.get("view").cloned().unwrap_or_else(|| "layout".into());
    let h = hub.clone();
    let data = blocking(move || crate::views::render(&ps, &h.jobs, &view, &q)).await?;
    Ok(png(data))
}

async fn selection_get(State(hub): State<Hub>, Path(id): Path<String>) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    Ok(Json(
        ps.selection.lock().unwrap().clone().unwrap_or(Value::Null),
    ))
}

async fn selection_set(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(v): Json<Value>,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    *ps.selection.lock().unwrap() = if v.is_null() { None } else { Some(v.clone()) };
    ps.log.push(&actor(&headers), "selection", v.clone());
    Ok(Json(v))
}

async fn checkpoints(State(hub): State<Hub>, Path(id): Path<String>) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let root = ps.root();
    let list = blocking(move || crate::git::list(&root)).await?;
    let comments = ps.comments();
    Ok(Json(json!({"checkpoints": list, "comments": comments})))
}

#[derive(Deserialize)]
struct CkReq {
    message: Option<String>,
}

async fn checkpoint_create(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(c): Json<CkReq>,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let a = actor(&headers);
    let root = ps.root();
    let msg = c.message.unwrap_or_else(|| "Checkpoint".into());
    let a2 = a.clone();
    let ck = blocking(move || crate::git::checkpoint(&root, &msg, &a2)).await?;
    if let Some(c) = &ck {
        let _ = crate::projects::save_checkpoint_layout(&ps, c.n);
        ps.log.push(&a, "checkpoint", json!(c));
    }
    Ok(Json(json!(ck)))
}

async fn checkpoint_diff(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    Query(q): Q,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let a: u32 = q
        .get("a")
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| bad("a=<checkpoint number> required"))?;
    let b: Option<u32> = q.get("b").and_then(|v| v.parse().ok());
    blocking(move || crate::projects::diff_checkpoints(&ps, a, b))
        .await
        .map(Json)
}

async fn comments(State(hub): State<Hub>, Path(id): Path<String>) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    Ok(Json(json!(ps.comments())))
}

#[derive(Deserialize)]
struct CommentReq {
    text: String,
    object: Option<String>,
    checkpoint: Option<u32>,
}

async fn comment_add(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(c): Json<CommentReq>,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    Ok(Json(ps.add_comment(
        &actor(&headers),
        &c.text,
        c.object.as_deref(),
        c.checkpoint,
    )?))
}

async fn events(State(hub): State<Hub>, Path(id): Path<String>, Query(q): Q) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let after: u64 = q.get("after").and_then(|v| v.parse().ok()).unwrap_or(0);
    let kinds: Option<Vec<String>> = q
        .get("kinds")
        .map(|k| k.split(',').map(|s| s.to_string()).collect());
    let kr: Option<Vec<&str>> = kinds
        .as_ref()
        .map(|v| v.iter().map(|s| s.as_str()).collect());
    let limit: usize = q.get("limit").and_then(|v| v.parse().ok()).unwrap_or(500);
    let mut ev = ps.log.since(after, kr.as_deref());
    if ev.len() > limit {
        ev.drain(0..ev.len() - limit);
    }
    Ok(Json(json!(ev)))
}

async fn ws(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    Query(q): Q,
    upgrade: WebSocketUpgrade,
) -> R<Response> {
    let ps = proj(&hub, &id)?;
    let after: u64 = q
        .get("after")
        .and_then(|v| v.parse().ok())
        .unwrap_or(u64::MAX);
    Ok(upgrade.on_upgrade(move |sock| ws_loop(sock, hub, ps, after)))
}

/// Counts an open event stream for as long as it lives (see `Inner::clients`).
struct Client(Hub);

impl Client {
    fn new(hub: Hub) -> Client {
        hub.clients
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Client(hub)
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.0
            .clients
            .fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}

async fn ws_loop(mut sock: WebSocket, hub: Hub, ps: Arc<ProjectState>, after: u64) {
    let _client = Client::new(hub);
    let mut rx = ps.log.subscribe();
    let backlog = if after == u64::MAX {
        vec![]
    } else {
        ps.log.since(after, None)
    };
    let mut last = after.min(ps.log.last_seq());
    for e in backlog {
        last = e.seq;
        if sock
            .send(Message::Text(
                serde_json::to_string(&e).unwrap_or_default().into(),
            ))
            .await
            .is_err()
        {
            return;
        }
    }
    loop {
        tokio::select! {
            ev = rx.recv() => match ev {
                Ok(e) => {
                    if e.seq != 0 && e.seq <= last { continue; }
                    if e.seq != 0 { last = e.seq; }
                    if sock.send(Message::Text(serde_json::to_string(&e).unwrap_or_default().into())).await.is_err() { return; }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    // re-read the log from the last sequence number seen
                    for e in ps.log.since(last, None) {
                        last = e.seq;
                        if sock.send(Message::Text(serde_json::to_string(&e).unwrap_or_default().into())).await.is_err() { return; }
                    }
                }
                Err(_) => return,
            },
            m = sock.recv() => match m {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
                _ => {}
            }
        }
    }
}

#[allow(dead_code)]
fn _ev(_: Event) {}

async fn agent_status(State(hub): State<Hub>, Path(id): Path<String>) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    Ok(Json(
        json!({"session": hub.agents.status(&ps), "providers": crate::agent::providers(&hub.config.lock().unwrap().agent)}),
    ))
}

#[derive(Deserialize)]
struct AgentStart {
    provider: Option<String>,
}

async fn agent_start(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    Json(a): Json<AgentStart>,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let cfg = hub.config.lock().unwrap().agent.clone();
    let provider = a
        .provider
        .or(cfg.provider.clone())
        .unwrap_or_else(|| "claude".into());
    hub.agents.stop(&ps).await?;
    Ok(Json(
        hub.agents.start(ps, &provider, &hub.worker, &cfg).await?,
    ))
}

#[derive(Deserialize)]
struct AgentSend {
    text: String,
}

async fn agent_send(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    Json(a): Json<AgentSend>,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    if hub.agents.status(&ps).is_null() {
        let cfg = hub.config.lock().unwrap().agent.clone();
        hub.agents
            .start(
                ps.clone(),
                cfg.provider.as_deref().unwrap_or("claude"),
                &hub.worker,
                &cfg,
            )
            .await?;
    }
    hub.agents.send(ps, &a.text, &hub.worker).await?;
    Ok(Json(json!({"sent": true})))
}

#[derive(Deserialize)]
struct AgentAnswer {
    request: String,
    #[serde(default)]
    option: Option<String>,
}

/// The person's answer to a permission an ACP agent asked for (no option: refuse the call).
async fn agent_permission(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(a): Json<AgentAnswer>,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    hub.agents
        .answer(&ps, &a.request, a.option.as_deref(), &actor(&headers))
        .await
        .map_err(|e| bad(format!("{e:#}")))?;
    Ok(Json(json!({"answered": a.request})))
}

async fn agent_stop(State(hub): State<Hub>, Path(id): Path<String>) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    hub.agents.stop(&ps).await?;
    Ok(Json(json!({"stopped": true})))
}

/// Where an engine's program is looked for before PATH: in the project's
/// Python environment (`pip install` puts `lightsim`, `atomsim` and
/// `electronsim` there), then next to gamma.
fn engine_folders(hub: &Hub, project: Option<&gamma_core::Project>) -> Vec<std::path::PathBuf> {
    let mut v = project.map(|p| p.python_programs()).unwrap_or_default();
    v.extend(hub.worker.parent().map(|d| d.to_path_buf()));
    v
}

fn quantum_engine(
    hub: &Hub,
    project: Option<&gamma_core::Project>,
) -> Option<gamma_quantum::ExternalEngine> {
    gamma_quantum::ExternalEngine::find(&engine_folders(hub, project))
}

async fn circuits(State(hub): State<Hub>, Path(id): Path<String>) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let p = ps.snapshot();
    let engine = quantum_engine(&hub, Some(&p));
    Ok(Json(json!({
        "circuits": p.manifest.circuits,
        "engine": engine.as_ref().map(|e| e.label()),
        "engine_version": engine.as_ref().and_then(|e| e.version()),
        "engine_available": engine.is_some(),
    })))
}

fn circuit_path(ps: &ProjectState, name: &str) -> anyhow::Result<std::path::PathBuf> {
    let p = ps.snapshot();
    let c = p
        .manifest
        .circuits
        .iter()
        .find(|c| c.name == name)
        .ok_or_else(|| anyhow::anyhow!("no circuit {name} in gamma.toml"))?;
    Ok(p.path(&c.file))
}

async fn circuit(
    State(hub): State<Hub>,
    Path((id, name)): Path<(String, String)>,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let path = circuit_path(&ps, &name)?;
    Ok(Json(json!(gamma_quantum::read_circuit(&path)?)))
}

async fn circuit_run(
    State(hub): State<Hub>,
    Path((id, name)): Path<(String, String)>,
    headers: HeaderMap,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let engine = quantum_engine(&hub, Some(&ps.snapshot())).ok_or_else(|| bad("lightsim is not installed: `pip install lightsim` in the project's Python environment (0.1 or later, which has the quantum commands), or put the lightsim program on PATH or next to gamma, or name it in GAMMA_LIGHTSIM_QUANTUM"))?;
    let path = circuit_path(&ps, &name)?;
    let a = actor(&headers);
    let run = crate::jobs::run_id();
    let dir = ps
        .root()
        .join("results")
        .join("circuits")
        .join(&name)
        .join(&run);
    ps.log
        .push(&a, "circuit.started", json!({"circuit": name, "run": run}));
    let ps2 = ps.clone();
    let (n2, r2) = (name.clone(), run.clone());
    let t0 = std::time::Instant::now();
    let res = blocking(move || {
        let result = engine.run(&path, &mut |p| ps2.log.ephemeral("hub", "circuit.progress", json!({"circuit": n2, "run": r2, "progress": p})))?;
        gamma_core::fsutil::atomic_write(&dir.join("results.json"), serde_json::to_string(&result)?.as_bytes())?;
        let info = json!({"id": r2, "circuit": n2, "status": "done", "finished": crate::events::now(), "engine": engine.version(), "seconds": t0.elapsed().as_secs_f64()});
        gamma_core::fsutil::atomic_write(&dir.join("run.json"), serde_json::to_string_pretty(&info)?.as_bytes())?;
        Ok(result)
    })
    .await;
    match res {
        Ok(result) => {
            ps.log.push(
                &a,
                "circuit.done",
                json!({"circuit": name, "run": run, "status": "done"}),
            );
            Ok(Json(
                json!({"run": run, "summary": gamma_quantum::summarize(&result)}),
            ))
        }
        Err(e) => {
            ps.log.push(
                &a,
                "circuit.done",
                json!({"circuit": name, "run": run, "status": "failed", "error": e.1}),
            );
            Err(e)
        }
    }
}

async fn circuit_results(
    State(hub): State<Hub>,
    Path((id, name)): Path<(String, String)>,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let base = ps.root().join("results").join("circuits").join(&name);
    let mut runs: Vec<String> = std::fs::read_dir(&base)
        .map(|r| {
            r.flatten()
                .filter(|e| e.path().join("results.json").is_file())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default();
    runs.sort();
    let Some(last) = runs.last() else {
        return Ok(Json(json!({"runs": [], "summary": null})));
    };
    let v: Value = serde_json::from_str(
        &std::fs::read_to_string(base.join(last).join("results.json"))
            .map_err(anyhow::Error::from)?,
    )
    .map_err(anyhow::Error::from)?;
    Ok(Json(
        json!({"runs": runs, "run": last, "summary": gamma_quantum::summarize(&v)}),
    ))
}

fn study_engine(
    hub: &Hub,
    project: Option<&gamma_core::Project>,
    kind: gamma_studies::Kind,
) -> Option<gamma_studies::Engine> {
    let folders = engine_folders(hub, project);
    if kind == gamma_studies::Kind::Dft {
        return gamma_studies::dft::discover(&folders, project.map(|p| p.python()).as_deref());
    }
    gamma_studies::Engine::find(kind, &folders)
}

/// Every solver gamma knows, and for the engines that are separate programs
/// whether each is installed here (for a project: in its Python environment
/// too).
fn engines_info(hub: &Hub, project: Option<&gamma_core::Project>) -> Value {
    let quantum = quantum_engine(hub, project);
    let rows: Vec<Value> = gamma_sim::solvers::SOLVERS
        .iter()
        .map(|s| {
            let mut v = json!(s);
            let (installed, version, program) = if !s.external {
                (
                    s.available,
                    s.available
                        .then(|| format!("revision {}", &gamma_sim::LIGHTSIM_REV[..7])),
                    None,
                )
            } else if s.id == "quantum" {
                (
                    quantum.is_some(),
                    quantum.as_ref().and_then(|e| e.version()),
                    quantum.as_ref().map(|e| e.program.display().to_string()),
                )
            } else {
                let e = gamma_studies::Kind::parse(s.id)
                    .ok()
                    .and_then(|k| study_engine(hub, project, k));
                (
                    e.is_some(),
                    e.as_ref().and_then(|e| e.version()),
                    e.as_ref().map(|e| e.program.display().to_string()),
                )
            };
            v["installed"] = json!(installed);
            v["version"] = json!(version);
            v["program"] = json!(program);
            v
        })
        .collect();
    json!({"engines": rows})
}

async fn engines(State(hub): State<Hub>, Query(q): Q) -> R<Json<Value>> {
    let project = match q.get("project") {
        Some(id) => Some(proj(&hub, id)?.snapshot()),
        None => None,
    };
    Ok(Json(
        blocking(move || Ok(engines_info(&hub, project.as_ref()))).await?,
    ))
}

fn study_runs(root: &std::path::Path, name: &str) -> Vec<String> {
    let base = root.join("results").join("studies").join(name);
    let mut runs: Vec<String> = std::fs::read_dir(&base)
        .map(|r| {
            r.flatten()
                .filter(|e| e.path().join("results.json").is_file())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default();
    runs.sort();
    runs
}

async fn studies(State(hub): State<Hub>, Path(id): Path<String>) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let p = ps.snapshot();
    let v = blocking(move || {
        let engines: Vec<Value> = gamma_studies::Kind::all()
            .iter()
            .map(|k| {
                let e = study_engine(&hub, Some(&p), *k);
                json!({"engine": k.name(), "available": e.is_some(), "version": e.as_ref().and_then(|e| e.version())})
            })
            .collect();
        let studies: Vec<Value> = p
            .manifest
            .studies
            .iter()
            .map(|s| {
                let mut v = json!(s);
                v["built"] = json!(p.path(&s.file).is_file());
                v["runs"] = json!(study_runs(&p.root, &s.name).len());
                v
            })
            .collect();
        // the GPUs of this machine, for the device of an atomsim run
        let gpus: Vec<String> = hub
            .devices()
            .into_iter()
            .map(|d| d.id)
            .filter(|id| id != "cpu")
            .collect();
        Ok(json!({"studies": studies, "engines": engines, "gpus": gpus}))
    })
    .await?;
    Ok(Json(v))
}

/// The study's entry, its engine and its file (which must exist).
fn study_cfg(
    ps: &ProjectState,
    name: &str,
) -> anyhow::Result<(
    gamma_core::project::StudyCfg,
    gamma_studies::Kind,
    std::path::PathBuf,
)> {
    let p = ps.snapshot();
    let cfg = p.study(name)?.clone();
    let kind = gamma_studies::Kind::parse(&cfg.engine)?;
    let path = p.path(&cfg.file);
    if !path.is_file() {
        anyhow::bail!(
            "no file {} for study {name}{}",
            cfg.file,
            if cfg.generator.is_some() {
                format!(": build it first (target study:{name})")
            } else {
                String::new()
            }
        );
    }
    Ok((cfg, kind, path))
}

async fn study(State(hub): State<Hub>, Path((id, name)): Path<(String, String)>) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let (cfg, kind, path) = study_cfg(&ps, &name)?;
    let mut v = json!(cfg);
    v["view"] = gamma_studies::view(kind, &path)?;
    Ok(Json(v))
}

async fn study_run(
    State(hub): State<Hub>,
    Path((id, name)): Path<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let (cfg, kind, path) = study_cfg(&ps, &name)?;
    let engine = study_engine(&hub, Some(&ps.snapshot()), kind).ok_or_else(|| {
        if kind == gamma_studies::Kind::Dft {
            return bad("DFT needs Quantum ESPRESSO (GAMMA_QE_BIN or PATH) and gamma-pic[dft] in the project Python environment");
        }
        bad(format!(
            "{0} is not installed: `pip install {0}` in the project's Python environment, or put the {0} program on PATH or next to gamma, or name it in {1}",
            kind.name(),
            kind.env()
        ))
    })?;
    // the device of this run, else the study's own (atomsim; electronsim runs on the CPU)
    let asked: Value = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body)
            .map_err(|e| bad(format!("the request body is not JSON: {e}")))?
    };
    let device = asked["device"]
        .as_str()
        .map(|d| d.to_string())
        .or(cfg.device.clone());
    let a = actor(&headers);
    let run = crate::jobs::run_id();
    let dir = ps
        .root()
        .join("results")
        .join("studies")
        .join(&name)
        .join(&run);
    ps.log.push(
        &a,
        "study.started",
        json!({"study": name, "engine": kind.name(), "run": run}),
    );
    let (n2, r2, d2) = (name.clone(), run.clone(), device.clone());
    let t0 = std::time::Instant::now();
    let res = blocking(move || {
        let result = engine.run(&path, &dir, d2.as_deref())?;
        let summary = gamma_studies::summarize(kind, &result, Some(&dir));
        let info = json!({"id": r2, "study": n2, "engine": kind.name(), "engine_version": result.get("qe_version").cloned().unwrap_or_else(||json!(engine.version())), "status": "done", "device": result["device"].as_str().map(|d| d.to_string()).or(d2), "finished": crate::events::now(), "seconds": t0.elapsed().as_secs_f64()});
        gamma_core::fsutil::atomic_write(&dir.join("run.json"), serde_json::to_string_pretty(&info)?.as_bytes())?;
        Ok((summary, info, gamma_studies::fields(&dir), result["optics"].is_object()))
    })
    .await;
    match res {
        Ok((summary, info, fields, optics)) => {
            ps.log.push(
                &a,
                "study.done",
                json!({"study": name, "run": run, "status": "done", "seconds": info["seconds"]}),
            );
            Ok(Json(
                json!({"run": run, "info": info, "summary": summary, "fields": fields, "optics":optics}),
            ))
        }
        Err(e) => {
            ps.log.push(
                &a,
                "study.done",
                json!({"study": name, "run": run, "status": "failed", "error": e.1}),
            );
            Err(e)
        }
    }
}

async fn study_material(
    State(hub): State<Hub>,
    Path((id, name)): Path<(String, String)>,
    headers: HeaderMap,
    Json(req): Json<crate::dft::MaterialRequest>,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let _guard = ps.build_lock.lock().await;
    let p = ps.snapshot();
    if p.study(&name)?.engine != "dft" {
        return Err(bad("a material needs a DFT optical study"));
    }
    let runs = study_runs(&p.root, &name);
    let run = req
        .run
        .clone()
        .or_else(|| runs.last().cloned())
        .filter(|r| runs.contains(r))
        .ok_or_else(|| bad("no matching finished run for this study"))?;
    let meta = p
        .root
        .join("results/studies")
        .join(&name)
        .join(&run)
        .join("meta.json");
    let stack = p
        .manifest
        .layout
        .as_ref()
        .map(|l| p.path(&l.stack))
        .unwrap_or_else(|| p.path("stack.toml"));
    let folders = engine_folders(&hub, Some(&p));
    let result = blocking(move || {
        let py = gamma_studies::dft::python(&folders, Some(&p.python())).ok_or_else(|| {
            anyhow::anyhow!("install gamma-pic[dft] in the project's Python environment")
        })?;
        crate::dft::install(&stack, &meta, &py, &name, &run, &req)
    })
    .await?;
    ps.invalidate_stack();
    ps.log
        .push(&actor(&headers), "stack.changed", result.clone());
    Ok(Json(result))
}

async fn study_results(
    State(hub): State<Hub>,
    Path((id, name)): Path<(String, String)>,
    Query(q): Q,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let p = ps.snapshot();
    let kind = gamma_studies::Kind::parse(&p.study(&name)?.engine)?;
    let runs = study_runs(&p.root, &name);
    let run = match q.get("run") {
        Some(r) if runs.contains(r) => r.clone(),
        Some(r) => return Err(bad(format!("no run {r} of study {name}"))),
        None => match runs.last() {
            Some(r) => r.clone(),
            None => return Ok(Json(json!({"runs": [], "summary": null}))),
        },
    };
    let dir = p
        .root
        .join("results")
        .join("studies")
        .join(&name)
        .join(&run);
    let read = |f: &str| -> anyhow::Result<Value> {
        Ok(serde_json::from_str(&std::fs::read_to_string(
            dir.join(f),
        )?)?)
    };
    let result = read("results.json")?;
    // what the run left in its folder (the fields of an atomsim study), relative to the project
    let mut files = vec![];
    for d in [dir.clone(), dir.join("fields")] {
        let mut names: Vec<String> = std::fs::read_dir(&d)
            .map(|r| {
                r.flatten()
                    .filter(|e| e.path().is_file())
                    .map(|e| {
                        e.path()
                            .strip_prefix(&p.root)
                            .unwrap_or(&e.path())
                            .display()
                            .to_string()
                    })
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        files.extend(names);
    }
    Ok(Json(json!({
        "runs": runs,
        "run": run,
        "info": read("run.json").unwrap_or(Value::Null),
        "summary": gamma_studies::summarize(kind, &result, Some(&dir)),
        "fields": gamma_studies::fields(&dir),
        "optics":result["optics"].is_object(),
        "files": files,
    })))
}

/// One plane of a field of an atomsim study: `field` (a name of the
/// `fields` of the results), `index` (a mode), `part`, the `normal` of the
/// cut and its `position`; the last run unless `run` names one.
async fn study_field(
    State(hub): State<Hub>,
    Path((id, name)): Path<(String, String)>,
    Query(q): Q,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let p = ps.snapshot();
    p.study(&name)?;
    let runs = study_runs(&p.root, &name);
    let run = match q.get("run") {
        Some(r) if runs.contains(r) => r.clone(),
        Some(r) => return Err(bad(format!("no run {r} of study {name}"))),
        None => runs
            .last()
            .cloned()
            .ok_or_else(|| bad(format!("study {name} has not run")))?,
    };
    let dir = p
        .root
        .join("results")
        .join("studies")
        .join(&name)
        .join(&run);
    let number = |key: &str| -> R<Option<usize>> {
        q.get(key)
            .map(|v| {
                v.parse()
                    .map_err(|_| bad(format!("{key} is a whole number")))
            })
            .transpose()
    };
    let field = q
        .get("field")
        .ok_or_else(|| bad("field names the array to cut".to_string()))?;
    let slice = gamma_studies::field_slice(
        &dir,
        field,
        number("index")?.unwrap_or(0),
        q.get("part").map(String::as_str),
        q.get("normal").map(String::as_str).unwrap_or("z"),
        number("position")?,
    )
    .map_err(|e| bad(format!("{e:#}")))?;
    Ok(Json(slice))
}

// --- films (pic4D) ---------------------------------------------------------------

/// The project's films with their renders, and what renders them here.
async fn films_list(State(hub): State<Hub>, Path(id): Path<String>) -> R<Json<Value>> {
    use crate::films;
    let ps = proj(&hub, &id)?;
    let v = blocking(move || {
        let p = ps.snapshot();
        let pic4d = films::find_pic4d(&engine_folders(&hub, Some(&p)));
        let blender = films::find_blender();
        let list: Vec<Value> = p
            .manifest
            .films
            .iter()
            .map(|f| {
                let mut v = json!(f);
                v["scene_exists"] = json!(p.path(&f.scene).is_file());
                v["runs"] = json!(films::runs(&p.root, &f.name));
                v
            })
            .collect();
        let jobs: Vec<Value> = hub
            .films
            .list()
            .into_iter()
            .filter(|j| j.project == ps.id)
            .map(|j| json!(j))
            .collect();
        Ok(json!({
            "films": list,
            "pic4d": pic4d,
            "blender": blender.as_ref().map(|b| json!({"path": b, "version": films::blender_version(b)})),
            "ffmpeg": films::find_ffmpeg().is_some(),
            "jobs": jobs,
            "styles": films::STYLES,
            "cameras": films::CAMERAS,
            "remotes": hub.remotes(Some(&ps)).iter().map(|r| r.name.clone()).collect::<Vec<_>>(),
            "simulations": p.manifest.simulations.iter().map(|s| s.name.clone()).collect::<Vec<_>>(),
        }))
    })
    .await?;
    Ok(Json(v))
}

#[derive(Deserialize, Default)]
struct FilmNewReq {
    name: String,
    #[serde(default)]
    light: Option<String>,
    #[serde(default)]
    field: Option<String>,
    #[serde(default)]
    monitor: Option<String>,
    #[serde(default)]
    component: Option<String>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    style: Option<String>,
    #[serde(default)]
    camera: Option<String>,
    #[serde(default)]
    size: Option<String>,
    #[serde(default)]
    seconds: Option<f64>,
    #[serde(default)]
    fps: Option<u32>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    overwrite: bool,
}

async fn film_create(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(r): Json<FilmNewReq>,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let a = actor(&headers);
    // a field names the simulation; without one the light is drawn along the guides
    let light = r.light.clone().unwrap_or_else(|| {
        if r.field.is_some() {
            "field".into()
        } else {
            "path".into()
        }
    });
    let f = crate::films::NewFilm {
        name: r.name,
        light,
        field: r.field,
        monitor: r.monitor,
        component: r.component,
        source: r.source,
        style: r.style,
        camera: r.camera,
        size: r.size,
        seconds: r.seconds,
        fps: r.fps,
        description: r.description.unwrap_or_default(),
    };
    let ps2 = ps.clone();
    let overwrite = r.overwrite;
    let v = blocking(move || crate::films::create(&ps2, &f, overwrite)).await?;
    ps.log.push(
        &a,
        "film.created",
        json!({"film": v["film"], "scene": v["scene"]}),
    );
    Ok(Json(v))
}

async fn film_render(
    State(hub): State<Hub>,
    Path((id, name)): Path<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> R<Json<Value>> {
    use crate::films;
    let ps = proj(&hub, &id)?;
    let ask: Value = if body.is_empty() {
        json!({})
    } else {
        serde_json::from_slice(&body)
            .map_err(|e| bad(format!("the request body is not JSON: {e}")))?
    };
    let p = ps.snapshot();
    let film = p.film(&name)?.clone();
    let quality = ask["quality"].as_str().unwrap_or("final").to_string();
    let settings = films::Settings::resolve(&film, &quality, &ask)?;
    let host = match ask["host"].as_str().filter(|h| !h.is_empty()) {
        Some(h) => Some(hub.remote(h, Some(&ps))?),
        None => None,
    };
    let folders = engine_folders(&hub, Some(&p));
    let req = films::RenderRequest {
        film: name,
        quality,
        settings,
        host,
        actor: actor(&headers),
        pic4d: films::find_pic4d(&folders),
        blender: films::find_blender(),
    };
    Ok(Json(json!(hub.films.submit(ps, req)?)))
}

/// A render of a film: the one named, else the latest that has frames.
fn film_run_dir(
    ps: &ProjectState,
    name: &str,
    run: Option<&String>,
) -> anyhow::Result<std::path::PathBuf> {
    let p = ps.snapshot();
    p.film(name)?;
    let base = crate::films::film_dir(&p.root, name);
    match run {
        Some(r) => {
            if !gamma_core::project::valid_name(r) {
                anyhow::bail!("bad render reference");
            }
            let d = base.join(r);
            anyhow::ensure!(d.join("run.json").is_file(), "no render {r} of film {name}");
            Ok(d)
        }
        None => crate::films::runs(&p.root, name)
            .iter()
            .rev()
            .find(|r| r["frames_on_disk"].as_u64().unwrap_or(0) > 0)
            .and_then(|r| r["id"].as_str().map(|id| base.join(id)))
            .ok_or_else(|| anyhow::anyhow!("film {name} has no rendered frames yet")),
    }
}

/// One frame of a render as PNG: `n` a frame number, `poster` (the middle
/// one, the default), `first` or `latest`.
async fn film_frame(
    State(hub): State<Hub>,
    Path((id, name)): Path<(String, String)>,
    Query(q): Q,
) -> R<Response> {
    let ps = proj(&hub, &id)?;
    let data = blocking(move || {
        let dir = film_run_dir(&ps, &name, q.get("run"))?;
        let frames = crate::films::frames_in(&dir);
        anyhow::ensure!(!frames.is_empty(), "this render has no frames yet");
        let n = match q.get("n").map(String::as_str).unwrap_or("poster") {
            "poster" => frames[frames.len() / 2],
            "first" => frames[0],
            "latest" | "last" => frames[frames.len() - 1],
            s => {
                let n: usize = s
                    .parse()
                    .map_err(|_| anyhow::anyhow!("n is a frame number, poster, first or latest"))?;
                anyhow::ensure!(
                    frames.contains(&n),
                    "frame {n} has not been rendered (frames {} to {})",
                    frames[0],
                    frames[frames.len() - 1]
                );
                n
            }
        };
        Ok(std::fs::read(crate::films::frame_path(&dir, n))?)
    })
    .await?;
    Ok(png(data))
}

/// The video of a render (MP4), with byte ranges as players ask for them.
async fn film_video(
    State(hub): State<Hub>,
    Path((id, name)): Path<(String, String)>,
    Query(q): Q,
    headers: HeaderMap,
) -> R<Response> {
    let ps = proj(&hub, &id)?;
    let range = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .map(String::from);
    let (status, data, total, start) = blocking(move || {
        use std::io::{Read, Seek, SeekFrom};
        let dir = film_run_dir(&ps, &name, q.get("run"))?;
        let path = dir.join(format!("{name}.mp4"));
        let mut f = std::fs::File::open(&path).map_err(|_| {
            anyhow::anyhow!(
                "no video of this render (frames only: ffmpeg was not installed where it rendered)"
            )
        })?;
        let total = f.metadata()?.len();
        let (start, end) = match range.as_deref().and_then(|r| r.strip_prefix("bytes=")) {
            Some(r) => {
                let (a, b) = r.split_once('-').unwrap_or((r, ""));
                let start: u64 = if a.is_empty() {
                    total.saturating_sub(b.parse().unwrap_or(0))
                } else {
                    a.parse().unwrap_or(0)
                };
                let end: u64 = if a.is_empty() || b.is_empty() {
                    total.saturating_sub(1)
                } else {
                    b.parse::<u64>()
                        .unwrap_or(total - 1)
                        .min(total.saturating_sub(1))
                };
                anyhow::ensure!(start <= end && start < total, "range not satisfiable");
                // at most 8 MiB per answer: players ask again for the rest
                (start, end.min(start + 8 * 1024 * 1024 - 1))
            }
            None => (0, total.saturating_sub(1)),
        };
        f.seek(SeekFrom::Start(start))?;
        let mut data = vec![0u8; (end + 1 - start) as usize];
        f.read_exact(&mut data)?;
        Ok((
            if range.is_some() {
                StatusCode::PARTIAL_CONTENT
            } else {
                StatusCode::OK
            },
            data,
            total,
            start,
        ))
    })
    .await?;
    let end = start + data.len() as u64 - 1;
    let mut resp = (status, data).into_response();
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, "video/mp4".parse().unwrap());
    h.insert(header::ACCEPT_RANGES, "bytes".parse().unwrap());
    h.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    if status == StatusCode::PARTIAL_CONTENT {
        h.insert(
            header::CONTENT_RANGE,
            format!("bytes {start}-{end}/{total}").parse().unwrap(),
        );
    }
    Ok(resp)
}

async fn film_jobs(State(hub): State<Hub>, Query(q): Q) -> Json<Value> {
    Json(json!(
        hub.films
            .list()
            .into_iter()
            .filter(|j| q.get("project").is_none_or(|p| &j.project == p))
            .collect::<Vec<_>>()
    ))
}

async fn film_job(State(hub): State<Hub>, Path(job): Path<String>) -> R<Json<Value>> {
    Ok(Json(json!(hub.films.get(&job).ok_or_else(|| ApiError(
        StatusCode::NOT_FOUND,
        "no such film render".into()
    ))?)))
}

async fn film_cancel(State(hub): State<Hub>, Path(job): Path<String>) -> R<Json<Value>> {
    Ok(Json(json!(hub.films.cancel(&job)?)))
}

// --- PDKs (gdsfactory kits) ----------------------------------------------------------

/// Settings of a cell from the query (`settings={"width": 0.5}`).
fn settings_of(q: &HashMap<String, String>) -> R<Value> {
    match q.get("settings").filter(|s| !s.trim().is_empty()) {
        Some(s) => {
            serde_json::from_str(s).map_err(|e| bad(format!("settings are a JSON object: {e}")))
        }
        None => Ok(json!({})),
    }
}

fn module_of(p: &gamma_core::Project, m: &str) -> R<String> {
    let m = if m.is_empty() || m == "active" {
        crate::pdk::active(p)
    } else {
        m.to_string()
    };
    if !crate::pdk::valid_module(&m) {
        return Err(bad(format!("'{m}' is not a Python module name")));
    }
    Ok(m)
}

/// The open kits, whether each is installed, and the one the project uses.
async fn pdks_list(State(hub): State<Hub>, Path(id): Path<String>) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    Ok(Json(hub.pdks.list(&ps.snapshot()).await?))
}

/// A kit's cells and parameters, layers, cross-sections and layer stack, and
/// which cells have been drawn.
async fn pdk_info(
    State(hub): State<Hub>,
    Path((id, module)): Path<(String, String)>,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let p = ps.snapshot();
    let m = module_of(&p, &module)?;
    let mut v = hub.pdks.info(&p, &m).await?;
    v["thumbnails"] = hub.pdks.built(&p, &m).await?;
    v["active"] = json!(crate::pdk::active(&p) == m);
    Ok(Json(v))
}

async fn pdk_thumbnails(
    State(hub): State<Hub>,
    Path((id, module)): Path<(String, String)>,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let m = module_of(&ps.snapshot(), &module)?;
    let started = hub.pdks.thumbnails(ps, m.clone());
    Ok(Json(json!({"pdk": m, "started": started})))
}

/// A cell built with the settings given (else its defaults): ports, bounding box, layers.
async fn pdk_cell(
    State(hub): State<Hub>,
    Path((id, module, cell)): Path<(String, String, String)>,
    Query(q): Q,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let p = ps.snapshot();
    let m = module_of(&p, &module)?;
    let (_, v) = hub.pdks.build(&p, &m, &cell, &settings_of(&q)?).await?;
    Ok(Json(v))
}

/// A cell drawn as PNG (`width`, `height`, `theme`, `title=0` for none).
async fn pdk_render(
    State(hub): State<Hub>,
    Path((id, module, cell)): Path<(String, String, String)>,
    Query(q): Q,
) -> R<Response> {
    let ps = proj(&hub, &id)?;
    let p = ps.snapshot();
    let m = module_of(&p, &module)?;
    let n = |k: &str, d: u32| {
        q.get(k)
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(d)
            .clamp(32, 4096)
    };
    let theme = gamma_render::Theme::parse(q.get("theme").map(String::as_str).unwrap_or("dark"));
    let title = q.get("title").map(|t| t != "0").unwrap_or(true);
    let png_data = hub
        .pdks
        .render(
            &p,
            &m,
            &cell,
            &settings_of(&q)?,
            n("width", 800),
            n("height", 500),
            theme,
            title,
        )
        .await?;
    Ok(png(png_data))
}

#[derive(serde::Deserialize)]
struct PdkUseReq {
    pdk: String,
    #[serde(default = "yes")]
    stack: bool,
}

fn yes() -> bool {
    true
}

async fn pdk_use(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(r): Json<PdkUseReq>,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let m = module_of(&ps.snapshot(), &r.pdk)?;
    Ok(Json(
        hub.pdks.use_pdk(&ps, &m, r.stack, &actor(&headers)).await?,
    ))
}

#[derive(serde::Deserialize)]
struct PdkInstallReq {
    package: String,
}

async fn pdk_install(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(r): Json<PdkInstallReq>,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let a = actor(&headers);
    ps.log
        .push(&a, "pdk.installing", json!({"package": r.package}));
    let res = hub.pdks.install(&ps.snapshot(), &r.package).await;
    ps.log.push(&a, "pdk.installed", json!({"package": r.package, "ok": res.is_ok(), "error": res.as_ref().err().map(|e| format!("{e:#}"))}));
    Ok(Json(res?))
}

#[derive(serde::Deserialize)]
struct PdkShowReq {
    #[serde(default)]
    pdk: Option<String>,
    #[serde(default)]
    cell: Option<String>,
    #[serde(default)]
    settings: Option<Value>,
}

/// Show a kit (and a cell of it) in every window's PDK view: how an agent points at what it picked.
async fn pdk_show(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(r): Json<PdkShowReq>,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let p = ps.snapshot();
    let m = module_of(&p, r.pdk.as_deref().unwrap_or(""))?;
    let info = hub.pdks.info(&p, &m).await?;
    if let Some(c) = &r.cell
        && !info["cells"]
            .as_array()
            .is_some_and(|a| a.iter().any(|x| x["name"] == c.as_str()))
    {
        return Err(bad(format!("{m} has no cell {c}")));
    }
    let data = json!({"pdk": m, "cell": r.cell, "settings": r.settings});
    ps.log.push(&actor(&headers), "pdk.show", data.clone());
    Ok(Json(data))
}

#[derive(serde::Deserialize)]
struct PlaceReq {
    #[serde(default)]
    netlist: Option<String>,
    name: String,
    component: String,
    #[serde(default)]
    settings: Option<Value>,
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
    #[serde(default)]
    rotation: f64,
    #[serde(default)]
    mirror: bool,
}

/// Place a cell in a YAML netlist (`layout/top.pic.yml`) and rebuild the layout.
/// A project without a layout script gets one that builds the netlist.
async fn netlist_place(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(r): Json<PlaceReq>,
) -> R<Json<Value>> {
    let ps = proj(&hub, &id)?;
    let p = ps.snapshot();
    let rel = r
        .netlist
        .clone()
        .unwrap_or_else(|| "layout/top.pic.yml".into());
    if rel.contains("..")
        || rel.starts_with('/')
        || rel.starts_with('\\')
        || !rel.ends_with(".pic.yml")
    {
        return Err(bad("the netlist is a .pic.yml file inside the project"));
    }
    let path = p.root.join(&rel);
    let mut n = if path.is_file() {
        gamma_core::netlist::Netlist::load(&path)?
    } else {
        gamma_core::netlist::Netlist::new("top")
    };
    n.place(
        &r.name,
        &r.component,
        r.settings.clone(),
        r.x,
        r.y,
        r.rotation,
        r.mirror,
    )?;
    n.save(&path)?;
    let a = actor(&headers);
    let mut note = None;
    let generator = p.manifest.layout.as_ref().and_then(|l| l.generator.clone());
    match &generator {
        None => {
            // a script that builds the netlist with the project's kit, named in gamma.toml
            let script = "layout/top.py";
            if !p.root.join(script).exists() {
                gamma_core::fsutil::atomic_write(
                    &p.root.join(script),
                    format!("\"\"\"The layout: the netlist {rel}, built with the project's PDK ([layout] pdk).\"\"\"\n\nfrom gamma_pic import build_netlist\n\nbuild_netlist(\"{rel}\")\n").as_bytes(),
                )?;
            }
            let mpath = p.root.join(gamma_core::project::MANIFEST);
            let mut doc: toml_edit::DocumentMut = std::fs::read_to_string(&mpath)?
                .parse()
                .map_err(|e: toml_edit::TomlError| bad(e.to_string()))?;
            if doc.get("layout").is_none() {
                let mut t = toml_edit::Table::new();
                t["gds"] = toml_edit::value("build/top.gds");
                t["ports"] = toml_edit::value("build/top.ports.json");
                doc["layout"] = toml_edit::Item::Table(t);
            }
            doc["layout"]["generator"] = toml_edit::value(script);
            let text = doc.to_string();
            let parsed: gamma_core::project::Manifest = toml::from_str(&text)?;
            parsed.validate()?;
            gamma_core::fsutil::atomic_write(&mpath, text.as_bytes())?;
            ps.reload_manifest()?;
            note = Some(format!("the layout is now built from {rel} by {script}"));
        }
        Some(g) => {
            let reads = std::fs::read_to_string(p.root.join(g))
                .map(|t| t.contains(rel.as_str()))
                .unwrap_or(false);
            if !reads {
                note = Some(format!(
                    "{rel} is saved, but the layout is built by {g}, which does not read it"
                ));
            }
        }
    }
    let built = ps.build("layout", &a).await;
    Ok(Json(json!({
        "placed": r.name, "component": r.component, "netlist": rel, "note": note,
        "built": built.is_ok(), "error": built.err().map(|e| format!("{e:#}")),
    })))
}

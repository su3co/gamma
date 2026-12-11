//! gamma's MCP server over HTTP (the Streamable HTTP transport), served by the
//! hub at `/mcp` behind its token: for agents and chat applications that
//! connect to an address instead of starting `gamma mcp`. A client posts
//! JSON-RPC messages and gets the replies as JSON; the session it is given at
//! `initialize` keeps the project it works in.

use crate::client::Client;
use crate::mcp::Server;
use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use gamma_hub::{Hub, HubInfo};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const SESSION: &str = "mcp-session-id";
/// A session nobody used for this long is forgotten (the client starts another).
const KEPT: Duration = Duration::from_secs(24 * 3600);
const MOST: usize = 256;

struct Session {
    server: Arc<Mutex<Server>>,
    used: Instant,
}

#[derive(Default)]
struct Sessions {
    all: Mutex<HashMap<String, Session>>,
    /// Where this hub answers, for the sessions' own requests to it.
    hub: OnceLock<HubInfo>,
}

fn sessions() -> &'static Sessions {
    static S: OnceLock<Sessions> = OnceLock::new();
    S.get_or_init(Sessions::default)
}

/// The route to add to the hub's (`gamma_hub::api::router_with`); `info` is
/// where the hub listens.
pub fn routes(info: HubInfo) -> Router<Hub> {
    let _ = sessions().hub.set(info);
    Router::new().route("/mcp", post(message).get(no_stream).delete(end))
}

fn error(status: StatusCode, code: i64, message: &str) -> Response {
    (
        status,
        axum::Json(
            json!({"jsonrpc": "2.0", "id": null, "error": {"code": code, "message": message}}),
        ),
    )
        .into_response()
}

/// Why a message got no answer: the HTTP status, the JSON-RPC code and the reason.
#[derive(Debug)]
struct Refused(StatusCode, i64, String);

fn session_id(headers: &HeaderMap) -> Option<String> {
    headers
        .get(SESSION)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

/// This server sends nothing by itself: there is no stream to listen to.
async fn no_stream() -> Response {
    (
        StatusCode::METHOD_NOT_ALLOWED,
        [(header::ALLOW, "POST, DELETE")],
    )
        .into_response()
}

async fn end(headers: HeaderMap) -> Response {
    let gone = session_id(&headers).and_then(|id| sessions().all.lock().unwrap().remove(&id));
    // a session's client of the hub is a blocking one: it ends off the async threads
    let _ = tokio::task::spawn_blocking(move || drop(gone)).await;
    StatusCode::NO_CONTENT.into_response()
}

async fn message(State(hub): State<Hub>, headers: HeaderMap, body: Bytes) -> Response {
    hub.agent_seen_now();
    let Ok(msg) = serde_json::from_slice::<Value>(&body) else {
        return error(StatusCode::BAD_REQUEST, -32700, "parse error");
    };
    let id = session_id(&headers);
    let done = tokio::task::spawn_blocking(move || answer(msg, id)).await;
    match done {
        Ok(Ok((reply, session))) => {
            let mut r = match reply {
                Some(v) => axum::Json(v).into_response(),
                None => StatusCode::ACCEPTED.into_response(),
            };
            if let Some(s) = session.and_then(|s| HeaderValue::from_str(&s).ok()) {
                r.headers_mut().insert(SESSION, s);
            }
            r
        }
        Ok(Err(Refused(status, code, why))) => error(status, code, &why),
        Err(e) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            -32603,
            &format!("internal error: {e}"),
        ),
    }
}

/// Answer a message (or a batch): the reply, if there is one, and the id of a
/// session that began with it.
fn answer(msg: Value, id: Option<String>) -> Result<(Option<Value>, Option<String>), Refused> {
    let s = sessions();
    let begins = |m: &Value| m["method"] == "initialize";
    let batch = msg.as_array();
    let starting = batch.map_or_else(|| begins(&msg), |b| b.iter().any(begins));
    let internal = |why: String| Refused(StatusCode::INTERNAL_SERVER_ERROR, -32603, why);
    let new_server = || -> Result<Server, Refused> {
        let info = s
            .hub
            .get()
            .cloned()
            .ok_or_else(|| internal("the hub's address is not known".into()))?;
        let actor = format!("agent:mcp-{:04x}", rand::random::<u16>());
        let client = Client::from_info(info, &actor).map_err(|e| internal(format!("{e:#}")))?;
        Ok(Server::new(client, None))
    };
    let (server, started) = if starting {
        let sid: String = (0..32)
            .map(|_| format!("{:x}", rand::random::<u8>() & 0xf))
            .collect();
        let server = Arc::new(Mutex::new(new_server()?));
        let mut all = s.all.lock().unwrap();
        // forget the sessions nobody uses, and the oldest ones beyond the most kept
        let mut gone: Vec<Session> = vec![];
        let old: Vec<String> = all
            .iter()
            .filter(|(_, x)| x.used.elapsed() > KEPT)
            .map(|(k, _)| k.clone())
            .collect();
        for k in old {
            gone.extend(all.remove(&k));
        }
        while all.len() >= MOST {
            let Some(k) = all
                .iter()
                .min_by_key(|(_, x)| x.used)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            gone.extend(all.remove(&k));
        }
        all.insert(
            sid.clone(),
            Session {
                server: server.clone(),
                used: Instant::now(),
            },
        );
        drop(all);
        drop(gone);
        (server, Some(sid))
    } else {
        match id {
            Some(id) => match s.all.lock().unwrap().get_mut(&id) {
                Some(x) => {
                    x.used = Instant::now();
                    (x.server.clone(), None)
                }
                // the hub started again since: the client begins a new session
                None => {
                    return Err(Refused(
                        StatusCode::NOT_FOUND,
                        -32001,
                        "no such session: initialize again".into(),
                    ));
                }
            },
            // a client that keeps no session: each message on its own
            None => (Arc::new(Mutex::new(new_server()?)), None),
        }
    };
    let mut server = server.lock().unwrap_or_else(|e| e.into_inner());
    let reply = match batch {
        Some(b) => {
            let replies: Vec<Value> = b.iter().filter_map(|m| server.handle(m)).collect();
            (!replies.is_empty()).then_some(Value::Array(replies))
        }
        None => server.handle(&msg),
    };
    Ok((reply, started))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notification_has_no_reply_and_an_unknown_session_is_refused() {
        let _ = sessions().hub.set(HubInfo {
            port: 9,
            pid: 0,
            token: "t".into(),
            version: "0".into(),
            service: false,
        });
        let (reply, sid) = answer(
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            None,
        )
        .unwrap();
        assert!(reply.is_none() && sid.is_none());
        let r = answer(
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
            Some("nope".into()),
        );
        assert!(matches!(r, Err(Refused(StatusCode::NOT_FOUND, _, _))));
        let (reply, sid) = answer(
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "clientInfo": {"name": "Test Client"}}}),
            None,
        )
        .unwrap();
        assert_eq!(reply.unwrap()["result"]["serverInfo"]["name"], "gamma");
        let sid = sid.unwrap();
        let (reply, again) = answer(
            json!([{"jsonrpc": "2.0", "id": 2, "method": "tools/list"}, {"jsonrpc": "2.0", "method": "notifications/initialized"}]),
            Some(sid),
        )
        .unwrap();
        assert!(again.is_none());
        let reply = reply.unwrap();
        assert_eq!(reply.as_array().unwrap().len(), 1);
        assert!(reply[0]["result"]["tools"].as_array().unwrap().len() > 50);
    }
}

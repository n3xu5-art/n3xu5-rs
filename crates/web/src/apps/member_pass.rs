//! `/api/member-pass`: what the desktop app of each member asks for each day, with or without the swarm add-on
//! (docs/design/SWARM.md §16.2). So the question tells this server nothing. The pass is the same for all members, and
//! the server keeps nothing about it.

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use axum::routing::get;
use n3xu5_swarm_base::{pass, unhex};
use serde_json::json;

use super::App;
use crate::config::SwarmConfig;
use crate::error::AppError;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/member-pass", get(give))
}

pub struct Swarm {
    secret: Vec<u8>,
    config: SwarmConfig,
}

impl Swarm {
    pub fn new(config: &SwarmConfig) -> Result<Swarm, String> {
        let at = config.pass_key.display();
        let secret = std::fs::read(&config.pass_key).map_err(|e| format!("{at}: {e}"))?;
        if secret.len() < 32 {
            return Err(format!("{at} has fewer than 32 bytes"));
        }
        if unhex::<32>(&config.meet_id).is_none() {
            return Err("meet_id is not the name that n3xu5-meet says at its start".into());
        }
        Ok(Swarm {
            secret,
            config: config.clone(),
        })
    }
}

/// `{pass, meet: {at, id}}`, or `null` while the swarm is off.
async fn give(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    if app.session.is_none() {
        return Err(AppError::new(StatusCode::UNAUTHORIZED, "no session"));
    }
    let said = state.0.swarm.as_ref().map(|s| {
        json!({
            "pass": pass::make(&s.secret, i64::try_from(crate::util::now_secs()).unwrap_or(0)),
            "meet": { "at": s.config.meet, "id": s.config.meet_id },
        })
    });
    let mut r = crate::util::json(StatusCode::OK, json!(said).to_string());
    let no = HeaderValue::from_static("no-store");
    r.headers_mut().insert(header::CACHE_CONTROL, no);
    Ok(r)
}

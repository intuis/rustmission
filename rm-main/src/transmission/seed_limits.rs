//! Session-wide seeding limits.
//!
//! transmission-rpc's `SessionGet` doesn't expose the seeding fields, so they
//! are read here with a raw `session-get` call. Setting them goes through the
//! crate's `session_set`.

use std::{error::Error, sync::RwLock};

use reqwest::{header::CONTENT_TYPE, StatusCode};
use rm_config::CONFIG;
use serde::Deserialize;

static SESSION_SEED_LIMITS: RwLock<Option<SessionSeedLimits>> = RwLock::new(None);

const SESSION_ID_HEADER: &str = "X-Transmission-Session-Id";

const SESSION_GET_BODY: &str = r#"{"method":"session-get","arguments":{"fields":["seedRatioLimit","seedRatioLimited","idle-seeding-limit","idle-seeding-limit-enabled"]}}"#;

#[derive(Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct SessionSeedLimits {
    #[serde(rename = "seedRatioLimit")]
    pub ratio_limit: f32,
    #[serde(rename = "seedRatioLimited")]
    pub ratio_limited: bool,
    #[serde(rename = "idle-seeding-limit")]
    pub idle_limit: i32,
    #[serde(rename = "idle-seeding-limit-enabled")]
    pub idle_limited: bool,
}

impl SessionSeedLimits {
    /// Last known session limits, `None` until the first successful fetch.
    pub fn current() -> Option<Self> {
        *SESSION_SEED_LIMITS.read().unwrap()
    }

    /// Stores new limits, returning whether they differ from the old ones.
    pub fn store(self) -> bool {
        let mut current = SESSION_SEED_LIMITS.write().unwrap();
        let changed = *current != Some(self);
        *current = Some(self);
        changed
    }

    pub fn ratio(&self) -> Option<f32> {
        self.ratio_limited.then_some(self.ratio_limit)
    }

    pub fn idle_minutes(&self) -> Option<i32> {
        self.idle_limited.then_some(self.idle_limit)
    }
}

#[derive(Deserialize)]
struct RpcResponse {
    result: String,
    arguments: Option<SessionSeedLimits>,
}

#[derive(Default)]
pub struct SeedLimitsClient {
    http: reqwest::Client,
    session_id: Option<String>,
}

impl SeedLimitsClient {
    pub async fn fetch(&mut self) -> Result<SessionSeedLimits, Box<dyn Error + Send + Sync>> {
        // Transmission answers 409 with a fresh session id when ours is
        // missing or stale; retry once with it.
        for _ in 0..2 {
            let mut request = self
                .http
                .post(CONFIG.connection.url.clone())
                .header(CONTENT_TYPE, "application/json")
                .basic_auth(
                    CONFIG.connection.username.as_deref().unwrap_or_default(),
                    Some(CONFIG.connection.password.as_deref().unwrap_or_default()),
                )
                .body(SESSION_GET_BODY);

            if let Some(session_id) = &self.session_id {
                request = request.header(SESSION_ID_HEADER, session_id);
            }

            let response = request.send().await?;

            if response.status() == StatusCode::CONFLICT {
                self.session_id = response
                    .headers()
                    .get(SESSION_ID_HEADER)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_owned);
                continue;
            }

            let body = response.error_for_status()?.bytes().await?;
            let response: RpcResponse = serde_json::from_slice(&body)?;

            if response.result != "success" {
                return Err(response.result.into());
            }

            return response
                .arguments
                .ok_or_else(|| "session-get returned no arguments".into());
        }

        Err("Transmission rejected the session id twice".into())
    }
}

//! Очаг — общая память, доска и MCP-сервер агентов.
//!
//! The crate exposes an Axum router with REST endpoints for the web/clients and
//! the MCP Streamable HTTP endpoint (`POST /mcp`). A request with a valid machine
//! bearer token is identified by the token's machine; an anonymous MCP client
//! can only discover the server and enroll itself on a private network.

pub mod enroll;
pub mod forgejo;
pub mod mcp;
pub mod rest;
pub mod web;

use axum::Router;
use axum::extract::{ConnectInfo, FromRequestParts, Request, State};
use axum::http::header::{AUTHORIZATION, HeaderValue};
use axum::http::request::Parts;
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{delete, get, patch, post, put};
use ochag_embed::E5Embedder;
use ochag_store::Store;
use std::collections::HashMap;
use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// The socket peer address if the server was started with `ConnectInfo` enabled.
#[derive(Clone, Copy, Debug)]
pub struct PeerIp(pub Option<IpAddr>);

impl<S> FromRequestParts<S> for PeerIp
where
    S: Send + Sync,
{
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let ip = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|info| info.0.ip());
        Ok(PeerIp(ip))
    }
}

pub const NAME: &str = "Очаг";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug)]
pub struct McpClientSession {
    pub id: String,
    pub machine: Option<String>,
    pub client_name: String,
    pub client_version: String,
}

#[derive(Clone)]
pub struct AppState {
    pub store: Arc<Store>,
    pub data_dir: Arc<PathBuf>,
    pub enroll_attempts: Arc<Mutex<HashMap<IpAddr, Vec<Instant>>>>,
    pub embedder: Option<Arc<E5Embedder>>,
    pub mcp_sessions: Arc<Mutex<HashMap<String, McpClientSession>>>,
    /// Ephemeral bearer injected only by the trusted web listener (`OCHAG_WEB_PORT`).
    pub web_token: Option<String>,
}

impl AppState {
    pub fn new(store: Store, data_dir: impl Into<PathBuf>) -> Self {
        Self {
            store: Arc::new(store),
            data_dir: Arc::new(data_dir.into()),
            enroll_attempts: Arc::new(Mutex::new(HashMap::new())),
            embedder: None,
            mcp_sessions: Arc::new(Mutex::new(HashMap::new())),
            web_token: None,
        }
    }

    /// Enable a separate trusted web listener behind Umbrel app_proxy (already authenticated by Umbrel).
    pub fn with_web_access(mut self) -> Self {
        self.web_token = Some(format!(
            "ochag_web_{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        ));
        self
    }

    pub fn with_embedder(mut self, embedder: Arc<E5Embedder>) -> Self {
        self.embedder = Some(embedder);
        self
    }

    pub fn semantic(&self) -> bool {
        self.embedder.is_some()
    }

    /// Embed a query for hybrid search; falls back to FTS-only if the model is absent or fails.
    pub fn embed_query(&self, text: &str) -> Option<Vec<f32>> {
        let embedder = self.embedder.as_ref()?;
        match embedder.embed_query(text) {
            Ok(vector) => Some(vector),
            Err(error) => {
                eprintln!("ochag embed query: {error}");
                None
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Identity {
    pub machine: String,
    pub scope: String,
}

/// Injects the ephemeral web identity on the internal listener used by app_proxy.
pub async fn inject_web_identity(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    if let Some(token) = &state.web_token {
        if let Ok(value) = HeaderValue::from_str(&format!("Bearer {token}")) {
            request.headers_mut().insert(AUTHORIZATION, value);
        }
    }
    next.run(request).await
}

/// Build a router that trusts the internal web listener behind app_proxy.
pub fn web_router(state: AppState) -> Router {
    router(state.clone()).layer(middleware::from_fn_with_state(state, inject_web_identity))
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(web::index))
        .route("/assets/style.css", get(web::style))
        .route("/assets/app.js", get(web::script))
        .route("/assets/icon.svg", get(web::icon))
        .route("/assets/fonts/{name}", get(web::font))
        .route("/favicon.ico", get(web::icon))
        .route("/api/health", get(rest::health))
        .route("/api/me", get(rest::me))
        .route("/api/discover", get(rest::discover))
        .route("/api/enroll", post(rest::enroll))
        .route("/api/stats", get(rest::stats))
        .route("/api/projects", get(rest::projects))
        .route("/api/memory/save", post(rest::memory_save))
        .route("/api/memory/search", post(rest::memory_search))
        .route("/api/memory/context", post(rest::memory_context))
        .route(
            "/api/memory/archive_summary",
            post(rest::memory_archive_summary),
        )
        .route("/api/memory/{id}", get(rest::memory_get))
        .route("/api/memories", get(rest::memories))
        .route("/api/memories/{id}", patch(rest::memory_edit))
        .route("/api/memories/{id}/archive", post(rest::memory_archive))
        .route("/api/memories/{id}/revert", post(rest::memory_revert))
        .route("/api/memories/{id}/restore", post(rest::memory_restore))
        .route("/api/memories/{id}/revisions", get(rest::memory_revisions))
        .route("/api/machines", get(rest::machines))
        .route("/api/tokens", get(rest::tokens_list))
        .route("/api/tokens", post(rest::token_create))
        .route("/api/tokens/{id}", delete(rest::token_revoke))
        .route("/api/hook", post(rest::hook))
        .route("/api/snapshot", post(rest::snapshot))
        .route("/api/board", get(rest::board_list))
        .route("/api/board/task", post(rest::board_task))
        .route("/api/board/send", post(rest::board_send))
        .route("/api/board/reply", post(rest::board_reply))
        .route("/api/notes/take", post(rest::notes_take))
        .route("/api/notes", get(rest::notes))
        .route("/api/apps", get(rest::apps_list))
        .route("/api/apps", put(rest::apps_publish))
        .route("/api/apps/{machine}/{id}/icon", get(rest::app_icon))
        .route("/api/forgejo", get(rest::forgejo_status))
        .route("/api/forgejo", put(rest::forgejo_save))
        .route("/api/forgejo/credentials", get(rest::forgejo_credentials))
        .route("/api/forgejo/api", post(rest::forgejo_api))
        .route("/api/forgejo/overview", get(rest::forgejo_overview))
        .route("/api/forgejo/repos/{owner}/{repo}", get(rest::forgejo_repo))
        .route("/api/forgejo/issues", get(rest::forgejo_issues))
        .route("/api/forgejo/issues", post(rest::forgejo_create_issue))
        .route("/api/forgejo/issues/comment", post(rest::forgejo_comment))
        .route("/api/forgejo/actions", get(rest::forgejo_actions))
        .route(
            "/api/forgejo/notifications",
            get(rest::forgejo_notifications),
        )
        .route("/api/forgejo/orgs", get(rest::forgejo_orgs))
        .route("/api/forgejo/orgs", post(rest::forgejo_org_create))
        .route("/api/forgejo/orgs/{org}", get(rest::forgejo_org))
        .route("/api/forgejo/orgs/{org}", patch(rest::forgejo_org_edit))
        .route("/api/forgejo/orgs/{org}", delete(rest::forgejo_org_delete))
        .route(
            "/api/forgejo/orgs/{org}/rename",
            post(rest::forgejo_org_rename),
        )
        .route(
            "/api/forgejo/orgs/{org}/members/{username}",
            delete(rest::forgejo_org_member_remove),
        )
        .route(
            "/api/forgejo/orgs/{org}/teams",
            post(rest::forgejo_team_create),
        )
        .route("/api/forgejo/teams/{id}", delete(rest::forgejo_team_delete))
        .route(
            "/api/forgejo/teams/{id}/members/{username}",
            put(rest::forgejo_team_member_add),
        )
        .route(
            "/api/forgejo/teams/{id}/members/{username}",
            delete(rest::forgejo_team_member_remove),
        )
        .route("/api/forgejo/repos", post(rest::forgejo_repo_create))
        .route(
            "/api/forgejo/repos/{owner}/{repo}",
            patch(rest::forgejo_repo_edit),
        )
        .route(
            "/api/forgejo/repos/{owner}/{repo}",
            delete(rest::forgejo_repo_delete),
        )
        .route(
            "/api/forgejo/repos/{owner}/{repo}/transfer",
            post(rest::forgejo_repo_transfer),
        )
        .route(
            "/api/forgejo/repos/{owner}/{repo}/fork",
            post(rest::forgejo_repo_fork),
        )
        .route(
            "/api/forgejo/repos/{owner}/{repo}/branches",
            post(rest::forgejo_branch_create),
        )
        .route(
            "/api/forgejo/repos/{owner}/{repo}/branches/{branch}",
            delete(rest::forgejo_branch_delete),
        )
        .route(
            "/api/forgejo/repos/{owner}/{repo}/collaborators/{username}",
            put(rest::forgejo_collaborator_add),
        )
        .route(
            "/api/forgejo/repos/{owner}/{repo}/collaborators/{username}",
            delete(rest::forgejo_collaborator_remove),
        )
        .route("/api/events", get(rest::events_stream))
        .route("/api/export", get(rest::export_memories))
        .route("/api/import", post(rest::import_memories))
        .route("/api/projects/{name}/summary", get(rest::project_summary))
        .route("/api/projects/{name}/cover", get(rest::project_cover))
        .route("/api/projects/{name}/rename", post(rest::project_rename))
        .route("/api/projects/{name}/archive", post(rest::project_archive))
        .route("/api/projects/{name}/restore", post(rest::project_restore))
        .route("/api/eras", get(rest::eras))
        .route("/api/eras", post(rest::era_save))
        .route("/api/eras/{id}", axum::routing::delete(rest::era_delete))
        .route("/api/events/feed", get(rest::events_feed))
        .route("/api/attention", get(rest::attention))
        .route("/api/archive", get(rest::archive_overview))
        .route("/api/memories/merge", post(rest::memory_merge))
        .route(
            "/api/memories/not-duplicate",
            post(rest::memory_not_duplicate),
        )
        .route("/api/memories/reviewed", post(rest::memory_reviewed))
        .route("/api/memories/{id}/similar", get(rest::memory_similar))
        .route("/api/rules", get(rest::rules_overview))
        .route("/api/rules/build", get(rest::rules_build))
        .route("/api/rules/{name}", get(rest::rules_part))
        .route("/api/rules/{name}", put(rest::rules_save))
        .route("/api/rules/{name}/revert", post(rest::rules_revert))
        .route("/mcp", post(mcp::endpoint))
        .fallback(rest::not_found)
        .with_state(state)
}

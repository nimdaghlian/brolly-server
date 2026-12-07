//! The service API: what an app in front of the instance (`FrontEnd`) needs
//! to run the account lifecycle — create, check a username, find by WebID,
//! check a password, delete, sign a just-made account in (ADR 0024) — and to
//! provision an agent's WebID for the `client_credentials` grant (ADR 0023).
//!
//! Under `/internal/v1/`, not `/api/`, which the Mastodon catch-all owns.
//! Apex-only (ADR 0009), and mounted only when `BROLLY_SERVICE_TOKEN` is set.
//! Every call carries `Authorization: Bearer <token>`. The header is parsed by
//! `extract::credential` in `brolly-identity`, the one place that parses
//! credentials (`tests/architecture.rs`); here the token is only hashed and
//! compared. No `Subject` is made: the caller is the front end, not a member.

use axum::Json;
use axum::Router;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use brolly_identity::db::{self, DbError, User};
use brolly_identity::subject::Credential;
use brolly_identity::{extract, routing, webid};
use serde::Deserialize;
use serde_json::json;

use crate::AppState;
use crate::admin::{AgentAccountError, create_agent_account};
use crate::auth::{
    Admission, RegistrationError, create_member, is_reserved_username, validate_username,
};
use crate::provision::AccountError;
use crate::ratelimit::{Gate, too_many};
use crate::solid_oidc::{LinkError, verify_webid};
use brolly_solid::oidc::store as solid_store;

/// How long a reset link works, and how soon another can be minted.
const RESET_TTL: time::Duration = time::Duration::hours(1);
const RESET_COOLDOWN: time::Duration = time::Duration::minutes(5);

/// How long a sign-in link works, and how new its account must be (ADR 0024):
/// the link is the first login of an account the front end just made.
const SIGN_IN_TTL: time::Duration = time::Duration::minutes(1);
const SIGN_IN_MAX_ACCOUNT_AGE: time::Duration = time::Duration::minutes(15);

/// The routes, guarded. Mounted by `app()` only when a token is configured.
pub fn routes(state: AppState) -> Router<AppState> {
    Router::new()
        .route(
            "/internal/v1/accounts",
            post(create_account).get(find_account),
        )
        .route("/internal/v1/accounts/{username}", delete(delete_account))
        .route(
            "/internal/v1/accounts/{username}/verify-password",
            post(verify_password),
        )
        .route(
            "/internal/v1/usernames/{username}",
            get(username_availability),
        )
        .route(
            "/internal/v1/accounts/{username}/sign-in-links",
            post(issue_sign_in_link),
        )
        .route("/internal/v1/password-resets", post(issue_password_reset))
        .route("/internal/v1/agents", post(create_agent))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            require_service,
        ))
        // Outermost, so a member's subdomain answers 404 before the token is
        // looked at: the API does not exist there.
        .layer(axum::middleware::from_fn_with_state(
            state,
            crate::solid_oidc::apex_only,
        ))
}

/// The front end's token, or 401.
async fn require_service(
    State(state): State<AppState>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let authorization = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok());
    // Comparing hashes, not tokens: the stored value is the hash, and a
    // timing difference in comparing two SHA-256 digests says nothing useful
    // about the token.
    let presented = match extract::credential(authorization, None) {
        Some(Credential::Bearer(token)) => Some(db::hash_secret(&token)),
        _ => None,
    };
    match (presented, state.front_end.service_token_hash.as_deref()) {
        (Some(presented), Some(expected)) if presented == expected => next.run(request).await,
        _ => (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer")],
            Json(json!({ "error": "unauthorized" })),
        )
            .into_response(),
    }
}

/// What the front end learns about an account.
fn account(user: &User, base_domain: &str) -> serde_json::Value {
    json!({
        "username": user.username,
        "email": user.email,
        "webId": webid::webid(&user.username, base_domain),
        "storage": routing::storage_root(&user.username, base_domain),
    })
}

fn validation(field: &str, reason: &str) -> Response {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(json!({ "error": "validation", "field": field, "reason": reason })),
    )
        .into_response()
}

/// A body axum could not read (not JSON, wrong content type, a field
/// missing) answers in the API's own shape, not axum's plain text, so the
/// front end can always parse the error.
fn unreadable(rejection: JsonRejection) -> Response {
    validation("body", &rejection.body_text())
}

fn conflict(error: &str) -> Response {
    (StatusCode::CONFLICT, Json(json!({ "error": error }))).into_response()
}

fn not_found() -> Response {
    (StatusCode::NOT_FOUND, Json(json!({ "error": "not_found" }))).into_response()
}

fn server_error() -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({ "error": "server_error" })),
    )
        .into_response()
}

#[derive(Deserialize)]
pub struct NewAccount {
    username: String,
    email: String,
    password: String,
}

/// `POST /internal/v1/accounts`
///
/// No invite (`Admission::Service`) and no `Signup` gate: the front end holds
/// the token, runs its own door, and sends every signup from the same few
/// addresses.
async fn create_account(
    State(state): State<AppState>,
    body: Result<Json<NewAccount>, JsonRejection>,
) -> Response {
    let body = match body {
        Ok(Json(body)) => body,
        Err(rejection) => return unreadable(rejection),
    };
    let email = body.email.trim();
    if email.is_empty() {
        return validation("email", "An email is required.");
    }
    match create_member(
        &state,
        &body.username,
        Some(email),
        &body.password,
        Admission::Service,
    )
    .await
    {
        Ok(user) => (
            StatusCode::CREATED,
            Json(account(&user, &state.base_domain)),
        )
            .into_response(),
        Err(RegistrationError::Username(reason)) => validation("username", &reason),
        Err(RegistrationError::PasswordShort) => {
            validation("password", "Use at least 12 characters.")
        }
        Err(RegistrationError::UsernameTaken) => conflict("username_taken"),
        Err(RegistrationError::EmailTaken) => conflict("email_taken"),
        // `Admission::Service` never asks for an invite, so this is a bug.
        Err(RegistrationError::InviteInvalid) | Err(RegistrationError::ServerError) => {
            server_error()
        }
    }
}

/// `GET /internal/v1/usernames/{username}`
async fn username_availability(
    State(state): State<AppState>,
    Path(username): Path<String>,
) -> Response {
    let body = if validate_username(&username).is_err() {
        let reason = if is_reserved_username(&username) {
            "reserved"
        } else {
            "invalid"
        };
        json!({ "available": false, "reason": reason })
    } else {
        match db::find_by_username(&state.pool, &username).await {
            Ok(Some(_)) => json!({ "available": false, "reason": "taken" }),
            Ok(None) => json!({ "available": true }),
            Err(e) => {
                tracing::error!(error = %e, "username lookup failed");
                return server_error();
            }
        }
    };
    Json(body).into_response()
}

#[derive(Deserialize)]
pub struct ByWebId {
    #[serde(rename = "webId")]
    web_id: String,
}

/// The username a WebID of this instance names, or `None` for anything that
/// is not exactly `webid::webid(username, base)`.
fn username_for_webid(web_id: &str, base_domain: &str) -> Option<String> {
    let url = url::Url::parse(web_id).ok()?;
    let username = extract::subdomain_user(url.host_str()?, base_domain)?;
    (webid::webid(&username, base_domain) == web_id).then_some(username)
}

/// `GET /internal/v1/accounts?webId=`
async fn find_account(State(state): State<AppState>, Query(query): Query<ByWebId>) -> Response {
    let Some(username) = username_for_webid(&query.web_id, &state.base_domain) else {
        return not_found();
    };
    match db::find_by_username(&state.pool, &username).await {
        Ok(Some(user)) => Json(account(&user, &state.base_domain)).into_response(),
        Ok(None) => not_found(),
        Err(e) => {
            tracing::error!(error = %e, "account lookup failed");
            server_error()
        }
    }
}

#[derive(Deserialize)]
pub struct PasswordCheck {
    password: String,
}

/// `POST /internal/v1/accounts/{username}/verify-password`
///
/// The front end's delete page asks for the password; this is that check.
/// Unknown members and wrong passwords answer alike (`db::authenticate`).
async fn verify_password(
    State(state): State<AppState>,
    Path(username): Path<String>,
    body: Result<Json<PasswordCheck>, JsonRejection>,
) -> Response {
    let body = match body {
        Ok(Json(body)) => body,
        Err(rejection) => return unreadable(rejection),
    };
    if let Err(wait) = state.limiter.check(
        Gate::ServicePassword,
        &format!("user:{}", username.to_lowercase()),
    ) {
        return too_many(wait);
    }
    match db::authenticate(&state.pool, &username, &body.password).await {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(DbError::BadCredentials) => (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "bad_credentials" })),
        )
            .into_response(),
        Err(e) => {
            tracing::error!(error = %e, "password check failed");
            server_error()
        }
    }
}

/// `DELETE /internal/v1/accounts/{username}`
async fn delete_account(State(state): State<AppState>, Path(username): Path<String>) -> Response {
    let user = match db::find_by_username(&state.pool, &username).await {
        Ok(Some(user)) => user,
        Ok(None) => return not_found(),
        Err(e) => {
            tracing::error!(error = %e, "account lookup failed before deletion");
            return server_error();
        }
    };
    match crate::provision::delete_account(&state.pool, &state.stores, &state.commits, &user).await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(_) => server_error(),
    }
}

#[derive(Deserialize)]
pub struct ResetRequest {
    email: String,
}

/// `POST /internal/v1/password-resets`
///
/// The front end emails the link; brolly sends no mail (spec D5). An unknown
/// or disabled email and a request inside the cooldown both answer `204`, so
/// the answer never says which addresses have accounts and the front end's
/// form cannot flood an inbox.
async fn issue_password_reset(
    State(state): State<AppState>,
    body: Result<Json<ResetRequest>, JsonRejection>,
) -> Response {
    let body = match body {
        Ok(Json(body)) => body,
        Err(rejection) => return unreadable(rejection),
    };
    let user = match db::find_by_email(&state.pool, body.email.trim()).await {
        Ok(Some(user)) if user.status == "active" => user,
        Ok(_) => return StatusCode::NO_CONTENT.into_response(),
        Err(e) => {
            tracing::error!(error = %e, "email lookup failed for a password reset");
            return server_error();
        }
    };
    match db::issue_password_reset(&state.pool, user.id, RESET_TTL, RESET_COOLDOWN).await {
        Ok(Some((token, expires_at))) => {
            let mut reset_url =
                match url::Url::parse(&format!("https://{}/reset", state.base_domain)) {
                    Ok(url) => url,
                    Err(e) => {
                        tracing::error!(error = %e, "the reset URL does not parse");
                        return server_error();
                    }
                };
            reset_url.query_pairs_mut().append_pair("token", &token);
            let expires_at = expires_at
                .format(&time::format_description::well_known::Rfc3339)
                .unwrap_or_default();
            (
                StatusCode::CREATED,
                Json(json!({ "resetUrl": reset_url.as_str(), "expiresAt": expires_at })),
            )
                .into_response()
        }
        Ok(None) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => {
            tracing::error!(error = %e, user = %user.id, "minting a reset link failed");
            server_error()
        }
    }
}

#[derive(Deserialize, Default)]
pub struct SignInRequest {
    /// Where the browser goes once signed in: an absolute `http(s)` URL (the
    /// front end's own page, which then starts its login) or a path here.
    next: Option<String>,
}

/// A sign-in link's `next`: a path on this host, or an absolute `http(s)` URL
/// with no credentials in it. The front end names it, holding the token.
fn sign_in_next(next: &str) -> Result<String, &'static str> {
    if next.len() > 2048 {
        return Err("next is too long.");
    }
    if next.starts_with('/') && !next.starts_with("//") {
        return if next.chars().any(|c| c.is_ascii_control() || c == '\\') {
            Err("next must be a path on this instance or an http(s) URL.")
        } else {
            Ok(next.to_string())
        };
    }
    match url::Url::parse(next) {
        Ok(url)
            if matches!(url.scheme(), "https" | "http")
                && url.username().is_empty()
                && url.password().is_none()
                && url.host().is_some() =>
        {
            Ok(url.into())
        }
        _ => Err("next must be a path on this instance or an http(s) URL."),
    }
}

/// `POST /internal/v1/accounts/{username}/sign-in-links`
///
/// A one-minute, single-use link that signs a just-made account in (ADR 0024):
/// the front end creates the account, mints this, and sends the browser to it,
/// so the member's first login needs no second password. Only for an account
/// made in the last fifteen minutes (`409 account_not_new` otherwise): the
/// service token makes accounts, and this keeps it from becoming a way into
/// anyone's established one.
async fn issue_sign_in_link(
    State(state): State<AppState>,
    Path(username): Path<String>,
    body: axum::body::Bytes,
) -> Response {
    // The body is optional: none at all means no `next`.
    let body = if body.iter().all(u8::is_ascii_whitespace) {
        SignInRequest::default()
    } else {
        match serde_json::from_slice::<SignInRequest>(&body) {
            Ok(body) => body,
            Err(e) => return validation("body", &e.to_string()),
        }
    };
    let next = match body.next.as_deref().map(sign_in_next).transpose() {
        Ok(next) => next,
        Err(reason) => return validation("next", reason),
    };
    let user = match db::find_by_username(&state.pool, &username).await {
        Ok(Some(user)) if user.status == "active" => user,
        Ok(_) => return not_found(),
        Err(e) => {
            tracing::error!(error = %e, "account lookup failed for a sign-in link");
            return server_error();
        }
    };
    match db::issue_sign_in_link(
        &state.pool,
        user.id,
        next.as_deref(),
        SIGN_IN_TTL,
        SIGN_IN_MAX_ACCOUNT_AGE,
    )
    .await
    {
        Ok(Some((token, expires_at))) => {
            let mut link = match url::Url::parse(&format!("https://{}/sign-in", state.base_domain))
            {
                Ok(url) => url,
                Err(e) => {
                    tracing::error!(error = %e, "the sign-in URL does not parse");
                    return server_error();
                }
            };
            link.query_pairs_mut().append_pair("token", &token);
            let expires_at = expires_at
                .format(&time::format_description::well_known::Rfc3339)
                .unwrap_or_default();
            (
                StatusCode::CREATED,
                [(header::CACHE_CONTROL, "no-store")],
                Json(json!({ "signInUrl": link.as_str(), "expiresAt": expires_at })),
            )
                .into_response()
        }
        Ok(None) => (
            StatusCode::CONFLICT,
            Json(json!({
                "error": "account_not_new",
                "reason": "Sign-in links are only for an account made in the last fifteen minutes."
            })),
        )
            .into_response(),
        Err(e) => {
            tracing::error!(error = %e, user = %user.id, "minting a sign-in link failed");
            server_error()
        }
    }
}

#[derive(Deserialize)]
pub struct NewAgent {
    username: String,
    #[serde(rename = "webId")]
    web_id: String,
}

/// `POST /internal/v1/agents` (ADR 0023)
///
/// The console's three agent steps in one call: the service account, the
/// WebID's link, and a credential pair. Each is the console's own function —
/// `create_agent_account`, `verify_webid` and the link write `link_webid`
/// makes, `issue_client_credentials` — so the two surfaces cannot disagree
/// about what an agent is. The secret rides this response once and never a
/// log line; every answer is `no-store`, as the console's are.
async fn create_agent(
    State(state): State<AppState>,
    body: Result<Json<NewAgent>, JsonRejection>,
) -> Response {
    let mut response = provision_agent(&state, body).await;
    let headers = response.headers_mut();
    headers.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    headers.insert(header::PRAGMA, header::HeaderValue::from_static("no-cache"));
    response
}

async fn provision_agent(
    state: &AppState,
    body: Result<Json<NewAgent>, JsonRejection>,
) -> Response {
    let body = match body {
        Ok(Json(body)) => body,
        Err(rejection) => return unreadable(rejection),
    };
    let username = body.username.trim();
    let web_id = body.web_id.trim();

    // Everything that can refuse without the network or a write, first.
    if let Err(reason) = validate_username(username) {
        return validation("username", reason);
    }
    match db::find_by_username(&state.pool, username).await {
        Ok(Some(_)) => return conflict("username_taken"),
        Ok(None) => {}
        Err(e) => {
            tracing::error!(error = %e, "username lookup failed before an agent");
            return server_error();
        }
    }
    match solid_store::webid_link_owner(&state.pool, web_id).await {
        Ok(Some(_)) => return conflict("webid_linked"),
        Ok(None) => {}
        Err(e) => {
            tracing::error!(error = %e, "link lookup failed before an agent");
            return server_error();
        }
    }

    // The WebID vouches for this issuer before any account exists, so a
    // refusal leaves nothing behind.
    match verify_webid(state.webid_documents.as_ref(), &state.base_domain, web_id).await {
        Ok(()) => {}
        Err(e @ (LinkError::NotAnHttpsUrl | LinkError::LocalWebid)) => {
            return validation("webId", &e.to_string());
        }
        Err(e @ (LinkError::Dereference(_) | LinkError::NotOurIssuer)) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({ "error": "webid_unverified", "reason": e.to_string() })),
            )
                .into_response();
        }
        Err(LinkError::Db(e)) => {
            tracing::error!(error = %e, "verifying a WebID touched the database and failed");
            return server_error();
        }
    }

    let user = match create_agent_account(state, username, None).await {
        Ok((user, _password)) => user,
        Err(AgentAccountError::Handle(reason)) => return validation("username", reason),
        Err(AgentAccountError::Account(AccountError::UsernameTaken)) => {
            return conflict("username_taken");
        }
        Err(AgentAccountError::Account(e)) => {
            tracing::error!(error = %e, "an agent's account could not be created");
            return server_error();
        }
    };

    // From here a refusal undoes the account, so a retry starts clean.
    match solid_store::link_webid(&state.pool, user.id, web_id).await {
        Ok(solid_store::Linked::Now | solid_store::Linked::Already) => {}
        Ok(solid_store::Linked::AnotherAccount) => {
            undo(state, &user).await;
            return conflict("webid_linked");
        }
        Err(e) => {
            tracing::error!(error = %e, "an agent's WebID could not be linked");
            undo(state, &user).await;
            return server_error();
        }
    }
    match solid_store::issue_client_credentials(&state.pool, web_id).await {
        Ok((client_id, client_secret)) => {
            // The id is public; the secret never rides a log line.
            tracing::info!(
                username,
                webid = web_id,
                credential = %client_id,
                "agent provisioned by the service"
            );
            (
                StatusCode::CREATED,
                Json(json!({
                    "username": user.username,
                    "webId": web_id,
                    "clientId": client_id,
                    "clientSecret": client_secret,
                })),
            )
                .into_response()
        }
        Err(e) => {
            tracing::error!(error = %e, "an agent's credentials could not be minted");
            undo(state, &user).await;
            server_error()
        }
    }
}

/// Remove an agent account this call created, after a later step failed.
/// The link and any credentials cascade with it.
async fn undo(state: &AppState, user: &User) {
    if crate::provision::delete_account(&state.pool, &state.stores, &state.commits, user)
        .await
        .is_err()
    {
        tracing::error!(user = %user.id, "an agent account was left behind by a failed provisioning");
    }
}

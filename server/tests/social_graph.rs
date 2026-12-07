//! The social graph (BR1–BR6 of the Tasks app's People spec): one Solid
//! sign-in on the social surface, the Follow → Accept lifecycle, the
//! Mastodon endpoints over it, and the WebID ↔ actor link.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// Helpers land before the tests that first use them.
#![allow(dead_code)]

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use brolly_identity::db;
use brolly_server::{AppState, app};
use brolly_store::StoreManager;
use http_body_util::BodyExt;
use p256::ecdsa::SigningKey;
use p256::ecdsa::signature::Signer;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tower::ServiceExt;
use uuid::Uuid;

const BASE: &str = "brolly.test";
const PASSWORD: &str = "correct-horse-battery-staple";

struct Harness {
    db: brolly_test_support::TestDb,
    _dir: tempfile::TempDir,
    router: axum::Router,
    /// The state the router was built with, so a test can call
    /// `outbox::deliver` directly, the way a future caller might.
    state: AppState,
    stores: std::sync::Arc<StoreManager>,
    ids: std::collections::HashMap<String, Uuid>,
}

async fn harness() -> Harness {
    let db = brolly_test_support::postgres().await;
    db::MIGRATOR.run(&db.pool).await.expect("migrations");
    let dir = tempfile::tempdir().unwrap();
    let stores = std::sync::Arc::new(StoreManager::open(dir.path(), 8, 60).unwrap());

    let mut ids = std::collections::HashMap::new();
    for name in ["alice", "bob", "mallory"] {
        let user = db::create_user(&db.pool, name, None, PASSWORD, "member")
            .await
            .unwrap();
        let pod = stores.pod(user.id).unwrap();
        // The real provisioning, so each member has the root ACL an attack
        // would aim at.
        brolly_server::provision::pod(&pod, name, BASE).unwrap();
        ids.insert(name.to_string(), user.id);
    }

    let state = AppState {
        pool: db.pool.clone(),
        base_domain: BASE.into(),
        instance_name: BASE.to_string(),
        instance_description: "A private community server.".to_string(),
        source_url: brolly_server::SOURCE_URL_DEFAULT.to_string(),
        terms_url: None,
        privacy_url: None,
        theme_css: false,
        public_registration: false,
        front_end: brolly_server::FrontEnd::default(),
        limiter: std::sync::Arc::new(brolly_server::ratelimit::Limiter::new()),
        www_redirect: None,
        max_upload_bytes: brolly_domain::media::MAX_UPLOAD_BYTES,
        pod_quota_bytes: brolly_domain::media::DEFAULT_POD_QUOTA_BYTES,
        stores: std::sync::Arc::clone(&stores),
        provider_key: std::sync::Arc::new(
            brolly_solid::oidc::store::load_or_create_key(&db.pool)
                .await
                .expect("provider key"),
        ),
        instance_actor: std::sync::Arc::new(
            brolly_identity::instance::load_or_create(&db.pool, brolly_activitypub::keys::generate)
                .await
                .expect("instance actor"),
        ),
        dpop_nonce_secret: [0x42; 64],
        commits: tokio::sync::broadcast::channel(64).0,
        plc_client: None,
        appview: None,
        clients: std::sync::Arc::new(brolly_server::client_metadata::StaticClients::default()),
        client_jwks: std::sync::Arc::new(brolly_server::client_metadata::StaticDocuments::default()),
        solid_clients: std::sync::Arc::new(
            brolly_server::client_metadata::StaticClientDocuments::default(),
        ),
        // The remote path's lookups (spec 6, H5): empty here, as a fetch
        // that finds nothing would be — these tests never leave the
        // instance.
        issuer_discovery: std::sync::Arc::new(
            brolly_server::client_metadata::StaticDocuments::default(),
        ),
        issuer_jwks: std::sync::Arc::new(brolly_server::client_metadata::StaticDocuments::default()),
        webid_documents: std::sync::Arc::new(
            brolly_server::client_metadata::StaticDocuments::default(),
        ),
    };
    let router = app(state.clone(), "server/static");

    Harness {
        db,
        _dir: dir,
        router,
        state,
        stores,
        ids,
    }
}

impl Harness {
    async fn login(&self, username: &str) -> String {
        let response = self
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/login")
                    .header(header::HOST, BASE)
                    .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                    .body(Body::from(format!(
                        "username={username}&password={PASSWORD}"
                    )))
                    .unwrap(),
            )
            .await
            .unwrap();
        response
            .headers()
            .get(header::SET_COOKIE)
            .expect("session")
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string()
    }

    /// Publish through the member's outbox — the publication surface (ADR 0012).
    async fn publish(&self, username: &str, cookie: &str, activity: &Value) -> (StatusCode, Value) {
        let response = self
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/outbox")
                    .header(header::HOST, format!("{username}.{BASE}"))
                    .header(header::CONTENT_TYPE, "application/activity+json")
                    .header(header::COOKIE, cookie)
                    .body(Body::from(activity.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let body =
            String::from_utf8_lossy(&response.into_body().collect().await.unwrap().to_bytes())
                .to_string();
        let value = serde_json::from_str(&body).unwrap_or(Value::String(body));
        (status, value)
    }

    async fn user(&self, username: &str) -> db::User {
        db::find_by_username(&self.db.pool, username)
            .await
            .unwrap()
            .unwrap()
    }

    fn pod(&self, username: &str) -> std::sync::Arc<brolly_store::resources::Pod> {
        self.stores.pod(self.ids[username]).unwrap()
    }
}

fn actor(username: &str) -> String {
    format!("https://{username}.{BASE}/actor")
}

fn inbox_of(username: &str) -> String {
    format!("https://{username}.{BASE}/inbox")
}

/// One client key per test run; the token is bound to it.
fn client_key() -> SigningKey {
    SigningKey::from_slice(&[9u8; 32]).unwrap()
}

fn jkt(key: &SigningKey) -> String {
    let sec1 = key.verifying_key().to_sec1_bytes();
    brolly_identity::dpop::thumbprint(&brolly_identity::dpop::PublicJwk {
        kty: "EC".into(),
        crv: "P-256".into(),
        x: B64.encode(&sec1[1..33]),
        y: B64.encode(&sec1[33..65]),
    })
}

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// A DPoP proof, as `solid_token_access.rs` builds one.
fn dpop_proof(key: &SigningKey, method: &str, url: &str, ath: Option<&str>) -> String {
    let sec1 = key.verifying_key().to_sec1_bytes();
    let header = json!({
        "alg": "ES256", "typ": "dpop+jwt",
        "jwk": {"kty": "EC", "crv": "P-256", "x": B64.encode(&sec1[1..33]), "y": B64.encode(&sec1[33..65])},
    });
    let mut claims =
        json!({"htm": method, "htu": url, "jti": Uuid::new_v4().to_string(), "iat": now()});
    if let Some(ath) = ath {
        claims["ath"] = json!(ath);
    }
    let signed = format!(
        "{}.{}",
        B64.encode(serde_json::to_vec(&header).unwrap()),
        B64.encode(serde_json::to_vec(&claims).unwrap())
    );
    let signature: p256::ecdsa::Signature = key.sign(signed.as_bytes());
    format!("{signed}.{}", B64.encode(signature.to_bytes()))
}

impl Harness {
    /// A Solid access token our issuer minted for `webid`, bound to `client_key()`.
    fn solid_token(&self, webid: &str) -> String {
        brolly_solid::oidc::tokens::issue_access(
            &self.state.provider_key,
            &format!("https://{BASE}"),
            webid,
            "https://tasks.example/client",
            "openid webid offline_access",
            &jkt(&client_key()),
            now(),
        )
        .unwrap()
    }

    /// Call the Mastodon API on the apex as `username`, with a Solid token and its proof.
    async fn api(
        &self,
        method: &str,
        path_and_query: &str,
        username: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value, axum::http::HeaderMap) {
        let token = self.solid_token(&brolly_identity::webid::webid(username, BASE));
        let path = path_and_query.split('?').next().unwrap();
        let url = format!("https://{BASE}{path}");
        let proof = dpop_proof(
            &client_key(),
            method,
            &url,
            Some(&B64.encode(Sha256::digest(token.as_bytes()))),
        );
        let mut request = Request::builder()
            .method(method)
            .uri(path_and_query)
            .header(header::HOST, BASE)
            .header(header::AUTHORIZATION, format!("DPoP {token}"))
            .header("dpop", proof);
        let body = match body {
            Some(json) => {
                request = request.header(header::CONTENT_TYPE, "application/json");
                Body::from(json.to_string())
            }
            None => Body::empty(),
        };
        let response = self
            .router
            .clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let value = serde_json::from_slice(&bytes)
            .unwrap_or(Value::String(String::from_utf8_lossy(&bytes).into()));
        (status, value, headers)
    }

    fn account_id(&self, username: &str) -> String {
        brolly_mastodon::translate::encode_account_id(self.ids[username])
    }

    /// Lock or unlock a member's account, as the profile form would.
    fn set_locked(&self, username: &str, locked: bool) {
        let webid = brolly_identity::webid::webid(username, BASE);
        let document = brolly_identity::webid::profile_document(username, BASE);
        self.pod(username)
            .write(|w| {
                let mut profile = brolly_solid::profile::read(&*w, &webid, &document);
                profile.locked = locked;
                brolly_solid::profile::write(w, &webid, &document, &profile)
            })
            .unwrap();
    }
}

#[tokio::test]
async fn the_harness_signs_alice_in_with_a_solid_session() {
    let h = harness().await;
    let (status, body) = h
        .publish(
            "alice",
            &h.login("alice").await,
            &json!({"type": "Note", "content": "hi"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

// --- BR1: one sign-in -------------------------------------------------------

#[tokio::test]
async fn a_solid_session_works_on_the_mastodon_api() {
    let h = harness().await;
    let (status, body, _) = h
        .api("GET", "/api/v1/accounts/verify_credentials", "alice", None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["username"], "alice");
}

#[tokio::test]
async fn a_solid_token_without_its_proof_is_refused() {
    let h = harness().await;
    let token = h.solid_token(&brolly_identity::webid::webid("alice", BASE));
    let response = h
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v1/accounts/verify_credentials")
                .header(header::HOST, BASE)
                .header(header::AUTHORIZATION, format!("DPoP {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_solid_token_for_a_webid_we_do_not_host_is_refused() {
    let h = harness().await;
    let token = h.solid_token("https://elsewhere.example/carol#me");
    let url = format!("https://{BASE}/api/v1/accounts/verify_credentials");
    let proof = dpop_proof(
        &client_key(),
        "GET",
        &url,
        Some(&B64.encode(Sha256::digest(token.as_bytes()))),
    );
    let response = h
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v1/accounts/verify_credentials")
                .header(header::HOST, BASE)
                .header(header::AUTHORIZATION, format!("DPoP {token}"))
                .header("dpop", proof)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        response.status(),
        StatusCode::UNAUTHORIZED,
        "only a local member may act socially"
    );
}

impl Harness {
    /// POST to a member's outbox with a Solid session.
    async fn publish_solid(
        &self,
        username: &str,
        as_user: &str,
        activity: &Value,
    ) -> (StatusCode, Value) {
        let token = self.solid_token(&brolly_identity::webid::webid(as_user, BASE));
        let url = format!("https://{username}.{BASE}/outbox");
        let proof = dpop_proof(
            &client_key(),
            "POST",
            &url,
            Some(&B64.encode(Sha256::digest(token.as_bytes()))),
        );
        let response = self
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/outbox")
                    .header(header::HOST, format!("{username}.{BASE}"))
                    .header(header::CONTENT_TYPE, "application/activity+json")
                    .header(header::AUTHORIZATION, format!("DPoP {token}"))
                    .header("dpop", proof)
                    .body(Body::from(activity.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes)
                .unwrap_or(Value::String(String::from_utf8_lossy(&bytes).into())),
        )
    }
}

#[tokio::test]
async fn a_solid_session_publishes_to_its_own_outbox() {
    let h = harness().await;
    let (status, body) = h
        .publish_solid("alice", "alice", &json!({"type": "Note", "content": "hi"}))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

#[tokio::test]
async fn a_solid_session_cannot_publish_to_someone_elses_outbox() {
    let h = harness().await;
    let (status, _) = h
        .publish_solid(
            "alice",
            "mallory",
            &json!({"type": "Note", "content": "hi"}),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

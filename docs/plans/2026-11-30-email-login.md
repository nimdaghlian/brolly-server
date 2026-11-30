# Email Login Implementation Plan

<!-- doc-paths: skip -->
<!-- The plan names files, a migration and functions it creates, and a path in
     another repository, so not every path it cites resolves until it's
     implemented. -->

> **For agentic workers:** REQUIRED: Use superpowers:subagent-driven-development (if subagents available) or superpowers:executing-plans to implement this plan. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A visitor logs in to a Solid app with just an email — a link or a typed code, finished in the tab that started it — and a new email gets an account, WebID and pod on first confirmation.

**Architecture:** A confirmed email becomes an ordinary brolly session; OAuth is untouched. A pending login is a short-lived Postgres row (`email_logins`) bound to the starting browser by a `__Host-` cookie; the link page, the typed code and the waiting tab's poll all move that row through `pending → confirmed → finished`, and `finish` finds or provisions the account, sets the session cookie and redirects back to the exact authorize request. Mail goes out over SMTP (`lettre`) from a spawned task. Everything is dormant until `BROLLY_SMTP_URL` is set, so every chunk ships to `main` deployable and off.

**Tech Stack:** Rust, axum 0.8, askama 0.14, sqlx 0.8 (Postgres), lettre 0.11 (SMTP, rustls/ring), `time` 0.3. Tests: `cargo test`, which provisions Postgres via testcontainers.

**Spec:** `docs/specs/2026-11-30-email-login.md` — read it first; every H-number below refers to it.

**House rules that bite here:**
- Library crates deny `unwrap`/`expect`/`panic`/`println!` (workspace clippy lints). Integration test files opt out with `#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]` at the top; a library crate's in-file `mod tests` is covered by the crate-level `#![cfg_attr(test, allow(…))]` in its `lib.rs` — do not add a second attribute.
- No HTML via `format!`; one stylesheet; no literal colours outside `tokens.css`; every page one `h1` and a `<main>`; every form control labelled; every `method="post"` form's action listed in `SAME_ORIGIN_FORMS`. `server/tests/ui_invariants.rs` enforces these — run it after every template change.
- The door's pages extend `server/templates/auth.html`'s look (`base.html`, `.door`, `.stack-form`); copy is never product copy (memory: brolly-server ships unbranded — the instance is named only through `BROLLY_INSTANCE_NAME`).
- Trunk-based: commit straight to `main`, **push after every commit**, every commit green and deployable. Email login stays off in every deployment until an operator sets `BROLLY_SMTP_URL`; that is this feature's dormant gate, so no extra constant is needed.
- **The working tree may hold unrelated uncommitted work** (at plan time: `server/src/xrpc.rs`, `server/tests/xrpc.rs` and three docs). Never `git add -A`, `git add .`, `git stash` or `git checkout --` a file you did not change. Stage only the files each task names. Where a task must touch a file that also carries unrelated hunks (`server/tests/xrpc.rs` gains an `AppState` field in Task 1.3), stage only your hunks: `git diff -- <file> > /tmp/p.patch`, delete the unrelated hunks, `git apply --cached --check /tmp/p.patch && git apply --cached /tmp/p.patch`. After committing, `git diff --stat` must still show the unrelated work.
- Pre-commit (lefthook) runs `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `./tools/check-doc-paths.sh`. Run them yourself first.
- Tests need Docker: `export DOCKER_HOST=unix://$HOME/.orbstack/run/docker.sock` before `cargo test`. Run the full suite with `--no-fail-fast`; `PoolTimedOut` and the blob-quota test are known flakes — rerun the single failing test before believing a failure.
- Gate shell chains on cargo's own exit status: `cargo test … > /tmp/x.log 2>&1 && …`, never `cargo test … | grep … && …`.
- Commit messages: conventional prefix (`feat(email-login): …`, `refactor(provision): …`), a body that says why, and the trailer `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

---

## File map

| File | Responsibility | Chunk |
|---|---|---|
| `server/src/mailer.rs` (new) | `Mailer` (SMTP / log / capture), `Message`, `Outbox`, `MailError`, parsing `BROLLY_SMTP_URL` | 1 |
| `server/src/email_login/mod.rs` (new) | `EmailLogin` config (`from_env`), `routes()`, the shared request plumbing (cookie, row lookup, locale) | 1 (config), 3 (routes) |
| `server/src/email_login/pages.rs` (new) | askama page structs and the email's text/HTML templates' structs | 3 |
| `server/src/email_login/flow.rs` (new) | handlers: start, wait, status, code, resend, link GET/POST, finish, claim | 3, 4 |
| `server/src/email_login/account.rs` | finish's account resolution (`Resolved`, `resolve`): known / unverified / new, provisioning call, `EmailTaken` fallback | 3, 4, 5 |
| `server/src/email_login/username.rs` (new) | pure username derivation from an email | 5 |
| `server/src/email_login/locale.rs` (new) | `Locale` (`En`, `Nl`), negotiation, the message catalogue | 3 |
| `server/static/email-login.js` (new) | the waiting page's 2-second poll; submits the finish form on `confirmed`, shows "finished elsewhere" on `finished` | 3 |
| `server/templates/email_login/*` (new) | `wait.html`, `link.html`, `notice.html` (done / expired / disabled / finished elsewhere), `claim.html`, `retry.html`, `message.txt`, `_message.html` | 3, 4, 5 |
| `identity/src/email_logins.rs` (new) | every query on `email_logins` | 3 |
| `identity/src/extract.rs` | `cookie_value(name, fields)` generalised from `session_token`; `EMAIL_LOGIN_COOKIE` | 3 |
| `identity/src/db.rs` | `create_passwordless_user`; `Option<String>` hash decoding in `authenticate`, `verify_primary_password`, `change_password`; `mark_email_verified`; `unlink_email` | 2, 4 |
| `migrations/20261130000001_identity_passwordless.sql` (new) | `users.password_hash` nullable | 2 |
| `migrations/20261130000002_identity_email_logins.sql` (new) | the `email_logins` table | 3 |
| `server/src/provision.rs` | `account(…, password: Option<&str>, …, commits)`; `ProvisionStage` error from `atproto_identity`; cleanup on partial failure | 2 |
| `server/src/ratelimit.rs` | gates `EmailSendAddress`, `EmailSendIp`, `EmailSendInstance`, `EmailCodeAddress`; `Limiter::check_with`, `Limiter::peek` | 6 |
| `server/src/solid_oidc.rs` | `login_hint`, `ui_locales` on `AuthorizeParams` and in `authorize_target`; the trigger (H1) | 7 |
| `server/src/auth.rs` | "Log in with email" on `/login`; `session_cookie` → `pub(crate)` | 3 (visibility), 7 (form) |
| `server/src/lib.rs` | `AppState.email_login`; routes; `SAME_ORIGIN_FORMS` entries | 1, 3 |
| `server/src/main.rs` | `EmailLogin::from_env()`; the sweep task | 1, 3 |
| `server/tests/email_login.rs` (new) | every flow test | 3–7 |
| `server/tests/email_login_contract.rs` (new) | the contract test: solid-site-session's script, request for request | 8 |
| `docker-compose.yml`, `docs/deploying.md`, `docs/running-locally.md`, `docs/specs/2026-09-17-interop-roadmap.md` | Mailpit; the four variables; the roadmap line | 1, 8 |

## Shared interfaces

Every chunk codes against these. A chunk that needs to change one says so in its first task and updates this section in the same commit.

```rust
// server/src/mailer.rs
pub struct Message { pub to: String, pub subject: String, pub text: String, pub html: String }
#[derive(Debug)] pub struct MailError(pub String);           // Display: the reason
#[derive(Clone, Default)] pub struct Outbox(Arc<Mutex<Vec<Message>>>);
impl Outbox {
    pub fn messages(&self) -> Vec<Message>;                  // a snapshot (Message: Clone)
    pub async fn wait_for(&self, n: usize) -> Vec<Message>;  // polls every 10 ms, panics-free: returns what it has after 5 s
}
#[derive(Clone)] pub enum Mailer { Smtp(Arc<lettre::AsyncSmtpTransport<lettre::Tokio1Executor>>), Log, Capture(Outbox) }
impl Mailer {
    pub fn from_url(url: &str) -> Result<Mailer, String>;    // "log:" | "smtp://…" | "smtps://…"
    pub async fn send(&self, from: &lettre::message::Mailbox, message: Message) -> Result<(), MailError>;
}

// server/src/email_login/mod.rs
pub struct EmailLogin {
    pub mailer: Mailer,
    pub from: lettre::message::Mailbox,
    pub signup: bool,          // BROLLY_EMAIL_SIGNUP
    pub hourly_limit: u32,     // BROLLY_EMAIL_HOURLY_LIMIT, default 200
}
impl EmailLogin {
    pub fn from_env() -> Result<Option<EmailLogin>, String>; // None when BROLLY_SMTP_URL is unset or empty
    pub fn from_vars(lookup: impl Fn(&str) -> Option<String>) -> Result<Option<EmailLogin>, String>; // from_env's testable core
    pub fn capture(signup: bool) -> (EmailLogin, Outbox);    // tests: from "login@brolly.test", hourly_limit 200
}
pub fn routes() -> axum::Router<AppState>;                   // chunk 3; merged into the door group

// server/src/lib.rs — one new field, `None` everywhere except a configured deployment
pub email_login: Option<std::sync::Arc<email_login::EmailLogin>>,

// server/src/email_login/locale.rs
#[derive(Clone, Copy, PartialEq, Eq, Debug)] pub enum Locale { En, Nl }
impl Locale {
    pub fn negotiate(ui_locales: Option<&str>, accept_language: Option<&str>) -> Locale;
    pub fn tag(self) -> &'static str;                        // "en" | "nl"
    pub fn from_tag(tag: &str) -> Locale;                    // unknown → En
    pub fn text(self) -> &'static Text;                      // the catalogue
}
pub struct Text { /* one &'static str field per string; chunk 3 defines them */ }

// identity/src/extract.rs
pub const EMAIL_LOGIN_COOKIE: &str = "__Host-brolly_email_login";
pub fn cookie_value<'a>(name: &str, cookie_fields: impl IntoIterator<Item = &'a [u8]>) -> Option<String>;
// session_token(fields) becomes cookie_value(SESSION_COOKIE, fields)

// identity/src/email_logins.rs
pub struct PendingLogin {
    pub id: Uuid, pub browser_hash: String, pub match_number: i16, pub match_attempts: i16,
    pub code_attempts: i16, pub email: Option<String>, pub return_to: String,
    pub site: Option<String>, pub locale: String,
    pub expires_at: time::OffsetDateTime,
    pub confirmed_at: Option<time::OffsetDateTime>, pub finished_at: Option<time::OffsetDateTime>,
}
pub enum State { Pending, Confirmed, Finished, Expired }   // derived: expires_at <= now → Expired first
impl PendingLogin { pub fn state(&self, now: time::OffsetDateTime) -> State; }
pub struct Started { pub id: Uuid, pub browser_secret: String, pub link_token: String, pub code: String, pub match_number: i16 }
pub async fn start(pool, email: &str, return_to: &str, site: Option<&str>, locale: &str) -> Result<Started, DbError>;
pub async fn by_browser(pool, browser_secret: &str) -> Result<Option<PendingLogin>, DbError>;
pub async fn by_link(pool, link_token: &str) -> Result<Option<PendingLogin>, DbError>;
pub async fn reissue(pool, id: Uuid) -> Result<Option<(String /*link*/, String /*code*/)>, DbError>; // unconfirmed rows only
pub async fn confirm(pool, id: Uuid) -> Result<bool, DbError>;               // false: not pending (already confirmed/finished/expired)
pub async fn try_code(pool, id: Uuid, code: &str) -> Result<CodeResult, DbError>;   // Right | Wrong | Dead (fifth wrong expires the row)
pub async fn try_match(pool, id: Uuid, number: i16) -> Result<MatchResult, DbError>; // Right | Wrong | Dead (third wrong expires the row)
pub async fn claim(pool, id: Uuid) -> Result<Option<String>, DbError>;             // confirmed → claimed (finished_at set), returns the email; None: not claimable
pub async fn confirm_and_claim(pool, id: Uuid) -> Result<Option<String>, DbError>; // pending → confirmed + claimed in one statement (same-browser link)
pub async fn release(pool, id: Uuid) -> Result<(), DbError>;                      // un-claim while the email is still there (work after a claim failed)
pub async fn complete(pool, id: Uuid) -> Result<(), DbError>;                     // the login succeeded: NULL the email
pub async fn sweep(pool) -> Result<u64, DbError>;                           // DELETE WHERE expires_at <= now()
pub fn hash_code(id: Uuid, code: &str) -> String;                           // db::hash_secret(&format!("{id}:{code}"))

// identity/src/db.rs
pub async fn create_passwordless_user(pool, username: &str, email: &str, role: &str) -> Result<User, DbError>; // email_verified = true
pub async fn mark_email_verified(pool, user_id: Uuid) -> Result<(), DbError>;
pub async fn unlink_email(pool, user_id: Uuid) -> Result<(), DbError>;     // email = NULL, email_verified = false

// server/src/provision.rs
pub struct NewAccount<'a> {
    pub username: &'a str, pub email: Option<&'a str>,
    pub password: Option<&'a str>,   // None: passwordless, email verified (requires email: Some)
    pub role: &'a str,
}
pub async fn account(
    pool: &PgPool, stores: &brolly_store::StoreManager,
    commits: &tokio::sync::broadcast::Sender<brolly_atproto::firehose::Event>,
    new: NewAccount<'_>, base_domain: &str, plc_client: Option<&reqwest::Client>,
) -> Result<(db::User, Option<brolly_atproto::firehose::IdentityEvent>), AccountError>;
// AccountError: UsernameTaken | EmailTaken | Db(DbError) | Pod(StoreError) | Passwordless
// A failure after the row exists has already been undone (no row, no pod, tombstone if announced).
// atproto_identity -> Result<AtprotoIdentity, IdentityFailed { stage: NothingLogged | IdentityLogged | Submitted, did, error }>
// (three callers: auth.rs — which the service API shares — admin.rs, bin/admin.rs)

// server/src/ratelimit.rs
Gate::EmailSendAddress   // 3, then 1 / 5 min      key "email:<lowercased>"
Gate::EmailSendIp        // 10, then 1 / 3 min     key "addr:<client>"
Gate::EmailSendInstance  // burst = EmailLogin.hourly_limit, refill 3600 s / hourly_limit; key "instance"; via check_with
Gate::EmailCodeAddress   // 10, then 1 / 2.4 h     key "email:<lowercased>"
impl Limiter {
    pub fn check_with(&self, gate: Gate, key: &str, burst: u32, refill: Duration) -> Result<(), Duration>;
    pub fn peek(&self, gate: Gate, key: &str) -> bool;       // would one token be available, without spending it
}

// server/src/auth.rs
pub(crate) fn session_cookie(token: String) -> Cookie<'static>;   // was private
pub(crate) fn safe_next(next: Option<&str>) -> Option<&str>;      // was private
```

**Routes** (all in the door group, so `apex_only` wraps them; `same_origin` is app-wide):

| Method, path | Handler | Chunk |
|---|---|---|
| `POST /login/email` | `flow::start_from_login` | 3 |
| `GET /login/email/wait` | `flow::wait` | 3 |
| `GET /login/email/status` | `flow::status` | 3 |
| `POST /login/email/code` | `flow::code` | 3 |
| `POST /login/email/resend` | `flow::resend` | 3 |
| `GET`/`POST /login/email/link` | `flow::link_page` / `flow::link_confirm` | 3 |
| `POST /login/email/finish` | `flow::finish` | 3 |
| `POST /login/email/claim` | `flow::claim` | 4 |

`SAME_ORIGIN_FORMS` lists every `/login/email*` form action by exact name (chunk 3; `"/login/email/claim"` in chunk 4): `ui_invariants` matches a literal form action against exact entries only, so a prefix entry would not satisfy it.

Starting from `authorize` (chunk 7) calls the same `email_login::begin` (chunk 3's `pub(crate) use flow::begin`) that `start_from_login` calls, so there is one start path. Its exact signature is chunk 3's, Task 3.7.

**Where chunks refine this section:** chunk 3 adds `email_logins::{LIFETIME, CODE_TRIES, MATCH_TRIES}`, `PendingLogin::started_by`, `email_login::parse_email`, `pages::{WaitPage, LinkPage, NoticePage, Notice, Email}` (`WaitPage.match_number: Option<i16>`, `limited_minutes: Option<u64>`), and in `flow`: `finish_row` (claims) → `finish_claimed` (resolves; releases on anything short of a login) → `log_in`. Chunk 4 adds `db::has_password`, `Resolved::Claim(User)`, `flow::{claim, claim_page, offer_new, retry_page}`, `ClaimPage`/`RetryPage` (`claim.html`, `retry.html`). Chunk 5 adds `account::{create, CreateError { EmailTaken, Failed }}`, `Resolved::Create`, `flow::new_account`, `username::{base, candidates(email, random: impl FnMut() -> u32)}`. Chunk 6 adds `Limiter::{check_with_at, peek_at}` (`Bucket` carries its own `burst` and `refill`), `email_login::{minutes, retry_after}`, `flow::{send_gates, limited}`. The chunk's code is authoritative over this summary.

---


## Chunk 1: The mailer

Everything in this chunk is configuration and plumbing: a `Mailer` that can send, an `EmailLogin` that says whether email login is on, and the field on `AppState` that carries it. Nothing reads the field yet, so the commit changes no behaviour on any deployment.

### Task 1.1: The `lettre` dependency

**Files:**
- Modify: `server/Cargo.toml` (`[dependencies]`, after the `rustls` entry)

- [ ] **Step 1: Add the dependency with exactly these features**

`lettre`'s defaults pull in `native-tls` (OpenSSL), and its `aws-lc-rs` feature would add a second C build next to RocksDB — the reason `server/Cargo.toml` already says `reqwest` uses `rustls-no-provider` and `rustls` names `ring`. These features were checked against lettre 0.11.24's manifest: `tokio1-rustls` turns on `rustls`, which then demands a provider (`ring`) and a root store (`rustls-platform-verifier`, the OS store — `ca-certificates` in the image, the same roots reqwest uses) or it fails to compile.

Add to `server/Cargo.toml`, directly after the `rustls = { … }` line:

```toml
# Outgoing mail for email login (spec 2026-11-30, H5). No default features:
# they bring native-tls (OpenSSL). `ring` and the platform verifier are the
# same provider and the same OS root store reqwest already uses, so no second
# TLS stack and no aws-lc-rs C build. `pool` keeps one SMTP connection warm.
lettre = { version = "0.11.24", default-features = false, features = [
  "builder", "hostname", "smtp-transport", "pool",
  "tokio1", "tokio1-rustls", "ring", "rustls-platform-verifier",
] }
```

- [ ] **Step 2: Build, and prove no second TLS stack came with it**

Run:
```bash
cargo build -p brolly-server > /tmp/lettre-build.log 2>&1 && echo BUILD-OK
cargo tree -p brolly-server -i aws-lc-rs 2>&1 | head -1
cargo tree -p brolly-server -i native-tls 2>&1 | head -1
cargo tree -p brolly-server -i openssl-sys 2>&1 | head -1
```
Expected: `BUILD-OK`, then three lines of the form `error: package ID specification `…` did not match any packages`. Any other output from a `cargo tree` line means a feature is wrong — stop and fix the feature list, do not continue.

- [ ] **Step 3: Licences and advisories**

Run: `cargo deny check > /tmp/deny.log 2>&1; echo exit=$?; tail -20 /tmp/deny.log`
Expected, at plan time: one refusal — `quoted_printable` (pulled in by lettre's `builder`) is licensed `0BSD`, which `deny.toml`'s `[licenses] allow` list does not name. 0BSD is the zero-clause BSD licence: public-domain-equivalent, no attribution required, so it is more permissive than the `ISC` and `MIT` already allowed. Add it to the list in `deny.toml`, after `"ISC",`:

```toml
  # Zero-clause BSD: public-domain-equivalent, no conditions at all. Arrives
  # with lettre's message builder (quoted_printable).
  "0BSD",
```

Run `cargo deny check > /tmp/deny.log 2>&1; echo exit=$?` again. Expected: `exit=0`. Any *other* refusal — a licence that is not public-domain-equivalent, or an advisory — stop and report it rather than editing `deny.toml`.

(No commit yet — the dependency is committed with its first user in Task 1.4.)

### Task 1.2: `server/src/mailer.rs`

**Files:**
- Create: `server/src/mailer.rs`
- Modify: `server/src/lib.rs` (module list: `pub mod mailer;` between `pub mod internal_api;` and `pub mod mastodon_api;`)

- [ ] **Step 1: Write the module with its tests, implementation stubbed to fail**

Create `server/src/mailer.rs` with the tests first and `from_url` returning an error for everything:

```rust
//! Outgoing mail, for email login (`docs/specs/2026-11-30-email-login.md`,
//! H5).
//!
//! Three shapes and one enum: SMTP for a deployment, `log:` for a laptop, and
//! a capture for tests. An enum rather than a trait object because nothing
//! outside this crate supplies a mailer and the three never grow.
//!
//! **Never echo `BROLLY_SMTP_URL` in an error.** It carries the SMTP
//! password; every message below names the variable and the reason, not the
//! value.

use lettre::message::{Mailbox, MultiPart};
use lettre::{AsyncSmtpTransport, AsyncTransport, Tokio1Executor};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// One email, as the flow composes it. The recipient is a bare address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub to: String,
    pub subject: String,
    pub text: String,
    pub html: String,
}

/// Sending failed. The reason is for the log; nobody's browser sees it.
#[derive(Debug)]
pub struct MailError(pub String);

impl std::fmt::Display for MailError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for MailError {}

/// What the capturing mailer has been handed, in order. Cloned into the
/// mailer and kept by the test, which reads it back.
#[derive(Clone, Default)]
pub struct Outbox(Arc<Mutex<Vec<Message>>>);

impl Outbox {
    /// Everything sent so far.
    pub fn messages(&self) -> Vec<Message> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Wait until at least `n` messages have arrived, or five seconds have
    /// passed, and return what is there. The flow sends from a spawned task
    /// (H5), so a test that reads the outbox straight after the response can
    /// race it; this is the one place that wait lives. Never panics: a test
    /// that expected more asserts on the length it got.
    pub async fn wait_for(&self, n: usize) -> Vec<Message> {
        for _ in 0..500 {
            let messages = self.messages();
            if messages.len() >= n {
                return messages;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        self.messages()
    }

    fn push(&self, message: Message) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(message);
    }
}

/// Where mail goes.
#[derive(Clone)]
pub enum Mailer {
    /// A real SMTP relay. Behind an `Arc` because lettre's transport is not
    /// `Clone`, and the spawned send task needs its own handle.
    Smtp(Arc<AsyncSmtpTransport<Tokio1Executor>>),
    /// `BROLLY_SMTP_URL=log:` — the email is written to the log, link and
    /// code included. For local runs only; the server warns at boot.
    Log,
    /// Tests: every message lands in the outbox.
    Capture(Outbox),
}

impl std::fmt::Debug for Mailer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Mailer::Smtp(_) => "Mailer::Smtp",
            Mailer::Log => "Mailer::Log",
            Mailer::Capture(_) => "Mailer::Capture",
        })
    }
}

impl Mailer {
    /// Build a mailer from `BROLLY_SMTP_URL`.
    ///
    /// `log:`; `smtps://user:pass@host[:465]`; `smtp://user:pass@host[:587]?tls=required`
    /// for STARTTLS. Plain `smtp://` with no TLS is accepted only for a host
    /// that cannot be across the internet — `localhost`, a loopback address,
    /// or a single-label name like compose's `mailpit` — because anything
    /// else would put login codes and the SMTP password on the wire in the
    /// clear. `tls=opportunistic` is refused for the same reason: a network
    /// attacker strips it. Must be called inside a Tokio runtime (lettre's
    /// connection pool spawns its reaper on build).
    pub fn from_url(url: &str) -> Result<Mailer, String> {
        let _ = url;
        Err("not yet".into())
    }

    /// Send one message from `from`.
    pub async fn send(&self, from: &Mailbox, message: Message) -> Result<(), MailError> {
        let _ = (from, message);
        Err(MailError("not yet".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(url: &str) -> String {
        match Mailer::from_url(url) {
            Ok(mailer) => panic!("{url} was accepted as {mailer:?}"),
            Err(reason) => reason,
        }
    }

    #[tokio::test]
    async fn log_and_tls_urls_are_accepted() {
        assert!(matches!(Mailer::from_url("log:"), Ok(Mailer::Log)));
        for url in [
            "smtps://user:secret@smtp.example.com:465",
            "smtps://smtp.example.com",
            "smtp://user:secret@smtp.example.com:587?tls=required",
        ] {
            assert!(
                matches!(Mailer::from_url(url), Ok(Mailer::Smtp(_))),
                "{url} should build an SMTP mailer"
            );
        }
    }

    #[tokio::test]
    async fn plain_smtp_is_only_for_hosts_that_cannot_be_remote() {
        for url in [
            "smtp://localhost:1025",
            "smtp://LOCALHOST:1025",
            "smtp://127.0.0.1:1025",
            "smtp://127.1.2.3:1025",
            "smtp://[::1]:1025",
            "smtp://mailpit:1025",
        ] {
            assert!(
                matches!(Mailer::from_url(url), Ok(Mailer::Smtp(_))),
                "{url} is local and may be plain"
            );
        }
        for url in [
            "smtp://user:secret@smtp.example.com:25",
            // Not loopback, though parsed from a non-special scheme's host.
            "smtp://user:secret@10.0.0.5:25",
            "smtp://user:secret@8.8.8.8:25",
            // Single labels the resolver reads as IPv4 addresses (8.8.8.8).
            "smtp://user:secret@134744072:25",
            "smtp://user:secret@0x08080808:25",
            "smtp://user:secret@0X08080808:25",
        ] {
            let reason = refused(url);
            assert!(reason.contains("smtps://"), "{url}: {reason}");
            assert!(!reason.contains("secret"), "the password leaked: {reason}");
        }
        let reason = refused("smtp://smtp.example.com:587?tls=opportunistic");
        assert!(reason.contains("tls=required"), "{reason}");
    }

    #[tokio::test]
    async fn anything_else_is_refused_without_echoing_the_value() {
        for url in [
            "",
            "not a url",
            "https://user:secret@smtp.example.com",
            "ftp://smtp.example.com",
        ] {
            let reason = refused(url);
            assert!(reason.starts_with("BROLLY_SMTP_URL"), "{url}: {reason}");
            assert!(!reason.contains("secret"), "the password leaked: {reason}");
        }
    }

    #[tokio::test]
    async fn the_capture_keeps_every_message_in_order() {
        let outbox = Outbox::default();
        let mailer = Mailer::Capture(outbox.clone());
        let from: Mailbox = "brolly.test <login@brolly.test>".parse().unwrap();
        for n in 1..=2 {
            mailer
                .send(
                    &from,
                    Message {
                        to: "dana@example.org".into(),
                        subject: format!("code {n}"),
                        text: "text".into(),
                        html: "<p>html</p>".into(),
                    },
                )
                .await
                .unwrap();
        }
        let messages = outbox.wait_for(2).await;
        assert_eq!(
            messages
                .iter()
                .map(|m| m.subject.as_str())
                .collect::<Vec<_>>(),
            ["code 1", "code 2"]
        );
    }

    #[tokio::test]
    async fn waiting_for_more_than_arrives_returns_what_there_is() {
        let outbox = Outbox::default();
        assert!(outbox.wait_for(1).await.is_empty());
    }

    #[tokio::test]
    async fn a_bad_recipient_is_an_error_not_a_panic() {
        let mailer = Mailer::from_url("smtp://localhost:1").unwrap();
        let from: Mailbox = "brolly.test <login@brolly.test>".parse().unwrap();
        let error = mailer
            .send(
                &from,
                Message {
                    to: "not an address".into(),
                    subject: "s".into(),
                    text: "t".into(),
                    html: "h".into(),
                },
            )
            .await
            .unwrap_err();
        assert!(error.0.contains("recipient"), "{error}");
    }
}
```

Add `pub mod mailer;` to the module list in `server/src/lib.rs`, between `pub mod internal_api;` and `pub mod mastodon_api;`.

- [ ] **Step 2: Run the tests and watch them fail**

Run: `cargo test -p brolly-server --lib mailer:: > /tmp/mailer.log 2>&1; tail -30 /tmp/mailer.log`
Expected: FAIL — five of the six fail on the stub's "not yet" (`waiting_for_more_than_arrives…` passes: it only exercises `Outbox`).

- [ ] **Step 3: Implement `from_url` and `send`**

Replace the two stubbed bodies:

```rust
pub fn from_url(url: &str) -> Result<Mailer, String> {
    if url == "log:" {
        return Ok(Mailer::Log);
    }
    let parsed = url::Url::parse(url).map_err(|e| format!("BROLLY_SMTP_URL is not a URL ({e})"))?;
    let tls = parsed
        .query_pairs()
        .find(|(key, _)| key == "tls")
        .map(|(_, value)| value.into_owned());
    match (parsed.scheme(), tls.as_deref()) {
        ("smtps", _) | ("smtp", Some("required")) => {}
        ("smtp", None) if is_local(&parsed) => {}
        ("smtp", None) => {
            return Err(
                "BROLLY_SMTP_URL would send login codes and the SMTP password \
                            in the clear to a remote host: use smtps://, or smtp://…?tls=required"
                    .into(),
            );
        }
        ("smtp", Some(other)) => {
            return Err(format!(
                "BROLLY_SMTP_URL asks for tls={other}, which an attacker on the path can \
                     strip: use tls=required"
            ));
        }
        (scheme, _) => {
            return Err(format!(
                "BROLLY_SMTP_URL must be smtp:// or smtps://, not {scheme}://"
            ));
        }
    }
    let transport = AsyncSmtpTransport::<Tokio1Executor>::from_url(url)
        .map_err(|e| format!("BROLLY_SMTP_URL could not configure a transport ({e})"))?
        .build();
    Ok(Mailer::Smtp(Arc::new(transport)))
}

pub async fn send(&self, from: &Mailbox, message: Message) -> Result<(), MailError> {
    match self {
        Mailer::Smtp(transport) => {
            let to: Mailbox = message
                .to
                .parse()
                .map_err(|e| MailError(format!("the recipient is not an address: {e}")))?;
            let email = lettre::Message::builder()
                .from(from.clone())
                .to(to)
                .subject(message.subject)
                .multipart(MultiPart::alternative_plain_html(
                    message.text,
                    message.html,
                ))
                .map_err(|e| MailError(format!("building the message: {e}")))?;
            transport
                .send(email)
                .await
                .map(|_| ())
                .map_err(|e| MailError(format!("the SMTP relay refused or failed: {e}")))
        }
        Mailer::Log => {
            tracing::warn!(
                to = %message.to,
                subject = %message.subject,
                body = %message.text,
                "BROLLY_SMTP_URL=log: this email was written to the log, not sent"
            );
            Ok(())
        }
        Mailer::Capture(outbox) => {
            outbox.push(message);
            Ok(())
        }
    }
}
```

and, below the `impl Mailer` block (above `#[cfg(test)]`):

```rust
/// A host plain SMTP may be used with: one that cannot be across the
/// internet.
///
/// `smtp` is not a special scheme to the `url` crate, so an IPv4 address
/// arrives as `Host::Domain("127.0.0.1")`, not `Host::Ipv4`; it is parsed
/// here and allowed only when it is loopback. A label of digits alone, or
/// `0x…`, is refused outright: the system resolver reads `134744072` and
/// `0x08080808` as IPv4 addresses (8.8.8.8), so they are not names. What is
/// left may be plain only as `localhost` or a single label — a container or
/// a `/etc/hosts` alias like compose's `mailpit`; public DNS has no
/// single-label hosts.
fn is_local(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(name)) => {
            if let Ok(ip) = name.parse::<std::net::Ipv4Addr>() {
                return ip.is_loopback();
            }
            let numeric = name.chars().all(|c| c.is_ascii_digit())
                || name.get(..2).is_some_and(|p| p.eq_ignore_ascii_case("0x"));
            if numeric {
                return false;
            }
            name.eq_ignore_ascii_case("localhost") || !name.contains('.')
        }
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}
```

Note the empty-string case: `url::Url::parse("")` fails, so `""` is refused with "BROLLY_SMTP_URL is not a URL". The recipient check in `a_bad_recipient…` runs before any connection is attempted, so the test never touches the network.

- [ ] **Step 4: Run the tests and watch them pass**

Run: `cargo test -p brolly-server --lib mailer:: > /tmp/mailer.log 2>&1 && echo PASS; tail -15 /tmp/mailer.log`
Expected: `PASS`, `test result: ok. 6 passed`.

### Task 1.3: `EmailLogin` — the configuration, read once at boot

**Files:**
- Create: `server/src/email_login/mod.rs`
- Modify: `server/src/lib.rs` (module list; `AppState` gains `email_login`)
- Modify: `server/src/main.rs` (the `AppState` literal)
- Modify: every `AppState` literal in `server/tests/` — 19 literals in 18 files (`grep -rl "AppState {" server/tests` lists them; `solid_oidc_flow.rs` has two). `lib.rs` has no literal, only the struct and its `impl`.

- [ ] **Step 1: Write the module with its tests and a stubbed `from_vars`**

`from_env` reads the process environment; the logic lives in `from_vars`, which takes a lookup function so the tests never call `std::env::set_var` (unsafe in edition 2024, and racy between parallel tests).

Create `server/src/email_login/mod.rs`:

```rust
//! Email login (`docs/specs/2026-11-30-email-login.md`).
//!
//! This module starts as configuration only: whether email login is on on
//! this instance, who mail comes from, whether a new address gets an
//! account. The flow (chunk 3 onwards) reads `AppState::email_login`, and
//! `None` there is the whole off switch: no `/login` option, no reaction to
//! a `login_hint`.

use crate::mailer::{Mailer, Outbox};
use lettre::message::Mailbox;

/// `BROLLY_EMAIL_HOURLY_LIMIT` when unset: the instance-wide send gate (H6).
pub const DEFAULT_HOURLY_LIMIT: u32 = 200;

/// Email login, configured. Present on `AppState` only when
/// `BROLLY_SMTP_URL` is set.
pub struct EmailLogin {
    pub mailer: Mailer,
    /// `BROLLY_MAIL_FROM` — the instance's sender, its only branding in the
    /// email besides `BROLLY_INSTANCE_NAME`.
    pub from: Mailbox,
    /// `BROLLY_EMAIL_SIGNUP`: whether an address with no account gets one
    /// (H4). Off, an unknown address is sent nothing at all (H5).
    pub signup: bool,
    /// `BROLLY_EMAIL_HOURLY_LIMIT`: sends per hour across the instance (H6).
    pub hourly_limit: u32,
}

impl EmailLogin {
    /// Read the four variables once, at boot. `Ok(None)`: email login is off.
    /// `Err`: a variable is set and unusable, and the server must not start
    /// — the same rule the other URL variables follow, so a typo is a
    /// startup failure with the reason in the log, not a login page that
    /// silently never sends.
    pub fn from_env() -> Result<Option<EmailLogin>, String> {
        // Logged here as well as returned, like a bad BROLLY_WWW_REDIRECT: the
        // reason must reach the log whatever `main` does with the error.
        Self::from_vars(|name| std::env::var(name).ok()).inspect_err(|reason| {
            tracing::error!(reason = %reason, "email login is misconfigured");
        })
    }

    /// [`EmailLogin::from_env`] over any lookup. Must be called inside a
    /// Tokio runtime when `BROLLY_SMTP_URL` names a relay (see
    /// [`Mailer::from_url`]).
    pub fn from_vars(var: impl Fn(&str) -> Option<String>) -> Result<Option<EmailLogin>, String> {
        let _ = var;
        Err("not yet".into())
    }

    /// A configuration for tests: mail is captured, the sender is
    /// `login@brolly.test`, the hourly limit is the default.
    pub fn capture(signup: bool) -> (EmailLogin, Outbox) {
        let outbox = Outbox::default();
        let config = EmailLogin {
            mailer: Mailer::Capture(outbox.clone()),
            from: Mailbox::new(
                Some("brolly.test".into()),
                lettre::Address::new_dangerous("login", "brolly.test"),
            ),
            signup,
            hourly_limit: DEFAULT_HOURLY_LIMIT,
        };
        (config, outbox)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn read(vars: &[(&str, &str)]) -> Result<Option<EmailLogin>, String> {
        let vars: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        EmailLogin::from_vars(|name| vars.get(name).cloned())
    }

    fn refused(vars: &[(&str, &str)]) -> String {
        match read(vars) {
            Ok(Some(_)) => panic!("{vars:?} was accepted"),
            Ok(None) => panic!("{vars:?} read as off"),
            Err(reason) => reason,
        }
    }

    const LOG: (&str, &str) = ("BROLLY_SMTP_URL", "log:");
    const FROM: (&str, &str) = ("BROLLY_MAIL_FROM", "id.example <login@id.example>");

    #[tokio::test]
    async fn no_url_is_off_whatever_else_is_set() {
        assert!(read(&[]).unwrap().is_none());
        assert!(read(&[("BROLLY_SMTP_URL", "  ")]).unwrap().is_none());
        assert!(
            read(&[FROM, ("BROLLY_EMAIL_SIGNUP", "1")])
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn a_url_and_a_sender_turn_it_on_with_the_defaults() {
        let config = read(&[LOG, FROM]).unwrap().unwrap();
        assert!(matches!(config.mailer, Mailer::Log));
        assert_eq!(config.from.email.to_string(), "login@id.example");
        assert!(!config.signup, "signup is off unless asked for");
        assert_eq!(config.hourly_limit, DEFAULT_HOURLY_LIMIT);
    }

    #[tokio::test]
    async fn a_url_without_a_sender_stops_the_boot() {
        let reason = refused(&[LOG]);
        assert!(reason.contains("BROLLY_MAIL_FROM"), "{reason}");
        let reason = refused(&[LOG, ("BROLLY_MAIL_FROM", "not an address")]);
        assert!(reason.contains("BROLLY_MAIL_FROM"), "{reason}");
    }

    #[tokio::test]
    async fn an_unusable_url_stops_the_boot() {
        let reason = refused(&[("BROLLY_SMTP_URL", "smtp://smtp.example.com"), FROM]);
        assert!(reason.contains("BROLLY_SMTP_URL"), "{reason}");
    }

    #[tokio::test]
    async fn signup_is_on_only_when_asked_for() {
        for (value, on) in [("1", true), ("true", true), ("0", false), ("yes", false)] {
            let config = read(&[LOG, FROM, ("BROLLY_EMAIL_SIGNUP", value)])
                .unwrap()
                .unwrap();
            assert_eq!(config.signup, on, "BROLLY_EMAIL_SIGNUP={value}");
        }
    }

    #[tokio::test]
    async fn the_hourly_limit_is_a_positive_whole_number() {
        let config = read(&[LOG, FROM, ("BROLLY_EMAIL_HOURLY_LIMIT", "50")])
            .unwrap()
            .unwrap();
        assert_eq!(config.hourly_limit, 50);
        for bad in ["0", "-3", "lots", "1.5"] {
            let reason = refused(&[LOG, FROM, ("BROLLY_EMAIL_HOURLY_LIMIT", bad)]);
            assert!(
                reason.contains("BROLLY_EMAIL_HOURLY_LIMIT"),
                "{bad}: {reason}"
            );
        }
    }

    #[tokio::test]
    async fn the_capture_configuration_captures() {
        let (config, outbox) = EmailLogin::capture(true);
        assert!(config.signup);
        assert!(matches!(config.mailer, Mailer::Capture(_)));
        assert!(outbox.messages().is_empty());
    }
}
```

Add `pub mod email_login;` to the module list in `server/src/lib.rs` between `pub mod consent;` and `pub mod internal_api;`.

- [ ] **Step 2: Run the tests and watch them fail**

Run: `cargo test -p brolly-server --lib email_login:: > /tmp/el.log 2>&1; tail -20 /tmp/el.log`
Expected: FAIL — every test but `the_capture_configuration…` fails on "not yet".

- [ ] **Step 3: Implement `from_vars`**

Replace the stubbed body:

```rust
pub fn from_vars(var: impl Fn(&str) -> Option<String>) -> Result<Option<EmailLogin>, String> {
    let set = |name: &str| var(name).filter(|value| !value.trim().is_empty());
    let Some(url) = set("BROLLY_SMTP_URL") else {
        return Ok(None);
    };
    let mailer = Mailer::from_url(url.trim())?;
    let from = set("BROLLY_MAIL_FROM")
        .ok_or("BROLLY_MAIL_FROM is required when BROLLY_SMTP_URL is set")?;
    let from: Mailbox = from
        .trim()
        .parse()
        .map_err(|e| format!("BROLLY_MAIL_FROM is not an address ({e})"))?;
    let signup = set("BROLLY_EMAIL_SIGNUP").is_some_and(|v| v == "1" || v == "true");
    let hourly_limit = match set("BROLLY_EMAIL_HOURLY_LIMIT") {
        None => DEFAULT_HOURLY_LIMIT,
        Some(value) => match value.trim().parse::<u32>() {
            Ok(n) if n > 0 => n,
            _ => {
                return Err(format!(
                    "BROLLY_EMAIL_HOURLY_LIMIT must be a whole number above zero, not {value:?}"
                ));
            }
        },
    };
    if matches!(mailer, Mailer::Log) {
        tracing::warn!(
            "BROLLY_SMTP_URL=log: login links and codes are written to the log, not sent. \
                 Never use it on an instance people log in to."
        );
    }
    Ok(Some(EmailLogin {
        mailer,
        from,
        signup,
        hourly_limit,
    }))
}
```

- [ ] **Step 4: Run the tests and watch them pass**

Run: `cargo test -p brolly-server --lib email_login:: > /tmp/el.log 2>&1 && echo PASS; tail -12 /tmp/el.log`
Expected: `PASS`, `test result: ok. 7 passed`.

- [ ] **Step 5: The `AppState` field**

In `server/src/lib.rs`, add to `pub struct AppState`, directly after the `appview` field:

```rust
    /// Email login (`docs/specs/2026-11-30-email-login.md`), when this
    /// instance has `BROLLY_SMTP_URL` set. `None` is the off switch for the
    /// whole feature: the flow's routes answer as if absent, `/login` offers
    /// no email form, and an email `login_hint` is ignored. Read once in
    /// `main` by [`email_login::EmailLogin::from_env`].
    pub email_login: Option<std::sync::Arc<email_login::EmailLogin>>,
```

In `server/src/main.rs`, in the `brolly_server::AppState { … }` literal, directly after the `appview: …` line:

```rust
        // Email login (spec 2026-11-30): off unless BROLLY_SMTP_URL is set,
        // and a set-but-unusable value stops the start with the reason.
        email_login: brolly_server::email_login::EmailLogin::from_env()?
            .map(std::sync::Arc::new),
```

Every test literal gets `email_login: None,`. Each of the 19 literals has exactly one line starting with whitespace then `dpop_nonce_secret:` (checked at plan time), so insert after it mechanically:

```bash
for f in $(grep -rl "AppState {" server/tests); do
  perl -0pi -e 's/^(\s*)(dpop_nonce_secret:[^\n]*\n)/$1$2$1email_login: None,\n/mg' "$f"
done
grep -rc "email_login: None" server/tests | grep -v ":0" | awk -F: '{s+=$2} END {print s}'
```
Expected: `19`.

- [ ] **Step 6: The whole workspace still builds and its tests pass**

Run: `cargo build --workspace --all-targets > /tmp/build.log 2>&1 && echo BUILD-OK; grep -m5 "^error" /tmp/build.log`
Expected: `BUILD-OK`, no `error` lines. A `missing field email_login` names a literal the perl missed — add the line by hand.

Run (Docker up, `export DOCKER_HOST=unix://$HOME/.orbstack/run/docker.sock`): `cargo test -p brolly-server --no-fail-fast > /tmp/t.log 2>&1; grep -E "^test result|FAILED|panicked" /tmp/t.log | sort | uniq -c | head -40`
Expected: every `test result: ok`. Rerun any single failure once before believing it (known flakes: `PoolTimedOut`, blob quota).

### Task 1.4: Mailpit for local runs, and the commit

**Files:**
- Modify: `docker-compose.yml`
- Modify: `docs/running-locally.md` (a new `## Email login` section, before `## Operating it`)

- [ ] **Step 1: Mailpit in the compose stack**

In `docker-compose.yml`, add a service after `postgres:` (before `brolly:`):

```yaml
  # A local inbox for email login. brolly sends to it over plain SMTP — a
  # single-label host is the one place plain SMTP is accepted — and the web
  # UI at http://localhost:8025 shows what arrived. Its HTTP API is what the
  # end-to-end suite reads links and codes from.
  mailpit:
    # Pinned, like postgres: a new Mailpit API must not change what the
    # end-to-end suite reads under it. If this tag no longer pulls, pin the
    # newest v1.x tag from Docker Hub instead — never `latest`.
    image: axllent/mailpit:v1.21.8
    ports:
      - "8025:8025"
      - "1025:1025"
```

In the `brolly:` service's `environment:`, after `BROLLY_PLC_SUBMIT: "0"` and its comment:

```yaml
      # Email login (docs/specs/2026-11-30-email-login.md), into Mailpit.
      # Signup is on so a new address gets an account, as on a public
      # instance; turn it off to try the existing-accounts-only behaviour.
      BROLLY_SMTP_URL: "smtp://mailpit:1025"
      BROLLY_MAIL_FROM: "brolly.local <login@brolly.local>"
      BROLLY_EMAIL_SIGNUP: "1"
```

and add `mailpit` to its `depends_on:`:

```yaml
      mailpit:
        condition: service_started
```

Check the file parses: `docker compose config > /dev/null && echo COMPOSE-OK` → `COMPOSE-OK`.

- [ ] **Step 2: The local-run note**

In `docs/running-locally.md`, sections are separated by `---` lines. Insert this block directly before the `---` that precedes `## Operating it`, so the new section gets its own separator above it and the existing one stays between it and `## Operating it`:

```markdown
---

## Email login

The stack runs [Mailpit](https://mailpit.axllent.org/) beside brolly, and
brolly sends its login emails there: open <http://localhost:8025> to read
them. Nothing leaves your machine.

Outside compose — `cargo run` against your own Postgres — either point
brolly at a Mailpit of your own (`BROLLY_SMTP_URL=smtp://localhost:1025`)
or set `BROLLY_SMTP_URL=log:` to have each email written to the server's
log instead. `log:` puts live login codes in the log, which is why the
server warns about it at boot; never set it on an instance anyone else
uses. Leave `BROLLY_SMTP_URL` unset and email login is off.
```

- [ ] **Step 3: Lints, then commit and push**

Run:
```bash
cargo fmt --all && cargo fmt --all -- --check && \
cargo clippy --workspace --all-targets -- -D warnings > /tmp/clippy.log 2>&1 && \
./tools/check-doc-paths.sh && echo LINT-OK
```
Expected: `LINT-OK`. (`docs/running-locally.md` now names no new path; if `check-doc-paths` objects to the Mailpit URL, it only checks repository paths — read its message before changing anything.)

Stage only this chunk's files. `server/tests/xrpc.rs` may carry unrelated uncommitted work: stage only the `email_login: None,` hunk there (see the house rules: `git diff -- server/tests/xrpc.rs > /tmp/p.patch`, keep only that hunk, `git apply --cached --check /tmp/p.patch && git apply --cached /tmp/p.patch`).

```bash
git add server/Cargo.toml Cargo.lock deny.toml server/src/mailer.rs \
  server/src/email_login/mod.rs server/src/lib.rs server/src/main.rs \
  docker-compose.yml docs/running-locally.md
for f in $(grep -rl "AppState {" server/tests | grep -v '^server/tests/xrpc.rs$'); do
  git add "$f"
done
# server/tests/xrpc.rs: only the email_login hunk, via git apply --cached (above)
git diff --cached --stat
git commit -m "feat(email-login): a mailer, and the switch that turns email login on

Email login (spec 2026-11-30) needs brolly to send mail for the first time.
This adds the mailer — SMTP through lettre on the ring provider and the OS
root store reqwest already uses, a log: mode for laptops, a capture for
tests — and EmailLogin, read once at boot from BROLLY_SMTP_URL,
BROLLY_MAIL_FROM, BROLLY_EMAIL_SIGNUP and BROLLY_EMAIL_HOURLY_LIMIT. A set
but unusable value stops the start, and plain SMTP is refused for any host
that could be remote.

Nothing reads AppState::email_login yet, so no deployment changes
behaviour. The compose stack gains Mailpit for local runs.

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
git push
git diff --stat   # the unrelated work is still there, unstaged
```

---

## Chunk 2: Passwordless accounts and clean provisioning

An email-login account has no password (spec H4, "No password"), and a failed provisioning must leave nothing behind (H4, "No half-made accounts"). Both live under `provision::account`, which every signup path shares, so this chunk changes it for all of them.

The account's fields travel in `NewAccount` because nine arguments would trip `clippy.toml`'s `too-many-arguments-threshold = 8`. There are **three** callers of `provision::account` (`server/src/auth.rs`, `server/src/admin.rs`, `server/src/bin/admin.rs`); the service API reaches it through `auth.rs`.

### Task 2.1: A password is optional — schema and `create_passwordless_user`

**Files:**
- Create: `migrations/20261130000001_identity_passwordless.sql`
- Modify: `identity/src/db.rs` (`create_user` and a new `create_passwordless_user`, in the `// --- users ---` section)
- Test: `identity/tests/persistence.rs`

- [ ] **Step 1: Write the failing tests**

Append to `identity/tests/persistence.rs`:

```rust
// --- passwordless accounts (email login, spec 2026-11-30 H4) -----------------

#[tokio::test]
async fn a_password_is_optional_in_the_schema() {
    let (_db, pool) = fresh().await;
    let (nullable,): (String,) = sqlx::query_as(
        "SELECT is_nullable FROM information_schema.columns
         WHERE table_name = 'users' AND column_name = 'password_hash'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(nullable, "YES");
}

#[tokio::test]
async fn a_passwordless_user_is_verified_and_stores_no_hash() {
    let (_db, pool) = fresh().await;
    let user = db::create_passwordless_user(&pool, "dana", "Dana@Example.org", "member")
        .await
        .unwrap();
    assert_eq!(user.email.as_deref(), Some("dana@example.org"));
    assert!(
        user.email_verified,
        "the address was proven before the account existed"
    );
    assert_eq!(user.role, "member");
    let (hash,): (Option<String>,) =
        sqlx::query_as("SELECT password_hash FROM users WHERE id = $1")
            .bind(user.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(hash.is_none());
}

#[tokio::test]
async fn a_passwordless_user_obeys_the_same_unique_constraints() {
    let (_db, pool) = fresh().await;
    db::create_user(
        &pool,
        "alice",
        Some("alice@example.org"),
        "hunter2!",
        "member",
    )
    .await
    .unwrap();
    assert!(matches!(
        db::create_passwordless_user(&pool, "alice2", "ALICE@example.org", "member").await,
        Err(DbError::EmailTaken)
    ));
    assert!(matches!(
        db::create_passwordless_user(&pool, "alice", "other@example.org", "member").await,
        Err(DbError::UsernameTaken)
    ));
}
```

- [ ] **Step 2: Run them and watch them fail**

Run: `cargo test -p brolly-identity --test persistence passwordless > /tmp/p.log 2>&1; grep -E "error\[|^test " /tmp/p.log | head`
Expected: a compile error, `cannot find function create_passwordless_user in module db`.

- [ ] **Step 3: The migration**

Create `migrations/20261130000001_identity_passwordless.sql`:

```sql
-- A password is optional (email login, docs/specs/2026-11-30-email-login.md,
-- H4). An account made by email login has no password: the address is its
-- credential, proven by a link or a code before the row exists. Every query
-- that reads the hash treats NULL as a password nothing matches, after a
-- dummy Argon2 run so the timing says nothing about which accounts have one.
ALTER TABLE users ALTER COLUMN password_hash DROP NOT NULL;
```

(`identity/build.rs` re-expands `sqlx::migrate!` when the directory changes; no source touch is needed.)

- [ ] **Step 4: `create_passwordless_user`, sharing `create_user`'s error mapping**

In `identity/src/db.rs`, replace the `.map_err(|e| match &e { … })` closure at the end of `create_user` with `.map_err(creation_error)`, and add, directly after `create_user`:

```rust
/// Create an account with no password (email login, spec 2026-11-30 H4).
///
/// The address is the credential, and it has been proven — by a link or a
/// code — before this is called, so it is stored verified. Nothing can log
/// in to the account with a password until one is set (a service-API reset
/// link sets one).
pub async fn create_passwordless_user(
    pool: &PgPool,
    username: &str,
    email: &str,
    role: &str,
) -> Result<User, DbError> {
    let sql = format!(
        "INSERT INTO users (id, username, email, email_verified, password_hash, role)
         VALUES ($1, $2, lower($3), TRUE, NULL, $4)
         RETURNING {}",
        user_columns("")
    );
    sqlx::query_as::<_, User>(&sql)
        .bind(Uuid::new_v4())
        .bind(username)
        .bind(email)
        .bind(role)
        .fetch_one(pool)
        .await
        .map_err(creation_error)
}

/// What a failed `INSERT INTO users` means. Two unique columns, two answers:
/// the constraint names which.
fn creation_error(e: sqlx::Error) -> DbError {
    match &e {
        sqlx::Error::Database(db) if db.is_unique_violation() => {
            if db.constraint() == Some("users_email_key") {
                DbError::EmailTaken
            } else {
                DbError::UsernameTaken
            }
        }
        _ => DbError::Sql(e),
    }
}
```

- [ ] **Step 5: Run the tests and watch them pass**

Run: `cargo test -p brolly-identity --test persistence > /tmp/p.log 2>&1 && echo PASS; grep "^test result" /tmp/p.log`
Expected: `PASS`; the three new tests and every existing one pass.

### Task 2.2: No password matches a `NULL` hash

**Files:**
- Modify: `identity/src/db.rs` (`verify_primary_password`, `authenticate`, `change_password`)
- Test: `identity/tests/persistence.rs`

- [ ] **Step 1: Write the failing tests**

Append to `identity/tests/persistence.rs`:

```rust
#[tokio::test]
async fn no_password_opens_a_passwordless_account() {
    let (_db, pool) = fresh().await;
    let user = db::create_passwordless_user(&pool, "dana", "dana@example.org", "member")
        .await
        .unwrap();
    for guess in ["", "hunter2!", "NULL"] {
        assert!(
            matches!(
                db::authenticate(&pool, "dana", guess).await,
                Err(DbError::BadCredentials)
            ),
            "authenticate with {guess:?}"
        );
        assert_eq!(
            db::verify_primary_password(&pool, user.id, guess)
                .await
                .unwrap(),
            Some(false),
            "verify_primary_password with {guess:?}: the member exists, the password is wrong"
        );
        assert!(
            matches!(
                db::change_password(&pool, user.id, guess, "new-password-5678").await,
                Err(DbError::BadCredentials)
            ),
            "change_password with current {guess:?}"
        );
    }
}

#[tokio::test]
async fn a_reset_link_gives_a_passwordless_account_a_password() {
    let (_db, pool) = fresh().await;
    let user = db::create_passwordless_user(&pool, "dana", "dana@example.org", "member")
        .await
        .unwrap();
    let (token, _) = db::issue_password_reset(&pool, user.id, HOUR, COOLDOWN)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        db::redeem_password_reset(&pool, &token, "new-password-5678")
            .await
            .unwrap(),
        Some(user.id)
    );
    assert!(
        db::authenticate(&pool, "dana", "new-password-5678")
            .await
            .is_ok()
    );
}
```

(`HOUR` and `COOLDOWN` are already defined in this file for the reset tests.)

- [ ] **Step 2: Run them and watch them fail**

Run: `cargo test -p brolly-identity --test persistence passwordless_account > /tmp/p.log 2>&1; grep -E "panicked|ColumnDecode|^test " /tmp/p.log | head`
Expected: FAIL — `no_password_opens…` fails with a `ColumnDecode` (`unexpected null`) error surfacing as `DbError::Sql`, not `BadCredentials`.

- [ ] **Step 3: Decode `Option<String>`, and spend the dummy verify on `NULL`**

In `identity/src/db.rs`, add next to `dummy_verify`:

```rust
/// Verify against a stored hash that may be absent (a passwordless account,
/// spec 2026-11-30 H4). Absent, nothing matches — after one Argon2 run, so
/// the answer takes as long as a wrong password does.
fn verify_stored(password: &str, hash: Option<&str>) -> bool {
    match hash {
        Some(hash) => verify_password(password, hash),
        None => {
            dummy_verify(password);
            false
        }
    }
}
```

`verify_primary_password` — replace its body after the doc comment:

```rust
    let row: Option<(Option<String>,)> =
        sqlx::query_as("SELECT password_hash FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(pool)
            .await?;
    Ok(row.map(|(hash,)| verify_stored(password, hash.as_deref())))
```

`authenticate` — the row type and the check:

```rust
    let row: Option<(Option<String>, String, String)> =
        sqlx::query_as("SELECT password_hash, status, id::text FROM users WHERE username = $1")
            .bind(username)
            .fetch_optional(pool)
            .await?;

    let Some((hash, status, _)) = row else {
        dummy_verify(password);
        return Err(DbError::BadCredentials);
    };

    if !verify_stored(password, hash.as_deref()) || status != "active" {
        return Err(DbError::BadCredentials);
    }
```

(the `find_by_username` tail stays as it is).

`change_password` — the row type and the check:

```rust
    let row: Option<(Option<String>,)> =
        sqlx::query_as("SELECT password_hash FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(pool)
            .await?;
    let Some((hash,)) = row else {
        return Err(DbError::BadCredentials);
    };
    if !verify_stored(current, hash.as_deref()) {
        return Err(DbError::BadCredentials);
    }
```

(the `UPDATE` tail stays as it is). These three are every read of `users.password_hash` in the workspace — `grep -rn "password_hash" identity/src server/src adapters/*/src` shows only them, the two `UPDATE`s that write it, `create_user`'s `INSERT`, and `adapters/atproto/src/legacy.rs`, which is the separate `atproto_app_passwords` table.

- [ ] **Step 4: Run the tests and watch them pass**

Run: `cargo test -p brolly-identity --test persistence > /tmp/p.log 2>&1 && echo PASS; grep "^test result" /tmp/p.log`
Expected: `PASS`.

### Task 2.3: `NewAccount`, an optional password, and the `commits` sender

**Files:**
- Modify: `server/src/provision.rs` (`AccountError`, a new `NewAccount`, `account`)
- Modify: `server/src/auth.rs` (the `provision::account` call in the registration function, ~line 446)
- Modify: `server/src/admin.rs` (`agent_account`, ~line 531)
- Modify: `server/src/bin/admin.rs` (`agent_account`, ~line 659)
- Create: `server/tests/provision.rs`

- [ ] **Step 1: Write the failing tests**

Create `server/tests/provision.rs`:

```rust
//! `provision::account`: every signup's one definition of an account — and,
//! since email login (spec 2026-11-30 H4), a definition that leaves nothing
//! behind when it fails partway.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use brolly_identity::db::{self, DbError};
use brolly_server::provision::{self, AccountError, NewAccount};

const BASE: &str = "brolly.test";

struct Harness {
    db: brolly_test_support::TestDb,
    dir: tempfile::TempDir,
    stores: brolly_store::StoreManager,
    commits: tokio::sync::broadcast::Sender<brolly_atproto::firehose::Event>,
    events: tokio::sync::broadcast::Receiver<brolly_atproto::firehose::Event>,
}

async fn harness() -> Harness {
    let db = brolly_test_support::postgres().await;
    db::MIGRATOR.run(&db.pool).await.expect("migrations");
    let dir = tempfile::tempdir().expect("tempdir");
    let stores = brolly_store::StoreManager::open(dir.path(), 4, 60).expect("stores");
    let (commits, events) = tokio::sync::broadcast::channel(16);
    Harness {
        db,
        dir,
        stores,
        commits,
        events,
    }
}

async fn make(h: &Harness, new: NewAccount<'_>) -> Result<db::User, AccountError> {
    provision::account(&h.db.pool, &h.stores, &h.commits, new, BASE, None)
        .await
        .map(|(user, _)| user)
}

async fn users_named(h: &Harness, username: &str) -> i64 {
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM users WHERE username = $1")
        .bind(username)
        .fetch_one(&h.db.pool)
        .await
        .unwrap();
    n
}

fn pods_on_disk(h: &Harness) -> usize {
    match std::fs::read_dir(h.dir.path().join("users")) {
        Ok(entries) => entries.count(),
        Err(_) => 0,
    }
}

#[tokio::test]
async fn a_password_account_is_what_it_always_was() {
    let h = harness().await;
    let user = make(
        &h,
        NewAccount {
            username: "alice",
            email: Some("alice@example.org"),
            password: Some("correct-horse-battery"),
            role: "member",
        },
    )
    .await
    .unwrap();
    assert!(
        !user.email_verified,
        "an address typed at signup is unproven"
    );
    assert!(h.stores.pod_exists(user.id));
    assert!(
        db::authenticate(&h.db.pool, "alice", "correct-horse-battery")
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn a_passwordless_account_is_verified_and_has_a_pod() {
    let h = harness().await;
    let user = make(
        &h,
        NewAccount {
            username: "dana",
            email: Some("Dana@Example.org"),
            password: None,
            role: "member",
        },
    )
    .await
    .unwrap();
    assert!(user.email_verified);
    assert_eq!(user.email.as_deref(), Some("dana@example.org"));
    // `make` returns the row as created; the DID lands on it during
    // provisioning, so read it back.
    let stored = db::find_by_id(&h.db.pool, user.id).await.unwrap().unwrap();
    assert!(
        stored.did_plc.is_some(),
        "an ATProto identity, like every account"
    );
    assert!(h.stores.pod_exists(user.id));
    assert!(matches!(
        db::authenticate(&h.db.pool, "dana", "").await,
        Err(DbError::BadCredentials)
    ));
}

#[tokio::test]
async fn a_passwordless_account_needs_an_email() {
    let h = harness().await;
    let result = make(
        &h,
        NewAccount {
            username: "nobody",
            email: None,
            password: None,
            role: "member",
        },
    )
    .await;
    assert!(matches!(result, Err(AccountError::Passwordless)));
    assert_eq!(users_named(&h, "nobody").await, 0);
}

#[tokio::test]
async fn a_pod_that_cannot_be_made_leaves_no_account() {
    let h = harness().await;
    // The seam: the stores' `users` directory replaced by a file, so opening
    // any member's pod fails — with a real I/O error from the real store.
    let users = h.dir.path().join("users");
    std::fs::remove_dir_all(&users).unwrap();
    std::fs::write(&users, b"not a directory").unwrap();

    let result = make(
        &h,
        NewAccount {
            username: "carol",
            email: Some("carol@example.org"),
            password: Some("correct-horse-battery"),
            role: "member",
        },
    )
    .await;
    assert!(matches!(result, Err(AccountError::Pod(_))), "{result:?}");
    assert_eq!(
        users_named(&h, "carol").await,
        0,
        "the row was taken back out"
    );
    let (events,): (i64,) = sqlx::query_as("SELECT count(*) FROM atproto_firehose")
        .fetch_one(&h.db.pool)
        .await
        .unwrap();
    assert_eq!(
        events, 0,
        "nothing reached the log, so nothing is owed to it"
    );
    // The address is free again: a retry is a fresh start.
    std::fs::remove_file(&users).unwrap();
    std::fs::create_dir(&users).unwrap();
    make(
        &h,
        NewAccount {
            username: "carol",
            email: Some("carol@example.org"),
            password: Some("correct-horse-battery"),
            role: "member",
        },
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn an_identity_that_fails_after_its_event_leaves_a_tombstone_and_nothing_else() {
    let mut h = harness().await;
    // The seam: the repository's state row is refused by a trigger, which is
    // the last write `atproto_identity` makes — after the `#identity` event
    // is in the log and the DID is on the member.
    sqlx::query(
        "CREATE FUNCTION refuse_repos() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN RAISE EXCEPTION 'refused for the test'; END $$",
    )
    .execute(&h.db.pool)
    .await
    .unwrap();
    sqlx::query(
        "CREATE TRIGGER refuse_repos BEFORE INSERT ON atproto_repos
         FOR EACH ROW EXECUTE FUNCTION refuse_repos()",
    )
    .execute(&h.db.pool)
    .await
    .unwrap();

    let result = make(
        &h,
        NewAccount {
            username: "erin",
            email: Some("erin@example.org"),
            password: None,
            role: "member",
        },
    )
    .await;
    assert!(matches!(result, Err(AccountError::Db(_))), "{result:?}");
    assert_eq!(users_named(&h, "erin").await, 0);
    assert_eq!(pods_on_disk(&h), 0, "the pod went with the row");

    // The network heard about the DID, so it hears that the DID is gone.
    let (did,): (String,) =
        sqlx::query_as("SELECT did FROM atproto_firehose WHERE kind = 'identity' AND handle = $1")
            .bind(format!("erin.{BASE}"))
            .fetch_one(&h.db.pool)
            .await
            .unwrap();
    let (status, active): (Option<String>, Option<bool>) = sqlx::query_as(
        "SELECT status, active FROM atproto_firehose WHERE kind = 'account' AND did = $1",
    )
    .bind(&did)
    .fetch_one(&h.db.pool)
    .await
    .unwrap();
    assert_eq!(status.as_deref(), Some("deleted"));
    assert_eq!(active, Some(false));
    assert!(
        matches!(
            h.events.try_recv(),
            Ok(brolly_atproto::firehose::Event::Account(_))
        ),
        "the tombstone rode the live channel too"
    );
}
```

- [ ] **Step 2: Run them and watch them fail**

Run: `cargo test -p brolly-server --test provision > /tmp/prov.log 2>&1; grep -E "error\[" /tmp/prov.log | head -5`
Expected: compile errors — `unresolved import brolly_server::provision::NewAccount`, `no variant Passwordless`.

- [ ] **Step 3: `NewAccount`, `Passwordless`, and the new signature**

In `server/src/provision.rs`, in `AccountError`, rewrite the `Db` and `Pod` doc comments (the account is no longer left half-built) and add a variant:

```rust
    /// The database refused or failed. Whatever was made before the failure
    /// has been taken back out (spec 2026-11-30 H4): there is no row, no pod,
    /// and — if the network had heard of the DID — an `#account` tombstone.
    Db(DbError),
    /// The pod's storage root or ACL could not be written. Undone as for
    /// `Db`.
    Pod(StoreError),
    /// No password and no email: an account nobody could ever log in to.
    Passwordless,
```

and its `Display` arm:

```rust
            AccountError::Passwordless => f.write_str("a passwordless account needs an email"),
```

Above `pub async fn account`, add:

```rust
/// The account being made: who it is, how it logs in, what it may do.
pub struct NewAccount<'a> {
    pub username: &'a str,
    pub email: Option<&'a str>,
    /// `None`: a passwordless account (email login, spec 2026-11-30 H4),
    /// stored with its email already verified. Needs `email`.
    pub password: Option<&'a str>,
    pub role: &'a str,
}
```

Change `account`'s signature and its first statement (the body below `let user = …` changes in Task 2.5; for now only the creation):

```rust
pub async fn account(
    pool: &PgPool,
    stores: &brolly_store::StoreManager,
    commits: &tokio::sync::broadcast::Sender<brolly_atproto::firehose::Event>,
    new: NewAccount<'_>,
    base_domain: &str,
    plc_client: Option<&reqwest::Client>,
) -> Result<(db::User, Option<brolly_atproto::firehose::IdentityEvent>), AccountError> {
    let NewAccount {
        username,
        email,
        password,
        role,
    } = new;
    let created = match (password, email) {
        (Some(password), _) => db::create_user(pool, username, email, password, role).await,
        (None, Some(email)) => db::create_passwordless_user(pool, username, email, role).await,
        (None, None) => return Err(AccountError::Passwordless),
    };
    let user = created.map_err(|e| match e {
        DbError::UsernameTaken => AccountError::UsernameTaken,
        DbError::EmailTaken => AccountError::EmailTaken,
        e => AccountError::Db(e),
    })?;
    let _ = commits; // read by the cleanup in Task 2.5
```

(Keep the rest of the body unchanged for now.) Update the function's doc comment: its sentence listing who shares the function (the web signup path, the service API, the operator CLI) should name all of them — the web signup path and the service API through it, the admin console's agent accounts, the operator CLI, and now email login. Rewrap the paragraph to the comment's existing width.

- [ ] **Step 4: The three callers**

`server/src/auth.rs` (~line 446):

```rust
    match crate::provision::account(
        &state.pool,
        &state.stores,
        &state.commits,
        crate::provision::NewAccount {
            username,
            email,
            password: Some(password),
            role: &role,
        },
        &state.base_domain,
        state.plc_client.as_ref(),
    )
    .await
```

`server/src/admin.rs` (~line 531):

```rust
    match crate::provision::account(
        &state.pool,
        &state.stores,
        &state.commits,
        crate::provision::NewAccount {
            username: handle,
            email,
            password: Some(&password),
            role: MEMBER,
        },
        &state.base_domain,
        state.plc_client.as_ref(),
    )
    .await
```

`server/src/bin/admin.rs` (~line 659):

```rust
    // The CLI has no live listener to send a firehose event to; anything
    // cleanup logs is in the log, which the server's shared listener
    // rebroadcasts. So the channel here is thrown away.
    let commits = tokio::sync::broadcast::channel(1).0;
    match brolly_server::provision::account(
        pool,
        &stores,
        &commits,
        brolly_server::provision::NewAccount {
            username: handle,
            email: email.as_deref(),
            password: Some(&password),
            role: brolly_server::admin::MEMBER,
        },
        base_domain,
        None,
    )
    .await
```

- [ ] **Step 5: Run the tests — the first three pass, the failure tests still fail**

Run: `cargo test -p brolly-server --test provision > /tmp/prov.log 2>&1; grep -E "^test |test result" /tmp/prov.log`
Expected: `a_password_account…`, `a_passwordless_account_is_verified…` and `a_passwordless_account_needs_an_email` pass; `a_pod_that_cannot_be_made…` fails (`users_named` is 1) and `an_identity_that_fails…` fails (the row is still there).

### Task 2.4: `atproto_identity` says how far it got

**Files:**
- Modify: `server/src/provision.rs` (`atproto_identity` and two new types beside `AtprotoIdentity`)

No separate test: Task 2.5's failure tests cover the two stages reachable without a PLC directory; `Submitted` is covered by its log line.

- [ ] **Step 1: The stage and the failure**

In `server/src/provision.rs`, after `pub struct AtprotoIdentity { … }`:

```rust
/// How far [`atproto_identity`] got before it failed: what cleaning up owes
/// the network (spec 2026-11-30 H4, "No half-made accounts").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityStage {
    /// Nothing reached the firehose log or the PLC directory.
    NothingLogged,
    /// The `#identity` event is in the log: consumers may have learned the
    /// DID, so an `#account` tombstone is owed.
    IdentityLogged,
    /// The genesis operation reached the PLC directory too. The DID stays
    /// registered there with no account behind it; the directory has no
    /// delete, so the operator is told.
    Submitted,
}

/// `atproto_identity` failed, at `stage`, with `error`.
#[derive(Debug)]
pub struct IdentityFailed {
    pub stage: IdentityStage,
    /// The DID, once the operation that derives it has been built.
    pub did: Option<String>,
    pub error: DbError,
}
```

- [ ] **Step 2: Track the stage through the existing body**

Replace `atproto_identity` from its return type to its closing brace. The body is the existing one, unchanged except for three things: it runs inside an async block whose `DbError` the function turns into an `IdentityFailed`, `known_did`/`stage` are set after `record_operation`, and `stage` becomes `Submitted` the moment the directory accepts the operation (before `mark_submitted`, whose own failure must not hide that the directory has it):

```rust
) -> Result<AtprotoIdentity, IdentityFailed> {
    use brolly_atproto::{blocks::PodBlocks, identity, keys, plc, repo, state};

    let mut stage = IdentityStage::NothingLogged;
    let mut known_did: Option<String> = None;
    let outcome: Result<AtprotoIdentity, DbError> = async {
        // Two keys, two purposes, and they must differ — see `keys::ATPROTO_ROTATION`.
        let (signing_bytes, signing_public) = keys::generate_pair()?;
        let (rotation_bytes, rotation_public) = keys::generate_pair()?;

        db::store_key(
            pool,
            user_id,
            keys::ATPROTO_SIGNING,
            &signing_bytes,
            &signing_public,
        )
        .await?;
        db::store_key(
            pool,
            user_id,
            keys::ATPROTO_ROTATION,
            &rotation_bytes,
            &rotation_public,
        )
        .await?;

        let signing = keys::SigningKey::from_bytes(&signing_bytes)?;
        let rotation = keys::SigningKey::from_bytes(&rotation_bytes)?;

        let handle = format!("{username}.{base_domain}");
        let pds = format!("https://{base_domain}");
        let (operation, did) = plc::create(&signing, &rotation, &handle, &pds)
            .map_err(|e| DbError::Hash(format!("building the genesis operation: {e}")))?;

        let (operation_cid, identity_event) =
            identity::record_operation(pool, Some(user_id), &did, &operation).await?;
        // From here the DID may be known to the network: cleanup owes it a
        // tombstone (spec 2026-11-30 H4).
        known_did = Some(did.clone());
        if identity_event.is_some() {
            stage = IdentityStage::IdentityLogged;
        }

        // The DID goes on the member now, not after submission. It is derived from
        // the operation rather than assigned by the directory, so it is already
        // theirs — and every AT-URI minted from here on names it (D11), which is
        // the whole point of having it before anything else happens.
        sqlx::query("UPDATE users SET did_plc = $1 WHERE id = $2")
            .bind(&did)
            .bind(user_id)
            .execute(pool)
            .await?;

        // The repository, with a genesis commit signed by the key just stored.
        // The genesis commit's own rev is persisted with the root, so the stored
        // rev is the commit's from the first row (1, A).
        let blocks = PodBlocks::new(
            stores
                .repo_blocks(user_id)
                .map_err(|e| DbError::Hash(format!("opening repo blocks: {e}")))?,
        );
        let (root, genesis_rev) = repo::create(blocks, &did, &signing)
            .await
            .map_err(|e| DbError::Hash(format!("genesis commit: {e}")))?;
        state::create(pool, user_id, &root.to_string(), &genesis_rev).await?;

        // Best effort, and explicitly so.
        let plc_registered = match plc_client {
            Some(client) => match plc::submit(client, &did, &operation).await {
                Ok(()) => {
                    // The directory has it, whatever happens next.
                    stage = IdentityStage::Submitted;
                    identity::mark_submitted(pool, &operation_cid).await?;
                    true
                }
                Err(e) => {
                    tracing::warn!(
                        error = %e,
                        retryable = e.is_retryable(),
                        %did,
                        "PLC registration deferred; the member exists and is unresolvable until it succeeds"
                    );
                    false
                }
            },
            None => {
                tracing::info!(%did, "no PLC client configured; registration deferred");
                false
            }
        };

        Ok::<_, DbError>(AtprotoIdentity {
            did,
            operation_cid,
            root_cid: root.to_string(),
            plc_registered,
            identity_event,
        })
    }
    .await;
    outcome.map_err(|error| IdentityFailed {
        stage,
        did: known_did,
        error,
    })
}
```

Before pasting, diff the old body against this one (`git diff` after the edit): the only changes inside the block must be the `known_did`/`stage` lines and their comments. If the tree's body has moved on since this plan was written, keep the tree's body and add only those lines. The block borrows `stage` and `known_did` mutably until `.await` completes, after which `map_err` reads them.

- [ ] **Step 3: It compiles, and `account` still treats the failure as before**

In `account`, the existing `match atproto_identity(…).await { Ok(identity) => identity, Err(e) => { … return Err(AccountError::Db(e)); } }` no longer type-checks. Change only its error arm, for now, to:

```rust
            Err(failed) => {
                tracing::error!(
                    error = %failed.error,
                    stage = ?failed.stage,
                    user = %user.id,
                    "atproto provisioning failed"
                );
                return Err(AccountError::Db(failed.error));
            }
```

Run: `cargo build -p brolly-server --all-targets > /tmp/b.log 2>&1 && echo BUILD-OK; grep -m5 "^error" /tmp/b.log`
Expected: `BUILD-OK`.

### Task 2.5: Undo a partial account

**Files:**
- Modify: `server/src/provision.rs` (`account`'s body; a new private `undo`)

- [ ] **Step 1: `undo`, which always takes the row out**

`delete_account` is close but wrong here: it stops at a failed pod removal and leaves the row, because for a real member the row is what an operator needs to find their content. A half-made account has no content, and a row left without a pod is worse than an orphaned directory — the next email login for that address would walk into it through the `EmailTaken` fallback. So `undo` tries the pod, logs a failure, and deletes the row and logs the tombstone regardless, in one transaction as `delete_account` does. Add, below `account`:

```rust
/// Take a half-made account back out (spec 2026-11-30 H4): the pod, the row
/// (keys, repo and PLC log rows cascade), and an `#account` tombstone when
/// the `#identity` event reached the log. Unlike [`delete_account`], a pod
/// that will not go does not keep the row: there is no content to protect.
/// Failures are logged at `error`; the caller returns the original error.
async fn undo(
    pool: &PgPool,
    stores: &brolly_store::StoreManager,
    commits: &tokio::sync::broadcast::Sender<brolly_atproto::firehose::Event>,
    user: &db::User,
    announced_did: Option<&str>,
) {
    if let Err(e) = stores.delete_pod(user.id) {
        tracing::error!(
            error = %e,
            user = %user.id,
            "a half-made account's pod could not be removed; its directory is orphaned"
        );
    }
    let removed: Result<Option<brolly_atproto::firehose::AccountEvent>, DbError> = async {
        let mut tx = pool.begin().await?;
        sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(user.id)
            .execute(&mut *tx)
            .await?;
        let event = match announced_did {
            Some(did) => Some(
                brolly_atproto::firehose::record_account(&mut tx, did, false, Some("deleted"))
                    .await?,
            ),
            None => None,
        };
        tx.commit().await?;
        Ok(event)
    }
    .await;
    match removed {
        Ok(Some(event)) => {
            // The fast path; the shared listener rebroadcasts from the log
            // regardless. `send` fails only when nobody is listening.
            let _ = commits.send(brolly_atproto::firehose::Event::Account(event));
        }
        Ok(None) => {}
        Err(e) => tracing::error!(
            error = %e,
            user = %user.id,
            username = %user.username,
            "a half-made account's row could not be removed; delete it by hand"
        ),
    }
}
```

`record_account` takes a `&mut PgConnection`; `&mut tx` derefs to one, exactly as `delete_account` passes it. Its error type is `brolly_identity::db::DbError` — the `DbError` `provision.rs` already imports — and `sqlx::Error` converts into it with `?`.

- [ ] **Step 2: Call it on every failure after the row exists**

Replace `account`'s body from `// Give them a pod they can write to.` up to (not including) the closing `tracing::info!(… "account provisioned")` with:

```rust
    // Give them a pod they can write to. WAC grants nothing by default, so
    // without this the first write any new member attempts is refused — and
    // the pod looks fine from the outside.
    //
    // The handle is dropped before any cleanup: `delete_pod` removes the
    // directory, and RocksDB must have closed it first.
    let pod_result = match stores.pod(user.id) {
        Ok(opened) => pod(&opened, username, base_domain),
        Err(e) => Err(e),
    };
    if let Err(e) = pod_result {
        tracing::error!(error = %e, user = %user.id, "pod provisioning failed");
        undo(pool, stores, commits, &user, None).await;
        return Err(AccountError::Pod(e));
    }

    // An ATProtocol identity, in the same breath — the same reasoning as the
    // signup path: an account that works in three protocols and not the
    // fourth reads as a bug in the fourth.
    let identity =
        match atproto_identity(pool, stores, user.id, username, base_domain, plc_client).await {
            Ok(identity) => identity,
            Err(failed) => {
                tracing::error!(
                    error = %failed.error,
                    stage = ?failed.stage,
                    user = %user.id,
                    "atproto provisioning failed; taking the account back out"
                );
                let announced = match failed.stage {
                    IdentityStage::NothingLogged => None,
                    IdentityStage::IdentityLogged | IdentityStage::Submitted => {
                        failed.did.as_deref()
                    }
                };
                if failed.stage == IdentityStage::Submitted {
                    tracing::error!(
                        did = ?failed.did,
                        "the DID is registered at the PLC directory with no account behind it"
                    );
                }
                undo(pool, stores, commits, &user, announced).await;
                return Err(AccountError::Db(failed.error));
            }
        };
```

Remove the `let _ = commits;` line Task 2.3 added.

- [ ] **Step 3: Run the provisioning tests and watch them pass**

Run: `cargo test -p brolly-server --test provision > /tmp/prov.log 2>&1 && echo PASS; grep -E "^test |test result" /tmp/prov.log`
Expected: `PASS`, 5 passed.

- [ ] **Step 4: Every signup path still works**

Run (Docker up): `cargo test -p brolly-server --test auth_flow --test internal_api --test admin --test xrpc --no-fail-fast > /tmp/t.log 2>&1; grep -E "^test result|FAILED|panicked" /tmp/t.log`
Expected: every `test result: ok` — registration, the service API, the console's agent accounts and `registering_provisions_a_usable_atproto_identity` are unchanged in behaviour. **One exception that is not yours:** at plan time `server/tests/xrpc.rs` carries uncommitted work from another stream — a block of `validate`/`validationStatus` tests from line 5172 on. A failure inside that block (check the failing test's line with `grep -n "fn <name>" server/tests/xrpc.rs`) belongs to that work; note it and carry on. A failure anywhere else in the file is yours.

### Task 2.6: Lints, commit

**Files:** none new (the shared interface already reads `NewAccount`; see "Shared interfaces").

- [ ] **Step 1: The full suite**

Run (Docker up): `cargo test --workspace --no-fail-fast > /tmp/t.log 2>&1; grep -E "^test result|FAILED|panicked" /tmp/t.log | sort | uniq -c | head -40`
Expected: every `test result: ok` (rerun any single known flake once).

- [ ] **Step 2: Lints, commit, push**

```bash
cargo fmt --all && cargo fmt --all -- --check && \
cargo clippy --workspace --all-targets -- -D warnings > /tmp/clippy.log 2>&1 && \
./tools/check-doc-paths.sh && echo LINT-OK
```
Expected: `LINT-OK`.

```bash
git add migrations/20261130000001_identity_passwordless.sql identity/src/db.rs \
  identity/tests/persistence.rs server/src/provision.rs server/src/auth.rs \
  server/src/admin.rs server/src/bin/admin.rs server/tests/provision.rs
git diff --cached --stat
git commit -m "feat(provision): passwordless accounts, and no half-made ones

Email login (spec 2026-11-30, H4) makes accounts whose only credential is
a proven address: password_hash becomes nullable, and every read of it
treats NULL as matching nothing, after a dummy Argon2 run.

provision::account (now taking a NewAccount) cleans up after itself: a
failure after the row exists removes the row and the pod, with an #account
tombstone if the #identity event was logged. Before, a retry found an
account with a broken pod, on every signup path.

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
git push
```

## Chunk 3a: The pending login's storage, cookie and words

Nothing routes yet: this commit adds the cookie reader, the table and its queries, and the `en`/`nl` catalogue, each tested on its own. Chunk 3b puts pages and handlers on top.

### Task 3.1: `cookie_value` and `EMAIL_LOGIN_COOKIE` (H3)

**Files:**
- Modify: `identity/src/extract.rs` (`SESSION_COOKIE` doc stays; `session_token` becomes a wrapper; tests go in the existing `mod tests`)

- [ ] **Step 1: Write the failing tests**

Append inside `mod tests` in `identity/src/extract.rs`:

```rust
fn fields(raw: &str) -> Vec<&[u8]> {
    vec![raw.as_bytes()]
}

#[test]
fn the_email_login_cookie_is_read_by_its_literal_name() {
    assert_eq!(
        cookie_value(
            EMAIL_LOGIN_COOKIE,
            fields("a=1; __Host-brolly_email_login=abc; b=2")
        ),
        Some("abc".into())
    );
}

#[test]
fn a_lookalike_without_the_prefix_is_not_the_email_login_cookie() {
    // What a member subdomain can plant: no `__Host-`, any Domain.
    assert_eq!(
        cookie_value(EMAIL_LOGIN_COOKIE, fields("brolly_email_login=planted")),
        None
    );
    // Nor a percent-encoded prefix, which the browser does not police.
    assert_eq!(
        cookie_value(EMAIL_LOGIN_COOKIE, fields("__%48ost-brolly_email_login=x")),
        None
    );
}

#[test]
fn the_email_login_cookie_twice_is_no_cookie() {
    assert_eq!(
        cookie_value(
            EMAIL_LOGIN_COOKIE,
            fields("__Host-brolly_email_login=a; __Host-brolly_email_login=b")
        ),
        None
    );
}

#[test]
fn the_session_reader_is_unchanged() {
    assert_eq!(
        session_token(fields(
            "__Host-brolly_session=s; __Host-brolly_email_login=e"
        )),
        Some("s".into())
    );
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p brolly-identity --lib extract::tests > /tmp/t.log 2>&1; tail -20 /tmp/t.log`
Expected: compile error, `cannot find value EMAIL_LOGIN_COOKIE` / `cannot find function cookie_value`.

- [ ] **Step 3: Implement**

In `identity/src/extract.rs`, directly after `SESSION_COOKIE`, add the constant; replace the body of `session_token` with a call to the new general reader, which takes the old body with the name as a parameter:

```rust
/// The pending email login's browser secret (spec 2026-11-30, H3).
///
/// `__Host-` for the reason [`SESSION_COOKIE`] is: a page on a member
/// subdomain must not be able to plant its own secret on a visitor and walk
/// their waiting tab into the attacker's confirmed login. Read literally, with
/// [`cookie_value`], never through a decoding parser.
pub const EMAIL_LOGIN_COOKIE: &str = "__Host-brolly_email_login";

/// The value of the cookie called `name` across every `Cookie` field, read
/// literally: the name matched byte for byte, the value not decoded. The name
/// appearing twice is no cookie at all — see [`session_token`] for why that
/// fails closed.
pub fn cookie_value<'a>(
    name: &str,
    cookie_fields: impl IntoIterator<Item = &'a [u8]>,
) -> Option<String> {
    let mut values = cookie_fields
        .into_iter()
        .flat_map(|field| field.split(|byte| *byte == b';'))
        .filter_map(|pair| {
            let pair = pair.trim_ascii();
            let (found, value) = pair.split_at(pair.iter().position(|byte| *byte == b'=')?);
            if found == name.as_bytes() {
                value.get(1..)
            } else {
                None
            }
        });
    let value = values.next()?;
    if values.next().is_some() {
        return None;
    }
    std::str::from_utf8(value).ok().map(str::to_string)
}
```

and `session_token` keeps its doc comment with the body:

```rust
pub fn session_token<'a>(cookie_fields: impl IntoIterator<Item = &'a [u8]>) -> Option<String> {
    cookie_value(SESSION_COOKIE, cookie_fields)
}
```

- [ ] **Step 4: Run them to see them pass**

Run: `cargo test -p brolly-identity --lib extract > /tmp/t.log 2>&1 && tail -5 /tmp/t.log`
Expected: `test result: ok.` (the existing session tests too).

### Task 3.2: The `email_logins` table and its queries (H3)

**Files:**
- Create: `migrations/20261130000002_identity_email_logins.sql`
- Create: `identity/src/email_logins.rs`
- Modify: `identity/src/lib.rs` (add `pub mod email_logins;` after `pub mod did;`)
- Test: `identity/tests/email_logins.rs`

- [ ] **Step 1: Write the failing tests**

Create `identity/tests/email_logins.rs`:

```rust
//! The pending email login's storage (spec 2026-11-30, H3), against a real
//! Postgres.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use brolly_identity::db::MIGRATOR;
use brolly_identity::email_logins::{self, CodeResult, MatchResult, State};
use sqlx::PgPool;

async fn fresh() -> (brolly_test_support::TestDb, PgPool) {
    let db = brolly_test_support::postgres().await;
    MIGRATOR.run(&db.pool).await.expect("migrations run");
    let pool = db.pool.clone();
    (db, pool)
}

fn now() -> time::OffsetDateTime {
    time::OffsetDateTime::now_utc()
}

async fn start(pool: &PgPool) -> email_logins::Started {
    email_logins::start(pool, "Alice@Example.org", "/account", None, "en")
        .await
        .unwrap()
}

async fn row(pool: &PgPool, secret: &str) -> email_logins::PendingLogin {
    email_logins::by_browser(pool, secret)
        .await
        .unwrap()
        .unwrap()
}

async fn expire(pool: &PgPool, id: uuid::Uuid) {
    sqlx::query("UPDATE email_logins SET expires_at = now() - interval '1 second' WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
}

fn another(code: &str) -> String {
    if code == "000000" { "000001" } else { "000000" }.to_string()
}

#[tokio::test]
async fn a_start_is_found_by_its_browser_and_by_its_link_and_stores_only_hashes() {
    let (_db, pool) = fresh().await;
    let s = start(&pool).await;
    assert_eq!(s.code.len(), 6);
    assert!(s.code.chars().all(|c| c.is_ascii_digit()));
    assert!((100..1000).contains(&s.match_number));

    let found = row(&pool, &s.browser_secret).await;
    assert_eq!(found.id, s.id);
    assert_eq!(found.email.as_deref(), Some("alice@example.org"));
    assert_eq!(found.return_to, "/account");
    assert_eq!(found.state(now()), State::Pending);
    assert!(found.started_by(&s.browser_secret));
    assert!(!found.started_by("someone-else"));
    let by_link = email_logins::by_link(&pool, &s.link_token)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(by_link.id, s.id);
    assert!(
        email_logins::by_browser(&pool, "nope")
            .await
            .unwrap()
            .is_none()
    );

    let (browser, link, code): (String, String, String) =
        sqlx::query_as("SELECT browser_hash, link_hash, code_hash FROM email_logins")
            .fetch_one(&pool)
            .await
            .unwrap();
    for (stored, secret) in [
        (browser, &s.browser_secret),
        (link, &s.link_token),
        (code, &s.code),
    ] {
        assert!(
            !stored.contains(secret.as_str()),
            "a secret stored in the clear"
        );
    }
}

#[tokio::test]
async fn the_right_code_confirms_and_the_fifth_wrong_one_kills_the_row() {
    let (_db, pool) = fresh().await;
    let s = start(&pool).await;
    for _ in 0..4 {
        assert_eq!(
            email_logins::try_code(&pool, s.id, &another(&s.code))
                .await
                .unwrap(),
            CodeResult::Wrong
        );
    }
    assert_eq!(
        email_logins::try_code(&pool, s.id, &another(&s.code))
            .await
            .unwrap(),
        CodeResult::Dead
    );
    assert_eq!(
        row(&pool, &s.browser_secret).await.state(now()),
        State::Expired
    );
    assert_eq!(
        email_logins::try_code(&pool, s.id, &s.code).await.unwrap(),
        CodeResult::Dead
    );

    let s = start(&pool).await;
    assert_eq!(
        email_logins::try_code(&pool, s.id, &s.code).await.unwrap(),
        CodeResult::Right
    );
    assert_eq!(
        row(&pool, &s.browser_secret).await.state(now()),
        State::Confirmed
    );
}

#[tokio::test]
async fn the_number_has_three_tries_and_only_an_unconfirmed_row_takes_one() {
    let (_db, pool) = fresh().await;
    let s = start(&pool).await;
    let wrong = if s.match_number == 999 {
        998
    } else {
        s.match_number + 1
    };
    for expected in [MatchResult::Wrong, MatchResult::Wrong, MatchResult::Dead] {
        assert_eq!(
            email_logins::try_match(&pool, s.id, wrong).await.unwrap(),
            expected
        );
    }
    assert_eq!(
        email_logins::try_match(&pool, s.id, s.match_number)
            .await
            .unwrap(),
        MatchResult::Dead
    );

    let s = start(&pool).await;
    assert_eq!(
        email_logins::try_match(&pool, s.id, s.match_number)
            .await
            .unwrap(),
        MatchResult::Right
    );
    assert_eq!(
        row(&pool, &s.browser_secret).await.state(now()),
        State::Confirmed
    );
    assert_eq!(
        email_logins::try_match(&pool, s.id, s.match_number)
            .await
            .unwrap(),
        MatchResult::Dead,
        "a confirmed row takes no number"
    );
}

#[tokio::test]
async fn reissue_replaces_link_and_code_resets_code_tries_and_keeps_number_tries() {
    let (_db, pool) = fresh().await;
    let s = start(&pool).await;
    let wrong = if s.match_number == 999 {
        998
    } else {
        s.match_number + 1
    };
    email_logins::try_match(&pool, s.id, wrong).await.unwrap();
    email_logins::try_code(&pool, s.id, &another(&s.code))
        .await
        .unwrap();

    let (link, code) = email_logins::reissue(&pool, s.id).await.unwrap().unwrap();
    assert!(
        email_logins::by_link(&pool, &s.link_token)
            .await
            .unwrap()
            .is_none()
    );
    assert!(email_logins::by_link(&pool, &link).await.unwrap().is_some());
    let after = row(&pool, &s.browser_secret).await;
    assert_eq!(after.code_attempts, 0);
    assert_eq!(after.match_attempts, 1);
    assert_eq!(after.match_number, s.match_number);
    if code != s.code {
        assert_eq!(
            email_logins::try_code(&pool, s.id, &s.code).await.unwrap(),
            CodeResult::Wrong
        );
    }
    assert_eq!(
        email_logins::try_code(&pool, s.id, &code).await.unwrap(),
        CodeResult::Right
    );
    assert!(
        email_logins::reissue(&pool, s.id).await.unwrap().is_none(),
        "a confirmed row is not reissued"
    );
}

#[tokio::test]
async fn confirm_once_claim_once_and_completing_forgets_the_email() {
    let (_db, pool) = fresh().await;
    let s = start(&pool).await;
    let email = Some("alice@example.org".to_string());
    assert_eq!(
        email_logins::claim(&pool, s.id).await.unwrap(),
        None,
        "not confirmed yet"
    );
    assert!(email_logins::confirm(&pool, s.id).await.unwrap());
    assert!(!email_logins::confirm(&pool, s.id).await.unwrap());
    assert_eq!(email_logins::claim(&pool, s.id).await.unwrap(), email);
    assert_eq!(
        email_logins::claim(&pool, s.id).await.unwrap(),
        None,
        "one claim"
    );
    assert_eq!(
        row(&pool, &s.browser_secret).await.state(now()),
        State::Finished
    );

    // Released, it can be claimed again; completed, it cannot be released.
    email_logins::release(&pool, s.id).await.unwrap();
    assert_eq!(
        row(&pool, &s.browser_secret).await.state(now()),
        State::Confirmed
    );
    assert_eq!(email_logins::claim(&pool, s.id).await.unwrap(), email);
    email_logins::complete(&pool, s.id).await.unwrap();
    email_logins::release(&pool, s.id).await.unwrap();
    let done = row(&pool, &s.browser_secret).await;
    assert_eq!(done.state(now()), State::Finished);
    assert_eq!(done.email, None);
}

#[tokio::test]
async fn confirm_and_claim_takes_only_a_pending_row() {
    let (_db, pool) = fresh().await;
    let s = start(&pool).await;
    let email = Some("alice@example.org".to_string());
    assert_eq!(
        email_logins::confirm_and_claim(&pool, s.id).await.unwrap(),
        email
    );
    assert_eq!(
        row(&pool, &s.browser_secret).await.state(now()),
        State::Finished
    );
    assert_eq!(
        email_logins::confirm_and_claim(&pool, s.id).await.unwrap(),
        None
    );
    assert_eq!(email_logins::claim(&pool, s.id).await.unwrap(), None);
}

#[tokio::test]
async fn an_expired_row_confirms_nothing_and_the_sweep_takes_it() {
    let (_db, pool) = fresh().await;
    let old = start(&pool).await;
    let live = start(&pool).await;
    expire(&pool, old.id).await;
    assert!(!email_logins::confirm(&pool, old.id).await.unwrap());
    assert!(
        email_logins::reissue(&pool, old.id)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(email_logins::sweep(&pool).await.unwrap(), 1);
    assert!(
        email_logins::by_browser(&pool, &old.browser_secret)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        email_logins::by_browser(&pool, &live.browser_secret)
            .await
            .unwrap()
            .is_some()
    );
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p brolly-identity --test email_logins > /tmp/t.log 2>&1; tail -20 /tmp/t.log`
Expected: compile error, `could not find email_logins in brolly_identity`.

- [ ] **Step 3: Write the migration**

Create `migrations/20261130000002_identity_email_logins.sql`:

```sql
-- Pending email logins (spec 2026-11-30, H3). Operational state that lives
-- fifteen minutes: a row is a login somebody asked for by email and has not
-- finished. Secrets are stored hashed, like sessions. The email sits in plain
-- text only until finish, which NULLs it; the row stays until `expires_at`
-- so a second tab can say "finished elsewhere", and a sweep every five
-- minutes deletes every expired row. Nothing about an unconfirmed or failed
-- attempt outlives its fifteen minutes.
CREATE TABLE email_logins (
    id             UUID PRIMARY KEY,
    -- SHA-256 of the waiting browser's `__Host-brolly_email_login` secret.
    browser_hash   TEXT NOT NULL,
    -- SHA-256 of the link token; replaced on resend.
    link_hash      TEXT NOT NULL UNIQUE,
    -- SHA-256 of "<id>:<6-digit code>"; replaced on resend.
    code_hash      TEXT NOT NULL,
    code_attempts  SMALLINT NOT NULL DEFAULT 0,
    -- Shown on the waiting tab, typed on a link page in another browser.
    match_number   SMALLINT NOT NULL CHECK (match_number BETWEEN 100 AND 999),
    -- Over the row's whole life: resend keeps it.
    match_attempts SMALLINT NOT NULL DEFAULT 0,
    email          TEXT,
    return_to      TEXT NOT NULL,
    -- The redirect_uri the login is for; NULL from /login.
    site           TEXT,
    locale         TEXT NOT NULL CHECK (locale IN ('en', 'nl')),
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at     TIMESTAMPTZ NOT NULL,
    confirmed_at   TIMESTAMPTZ,
    finished_at    TIMESTAMPTZ
);

CREATE INDEX email_logins_browser_idx ON email_logins (browser_hash);
CREATE INDEX email_logins_expires_idx ON email_logins (expires_at);
```

- [ ] **Step 4: Write the module**

Create `identity/src/email_logins.rs`:

```rust
//! Pending email logins (spec 2026-11-30, H3): every query on
//! `email_logins`.
//!
//! A row moves `pending → confirmed → finished`, or dies by expiring. Every
//! write is guarded in SQL by the state it moves from, so two tabs racing for
//! one row get one winner and one `false`.

use crate::db::{DbError, generate_secret, hash_secret};
use sqlx::PgPool;
use uuid::Uuid;

/// How long a pending login lives after its last send.
pub const LIFETIME: time::Duration = time::Duration::minutes(15);
/// Wrong codes a row takes; the last of them expires it.
pub const CODE_TRIES: i16 = 5;
/// Wrong numbers a row takes over its whole life; the last expires it.
pub const MATCH_TRIES: i16 = 3;

const COLUMNS: &str = "id, browser_hash, match_number, match_attempts, code_attempts, \
     email, return_to, site, locale, expires_at, confirmed_at, finished_at";

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct PendingLogin {
    pub id: Uuid,
    pub browser_hash: String,
    pub match_number: i16,
    pub match_attempts: i16,
    pub code_attempts: i16,
    pub email: Option<String>,
    pub return_to: String,
    pub site: Option<String>,
    pub locale: String,
    pub expires_at: time::OffsetDateTime,
    pub confirmed_at: Option<time::OffsetDateTime>,
    pub finished_at: Option<time::OffsetDateTime>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Pending,
    Confirmed,
    Finished,
    Expired,
}

impl PendingLogin {
    /// Expiry outranks everything: a finished row past its time is gone.
    pub fn state(&self, now: time::OffsetDateTime) -> State {
        if self.expires_at <= now {
            State::Expired
        } else if self.finished_at.is_some() {
            State::Finished
        } else if self.confirmed_at.is_some() {
            State::Confirmed
        } else {
            State::Pending
        }
    }

    /// Is `browser_secret` the one this row was started with?
    pub fn started_by(&self, browser_secret: &str) -> bool {
        constant_time_eq(
            hash_secret(browser_secret).as_bytes(),
            self.browser_hash.as_bytes(),
        )
    }
}

/// What a start hands back: the secrets exist only here and in the email.
pub struct Started {
    pub id: Uuid,
    pub browser_secret: String,
    pub link_token: String,
    pub code: String,
    pub match_number: i16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeResult {
    Right,
    Wrong,
    /// No live row, or this wrong code was its last.
    Dead,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchResult {
    Right,
    Wrong,
    /// No live unconfirmed row, or this wrong number was its last.
    Dead,
}

/// The code's stored form: salted with the row id, so one code's hash says
/// nothing about another row. Six digits are 10⁶ guesses for whoever reads
/// the table during a row's fifteen minutes (spec H7); the window is the
/// defence.
pub fn hash_code(id: Uuid, code: &str) -> String {
    hash_secret(&format!("{id}:{code}"))
}

fn new_code() -> String {
    format!("{:06}", rand::random_range(0..1_000_000u32))
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn expires() -> time::OffsetDateTime {
    time::OffsetDateTime::now_utc() + LIFETIME
}

pub async fn start(
    pool: &PgPool,
    email: &str,
    return_to: &str,
    site: Option<&str>,
    locale: &str,
) -> Result<Started, DbError> {
    let id = Uuid::new_v4();
    let browser_secret = generate_secret();
    let link_token = generate_secret();
    let code = new_code();
    let match_number: i16 = rand::random_range(100..1000);
    sqlx::query(
        "INSERT INTO email_logins
           (id, browser_hash, link_hash, code_hash, match_number, email, return_to, site, locale, expires_at)
         VALUES ($1, $2, $3, $4, $5, lower($6), $7, $8, $9, $10)",
    )
    .bind(id)
    .bind(hash_secret(&browser_secret))
    .bind(hash_secret(&link_token))
    .bind(hash_code(id, &code))
    .bind(match_number)
    .bind(email)
    .bind(return_to)
    .bind(site)
    .bind(locale)
    .bind(expires())
    .execute(pool)
    .await?;
    Ok(Started {
        id,
        browser_secret,
        link_token,
        code,
        match_number,
    })
}

pub async fn by_browser(
    pool: &PgPool,
    browser_secret: &str,
) -> Result<Option<PendingLogin>, DbError> {
    let sql = format!("SELECT {COLUMNS} FROM email_logins WHERE browser_hash = $1");
    Ok(sqlx::query_as::<_, PendingLogin>(&sql)
        .bind(hash_secret(browser_secret))
        .fetch_optional(pool)
        .await?)
}

pub async fn by_link(pool: &PgPool, link_token: &str) -> Result<Option<PendingLogin>, DbError> {
    let sql = format!("SELECT {COLUMNS} FROM email_logins WHERE link_hash = $1");
    Ok(sqlx::query_as::<_, PendingLogin>(&sql)
        .bind(hash_secret(link_token))
        .fetch_optional(pool)
        .await?)
}

/// A new link and code for a live, unconfirmed row: the old ones die, the
/// code tries and the clock restart, the number and its tries stay.
pub async fn reissue(pool: &PgPool, id: Uuid) -> Result<Option<(String, String)>, DbError> {
    let link = generate_secret();
    let code = new_code();
    let updated = sqlx::query(
        "UPDATE email_logins
            SET link_hash = $2, code_hash = $3, code_attempts = 0, expires_at = $4
          WHERE id = $1 AND confirmed_at IS NULL AND finished_at IS NULL AND expires_at > now()",
    )
    .bind(id)
    .bind(hash_secret(&link))
    .bind(hash_code(id, &code))
    .bind(expires())
    .execute(pool)
    .await?;
    Ok((updated.rows_affected() == 1).then_some((link, code)))
}

/// `false`: the row was not pending.
pub async fn confirm(pool: &PgPool, id: Uuid) -> Result<bool, DbError> {
    let updated = sqlx::query(
        "UPDATE email_logins SET confirmed_at = now()
          WHERE id = $1 AND confirmed_at IS NULL AND finished_at IS NULL AND expires_at > now()",
    )
    .bind(id)
    .execute(pool)
    .await?;
    Ok(updated.rows_affected() == 1)
}

pub async fn try_code(pool: &PgPool, id: Uuid, code: &str) -> Result<CodeResult, DbError> {
    let mut tx = pool.begin().await?;
    let row: Option<(String, i16)> = sqlx::query_as(
        "SELECT code_hash, code_attempts FROM email_logins
          WHERE id = $1 AND finished_at IS NULL AND expires_at > now()
          FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((stored, attempts)) = row else {
        return Ok(CodeResult::Dead);
    };
    if constant_time_eq(hash_code(id, code.trim()).as_bytes(), stored.as_bytes()) {
        sqlx::query(
            "UPDATE email_logins SET confirmed_at = coalesce(confirmed_at, now()) WHERE id = $1",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        return Ok(CodeResult::Right);
    }
    let attempts = attempts + 1;
    let dead = attempts >= CODE_TRIES;
    sqlx::query(
        "UPDATE email_logins
            SET code_attempts = $2,
                expires_at = CASE WHEN $3 THEN now() - interval '1 second' ELSE expires_at END
          WHERE id = $1",
    )
    .bind(id)
    .bind(attempts)
    .bind(dead)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(if dead {
        CodeResult::Dead
    } else {
        CodeResult::Wrong
    })
}

pub async fn try_match(pool: &PgPool, id: Uuid, number: i16) -> Result<MatchResult, DbError> {
    let mut tx = pool.begin().await?;
    let row: Option<(i16, i16)> = sqlx::query_as(
        "SELECT match_number, match_attempts FROM email_logins
          WHERE id = $1 AND confirmed_at IS NULL AND finished_at IS NULL AND expires_at > now()
          FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((stored, attempts)) = row else {
        return Ok(MatchResult::Dead);
    };
    if stored == number {
        sqlx::query("UPDATE email_logins SET confirmed_at = now() WHERE id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        return Ok(MatchResult::Right);
    }
    let attempts = attempts + 1;
    let dead = attempts >= MATCH_TRIES;
    sqlx::query(
        "UPDATE email_logins
            SET match_attempts = $2,
                expires_at = CASE WHEN $3 THEN now() - interval '1 second' ELSE expires_at END
          WHERE id = $1",
    )
    .bind(id)
    .bind(attempts)
    .bind(dead)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(if dead {
        MatchResult::Dead
    } else {
        MatchResult::Wrong
    })
}

/// Claim a confirmed row for one finish (spec H3, "Finishing claims the row
/// first"), returning its email. `None`: it was not confirmed, it expired, or
/// another finish holds it. A claimed row reads `finished`, so the waiting
/// tab's poll never starts a second finish while this one provisions.
pub async fn claim(pool: &PgPool, id: Uuid) -> Result<Option<String>, DbError> {
    let claimed: Option<(Option<String>,)> = sqlx::query_as(
        "UPDATE email_logins SET finished_at = now()
          WHERE id = $1 AND confirmed_at IS NOT NULL AND finished_at IS NULL
            AND expires_at > now()
          RETURNING email",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(claimed.and_then(|(email,)| email))
}

/// A pending row straight to confirmed and claimed, in one statement: the
/// same-browser link confirm, where nothing may interleave. `None`: the row
/// was not pending.
pub async fn confirm_and_claim(pool: &PgPool, id: Uuid) -> Result<Option<String>, DbError> {
    let claimed: Option<(Option<String>,)> = sqlx::query_as(
        "UPDATE email_logins SET confirmed_at = now(), finished_at = now()
          WHERE id = $1 AND confirmed_at IS NULL AND finished_at IS NULL
            AND expires_at > now()
          RETURNING email",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(claimed.and_then(|(email,)| email))
}

/// Give a claim back when the work after it did not log anybody in, so the
/// row can be finished again until it expires. A completed row (email
/// already forgotten) is never released.
pub async fn release(pool: &PgPool, id: Uuid) -> Result<(), DbError> {
    sqlx::query("UPDATE email_logins SET finished_at = NULL WHERE id = $1 AND email IS NOT NULL")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// The login succeeded: forget the address. The row stays, `finished`, until
/// the sweep, so another tab can say "finished elsewhere".
pub async fn complete(pool: &PgPool, id: Uuid) -> Result<(), DbError> {
    sqlx::query("UPDATE email_logins SET email = NULL WHERE id = $1 AND finished_at IS NOT NULL")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Delete every expired row; how many went.
pub async fn sweep(pool: &PgPool) -> Result<u64, DbError> {
    Ok(
        sqlx::query("DELETE FROM email_logins WHERE expires_at <= now()")
            .execute(pool)
            .await?
            .rows_affected(),
    )
}
```

Add `pub mod email_logins;` to `identity/src/lib.rs` after `pub mod did;`.

- [ ] **Step 5: Run them to see them pass**

Run: `export DOCKER_HOST=unix://$HOME/.orbstack/run/docker.sock; cargo test -p brolly-identity --test email_logins > /tmp/t.log 2>&1 && tail -5 /tmp/t.log`
Expected: `test result: ok. 7 passed`.

### Task 3.3: The locale and its catalogue (H5)

**Files:**
- Create: `server/src/email_login/locale.rs`
- Modify: `server/src/email_login/mod.rs` (add `pub mod locale;` under the existing `use` lines)

- [ ] **Step 1: Write the failing tests**

Create `server/src/email_login/locale.rs` containing, for now, only the tests module (the implementation goes above it in Step 3):

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_locales_wins_over_the_browser() {
        assert_eq!(Locale::negotiate(Some("nl en"), Some("en")), Locale::Nl);
        assert_eq!(Locale::negotiate(Some("fr nl-BE"), Some("en")), Locale::Nl);
    }

    #[test]
    fn accept_language_is_ranked_by_q() {
        assert_eq!(
            Locale::negotiate(None, Some("en;q=0.5, nl;q=0.9")),
            Locale::Nl
        );
        assert_eq!(
            Locale::negotiate(None, Some("fr, nl-NL;q=0.8, en;q=0.7")),
            Locale::Nl
        );
        assert_eq!(Locale::negotiate(None, Some("nl;q=0, en")), Locale::En);
    }

    #[test]
    fn nothing_supported_is_english() {
        assert_eq!(Locale::negotiate(None, None), Locale::En);
        assert_eq!(Locale::negotiate(Some("fr"), Some("de, *")), Locale::En);
        assert_eq!(Locale::from_tag("xx"), Locale::En);
    }

    #[test]
    fn tags_round_trip() {
        for locale in [Locale::En, Locale::Nl] {
            assert_eq!(Locale::from_tag(locale.tag()), locale);
        }
    }

    #[test]
    fn both_catalogues_are_filled() {
        // A blank string is a forgotten translation.
        for locale in [Locale::En, Locale::Nl] {
            let t = locale.text();
            for s in [
                t.wait_heading,
                t.number_label,
                t.mail_ignore_before,
                t.done_body,
            ] {
                assert!(!s.trim().is_empty(), "{locale:?}");
            }
        }
        assert_ne!(
            Locale::En.text().wait_heading,
            Locale::Nl.text().wait_heading
        );
    }
}
```

and add `pub mod locale;` to `server/src/email_login/mod.rs`.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p brolly-server --lib email_login::locale > /tmp/t.log 2>&1; tail -20 /tmp/t.log`
Expected: compile error, `cannot find type Locale`.

- [ ] **Step 3: Implement**

Put this above the tests module in `server/src/email_login/locale.rs`:

```rust
//! The email login's two languages (spec 2026-11-30, H5): the email and the
//! new pages only. A string that wraps a value is split into `_before` and
//! `_after`, because Dutch and English put the value in different places;
//! an `_after` carries its own leading space when it needs one.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Locale {
    En,
    Nl,
}

pub struct Text {
    pub wait_heading: &'static str,
    pub wait_sent: &'static str,
    pub wait_for_site: &'static str,
    pub wait_match: &'static str,
    pub code_label: &'static str,
    pub code_submit: &'static str,
    pub opened_link: &'static str,
    pub resend: &'static str,
    pub wait_help: &'static str,
    pub wrong_code: &'static str,
    pub limited_before: &'static str,
    pub limited_after: &'static str,
    pub link_heading_before: &'static str,
    pub link_heading_here: &'static str,
    pub link_heading_elsewhere: &'static str,
    pub number_label: &'static str,
    pub confirm: &'static str,
    pub wrong_number: &'static str,
    pub expired_heading: &'static str,
    pub expired_body: &'static str,
    pub link_expired_heading: &'static str,
    pub link_expired_body: &'static str,
    pub finished_heading: &'static str,
    pub finished_body: &'static str,
    pub done_heading: &'static str,
    pub done_body: &'static str,
    pub already_heading: &'static str,
    pub disabled_heading: &'static str,
    pub disabled_body: &'static str,
    pub not_email_heading: &'static str,
    pub not_email_body: &'static str,
    pub subject_prefix: &'static str,
    pub mail_requested_before: &'static str,
    pub mail_requested_after: &'static str,
    pub mail_code: &'static str,
    pub mail_link: &'static str,
    pub mail_valid: &'static str,
    pub mail_new_account_before: &'static str,
    pub mail_new_account_after: &'static str,
    pub mail_ignore_before: &'static str,
    pub mail_ignore_after: &'static str,
}

const EN: Text = Text {
    wait_heading: "Check your email",
    wait_sent: "We sent a link and a code to",
    wait_for_site: "You are logging in to",
    wait_match: "If you open the link on another device, it will ask for this number:",
    code_label: "Or type the code from the email",
    code_submit: "Log in",
    opened_link: "I have opened the link",
    resend: "Send a new email",
    wait_help: "Nothing arrived? Check the address and your spam folder, or go back and try again.",
    wrong_code: "That code is wrong.",
    limited_before: "Too many login emails. Try again in",
    limited_after: "minutes.",
    link_heading_before: "Log in to",
    link_heading_here: "?",
    link_heading_elsewhere: " on another device?",
    number_label: "The number shown in the tab where you started",
    confirm: "Confirm",
    wrong_number: "That number does not match. Check the tab where you started.",
    expired_heading: "This login has expired",
    expired_body: "Go back to the site and try again.",
    link_expired_heading: "This link has expired or was already used",
    link_expired_body: "Start again from the site you were logging in to.",
    finished_heading: "You are logged in in another tab",
    finished_body: "You can close this one.",
    done_heading: "Done",
    done_body: "Go back to the tab where you started.",
    already_heading: "Already confirmed",
    disabled_heading: "This account is disabled",
    disabled_body: "Contact the people who run this server.",
    not_email_heading: "That does not look like an email address",
    not_email_body: "Go back and check it.",
    subject_prefix: "Your login code for",
    mail_requested_before: "A login to",
    mail_requested_after: " was requested with this address.",
    mail_code: "Your code:",
    mail_link: "Or open this link:",
    mail_valid: "Valid for 15 minutes.",
    mail_new_account_before: "This will create an account on",
    mail_new_account_after: ".",
    mail_ignore_before: "If you did not ask for this, ignore this email. Nobody can log in \
        without the code or the link. Never give the code or the number to anyone;",
    mail_ignore_after: " will never ask for them.",
};

const NL: Text = Text {
    wait_heading: "Kijk in je e-mail",
    wait_sent: "We hebben een link en een code gestuurd naar",
    wait_for_site: "Je logt in bij",
    wait_match: "Open je de link op een ander apparaat? Dan wordt om dit nummer gevraagd:",
    code_label: "Of typ de code uit de e-mail",
    code_submit: "Inloggen",
    opened_link: "Ik heb de link geopend",
    resend: "Stuur een nieuwe e-mail",
    wait_help: "Niets ontvangen? Controleer het adres en je spammap, of ga terug en probeer het opnieuw.",
    wrong_code: "Die code klopt niet.",
    limited_before: "Te veel inlogmails. Probeer het over",
    limited_after: "minuten opnieuw.",
    link_heading_before: "Inloggen bij",
    link_heading_here: "?",
    link_heading_elsewhere: " op een ander apparaat?",
    number_label: "Het nummer in het tabblad waar je begon",
    confirm: "Bevestigen",
    wrong_number: "Dat nummer klopt niet. Kijk in het tabblad waar je begon.",
    expired_heading: "Deze inlogpoging is verlopen",
    expired_body: "Ga terug naar de site en probeer het opnieuw.",
    link_expired_heading: "Deze link is verlopen of al gebruikt",
    link_expired_body: "Begin opnieuw vanaf de site waar je wilde inloggen.",
    finished_heading: "Je bent ingelogd in een ander tabblad",
    finished_body: "Je kunt dit tabblad sluiten.",
    done_heading: "Klaar",
    done_body: "Ga terug naar het tabblad waar je begon.",
    already_heading: "Al bevestigd",
    disabled_heading: "Dit account is uitgeschakeld",
    disabled_body: "Neem contact op met de beheerders van deze server.",
    not_email_heading: "Dat lijkt geen e-mailadres",
    not_email_body: "Ga terug en controleer het.",
    subject_prefix: "Je inlogcode voor",
    mail_requested_before: "Met dit adres is gevraagd om in te loggen bij",
    mail_requested_after: ".",
    mail_code: "Je code:",
    mail_link: "Of open deze link:",
    mail_valid: "15 minuten geldig.",
    mail_new_account_before: "Hiermee maak je een account aan op",
    mail_new_account_after: ".",
    mail_ignore_before: "Heb je hier niet om gevraagd? Negeer deze e-mail dan. Niemand kan \
        inloggen zonder de code of de link. Geef de code of het nummer nooit aan iemand;",
    mail_ignore_after: " zal er nooit om vragen.",
};

impl Locale {
    /// `ui_locales` (space-separated, the client's order) first, then
    /// `Accept-Language` by q-value (header order breaks ties), then English.
    pub fn negotiate(ui_locales: Option<&str>, accept_language: Option<&str>) -> Locale {
        if let Some(found) = ui_locales.and_then(|v| v.split_whitespace().find_map(supported)) {
            return found;
        }
        let mut ranked: Vec<(f32, Locale)> = accept_language
            .unwrap_or_default()
            .split(',')
            .filter_map(|entry| {
                let mut parts = entry.trim().split(';');
                let locale = supported(parts.next()?.trim())?;
                let q = parts
                    .find_map(|p| p.trim().strip_prefix("q="))
                    .and_then(|q| q.parse::<f32>().ok())
                    .unwrap_or(1.0);
                (q > 0.0).then_some((q, locale))
            })
            .collect();
        // Stable: equal q keeps header order.
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
        ranked.first().map_or(Locale::En, |(_, locale)| *locale)
    }

    pub fn tag(self) -> &'static str {
        match self {
            Locale::En => "en",
            Locale::Nl => "nl",
        }
    }

    pub fn from_tag(tag: &str) -> Locale {
        supported(tag).unwrap_or(Locale::En)
    }

    pub fn text(self) -> &'static Text {
        match self {
            Locale::En => &EN,
            Locale::Nl => &NL,
        }
    }
}

fn supported(tag: &str) -> Option<Locale> {
    match tag.split(['-', '_']).next()?.to_ascii_lowercase().as_str() {
        "en" => Some(Locale::En),
        "nl" => Some(Locale::Nl),
        _ => None,
    }
}
```

The English copy avoids apostrophes on purpose: askama escapes `'` to `&#39;`, and the tests match page text literally.

- [ ] **Step 4: Run them to see them pass**

Run: `cargo test -p brolly-server --lib email_login::locale > /tmp/t.log 2>&1 && tail -5 /tmp/t.log`
Expected: `test result: ok. 5 passed`.

### Task 3.4: Lints, commit, push

- [ ] **Step 1: Lint**

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings > /tmp/clippy.log 2>&1 && ./tools/check-doc-paths.sh
```
Expected: no output from clippy past `Finished`; doc-paths silent. `locale.rs`'s `Text` fields are not all read yet: if clippy reports `dead_code` for them, they are read in Chunk 3b; put `#[allow(dead_code)] // read by the pages, chunk 3b` on `pub mod locale;` in `mod.rs` and remove it in Task 3.9.

- [ ] **Step 2: Commit and push**

```bash
git add identity/src/extract.rs identity/src/lib.rs identity/src/email_logins.rs \
        identity/tests/email_logins.rs migrations/20261130000002_identity_email_logins.sql \
        server/src/email_login/locale.rs server/src/email_login/mod.rs
git commit -m "feat(email-login): the pending login's table, cookie and words

A pending email login is a fifteen-minute row bound to the browser that
started it by a __Host- cookie (spec 2026-11-30, H3). This lands the table,
every query on it (each guarded in SQL by the state it moves from), the
literal cookie reader generalised from the session's, and the en/nl
catalogue. Nothing routes to it yet.

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
git push
```

---

## Chunk 3b: The pages, the handlers and the flow tests

### Task 3.5: The flow tests, failing

**Files:**
- Create: `server/tests/email_login.rs`

- [ ] **Step 1: Write the tests**

Create `server/tests/email_login.rs`. The `AppState` literal is `password_reset.rs`'s with chunk 1's `email_login` field; keep it in step with that file when either changes.

```rust
//! Email login, for known emails (spec 2026-11-30, H3–H5): the waiting tab,
//! the link in this browser and in another, the code, resend, expiry.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use brolly_identity::db;
use brolly_identity::extract::{EMAIL_LOGIN_COOKIE, SESSION_COOKIE};
use brolly_server::email_login::EmailLogin;
use brolly_server::mailer::{Message, Outbox};
use brolly_server::{AppState, FrontEnd, app};
use http_body_util::BodyExt;
use tower::ServiceExt;

struct Harness {
    db: brolly_test_support::TestDb,
    _dir: tempfile::TempDir,
    router: axum::Router,
    outbox: Outbox,
}

async fn harness() -> Harness {
    let (config, outbox) = EmailLogin::capture(false);
    build(Some(config), outbox).await
}

async fn build(email_login: Option<EmailLogin>, outbox: Outbox) -> Harness {
    let db = brolly_test_support::postgres().await;
    db::MIGRATOR.run(&db.pool).await.expect("migrations");
    let dir = tempfile::tempdir().expect("tempdir");
    let state = AppState {
        pool: db.pool.clone(),
        base_domain: "brolly.test".into(),
        instance_name: "brolly.test".to_string(),
        instance_description: "A private community server.".to_string(),
        source_url: brolly_server::SOURCE_URL_DEFAULT.to_string(),
        terms_url: None,
        privacy_url: None,
        theme_css: false,
        public_registration: false,
        front_end: FrontEnd::default(),
        limiter: std::sync::Arc::new(brolly_server::ratelimit::Limiter::new()),
        www_redirect: None,
        max_upload_bytes: brolly_domain::media::MAX_UPLOAD_BYTES,
        pod_quota_bytes: brolly_domain::media::DEFAULT_POD_QUOTA_BYTES,
        stores: std::sync::Arc::new(
            brolly_store::StoreManager::open(dir.path(), 4, 60).expect("stores"),
        ),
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
        issuer_discovery: std::sync::Arc::new(
            brolly_server::client_metadata::StaticDocuments::default(),
        ),
        issuer_jwks: std::sync::Arc::new(brolly_server::client_metadata::StaticDocuments::default()),
        webid_documents: std::sync::Arc::new(
            brolly_server::client_metadata::StaticDocuments::default(),
        ),
        email_login: email_login.map(std::sync::Arc::new),
    };
    // Absolute, so the static files resolve whatever directory cargo runs
    // the test from (the JavaScript test below needs them).
    let router = app(state, concat!(env!("CARGO_MANIFEST_DIR"), "/static"));
    Harness {
        db,
        _dir: dir,
        router,
        outbox,
    }
}

struct Reply {
    status: StatusCode,
    location: Option<String>,
    set_cookies: Vec<String>,
    body: String,
}

impl Reply {
    /// `name=value` of a cookie the response set.
    fn cookie(&self, name: &str) -> Option<String> {
        self.set_cookies
            .iter()
            .find(|c| c.starts_with(&format!("{name}=")))
            .map(|c| c.split(';').next().unwrap_or_default().to_string())
    }
}

async fn send(h: &Harness, request: Request<Body>) -> Reply {
    let response = h.router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let location = response
        .headers()
        .get(header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let set_cookies = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .map(str::to_string)
        .collect();
    let body = String::from_utf8_lossy(&response.into_body().collect().await.unwrap().to_bytes())
        .to_string();
    Reply {
        status,
        location,
        set_cookies,
        body,
    }
}

fn get(path: &str, cookie: Option<&str>) -> Request<Body> {
    let mut request = Request::builder().uri(path);
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    request.body(Body::empty()).unwrap()
}

fn post_form(path: &str, body: &str, cookie: Option<&str>) -> Request<Body> {
    let mut request = Request::builder()
        .method("POST")
        .uri(path)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    request.body(Body::from(body.to_string())).unwrap()
}

fn enc(s: &str) -> String {
    form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

/// Start from `/login`; the waiting browser's `name=value` cookie.
async fn start(h: &Harness, email: &str) -> String {
    let reply = send(
        h,
        post_form("/login/email", &format!("email={}", enc(email)), None),
    )
    .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    assert_eq!(reply.location.as_deref(), Some("/login/email/wait"));
    reply
        .cookie(EMAIL_LOGIN_COOKIE)
        .expect("the waiting browser's cookie")
}

async fn mail(h: &Harness, n: usize) -> Vec<Message> {
    let messages = h.outbox.wait_for(n).await;
    assert_eq!(messages.len(), n, "expected {n} emails");
    messages
}

fn token(m: &Message) -> String {
    m.text
        .split("?t=")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_string()
}

fn code(m: &Message) -> String {
    m.subject.rsplit(' ').next().unwrap().to_string()
}

fn link(m: &Message) -> String {
    format!("/login/email/link?t={}", token(m))
}

async fn number(h: &Harness, cookie: &str) -> i16 {
    let page = send(h, get("/login/email/wait", Some(cookie))).await;
    page.body.split("class=\"match-number\">").nth(1).unwrap()[..3]
        .parse()
        .unwrap()
}

async fn status_of(h: &Harness, cookie: &str) -> String {
    let reply = send(h, get("/login/email/status", Some(cookie))).await;
    let value: serde_json::Value = serde_json::from_str(&reply.body).unwrap();
    value["state"].as_str().unwrap().to_string()
}

async fn known(h: &Harness, username: &str, email: &str) -> db::User {
    db::create_passwordless_user(&h.db.pool, username, email, "member")
        .await
        .unwrap()
}

/// The session the reply set, resolved: the login really happened.
async fn logged_in_as(h: &Harness, reply: &Reply) -> String {
    let cookie = reply.cookie(SESSION_COOKIE).expect("a session cookie");
    let token = cookie.split_once('=').unwrap().1;
    db::user_for_session(&h.db.pool, token)
        .await
        .unwrap()
        .unwrap()
        .username
}

fn wrong_code(code: &str) -> &'static str {
    if code == "000000" { "000001" } else { "000000" }
}

#[tokio::test]
async fn a_known_email_gets_one_email_with_a_link_and_a_code() {
    let h = harness().await;
    known(&h, "alice", "alice@example.org").await;
    let reply = send(
        &h,
        post_form("/login/email", "email=Alice%40Example.org", None),
    )
    .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    let raw = reply
        .set_cookies
        .iter()
        .find(|c| c.starts_with(EMAIL_LOGIN_COOKIE))
        .unwrap();
    for attribute in [
        "HttpOnly",
        "Secure",
        "SameSite=Lax",
        "Path=/",
        "Max-Age=900",
    ] {
        assert!(raw.contains(attribute), "{raw}");
    }
    let m = mail(&h, 1).await;
    assert_eq!(m[0].to, "alice@example.org");
    assert!(
        m[0].subject
            .starts_with("Your login code for brolly.test: "),
        "{}",
        m[0].subject
    );
    assert!(
        m[0].text.contains("A login to brolly.test was requested"),
        "{}",
        m[0].text
    );
    assert!(
        m[0].text
            .contains("https://brolly.test/login/email/link?t=")
    );
    assert!(m[0].text.contains("Valid for 15 minutes."));
    assert!(!m[0].text.contains("create an account"));
    assert!(m[0].html.contains(&code(&m[0])));
}

#[tokio::test]
async fn the_link_in_the_waiting_browser_confirms_and_finishes_there() {
    let h = harness().await;
    known(&h, "alice", "alice@example.org").await;
    let cookie = start(&h, "alice@example.org").await;
    let m = mail(&h, 1).await;

    let page = send(&h, get(&link(&m[0]), Some(&cookie))).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains(">Confirm<"), "{}", page.body);
    assert!(!page.body.contains("name=\"number\""));
    assert_eq!(
        status_of(&h, &cookie).await,
        "pending",
        "opening the link confirms nothing"
    );

    let done = send(
        &h,
        post_form(
            "/login/email/link",
            &format!("t={}", token(&m[0])),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(done.status, StatusCode::SEE_OTHER, "{}", done.body);
    assert_eq!(done.location.as_deref(), Some("/account"));
    assert_eq!(logged_in_as(&h, &done).await, "alice");

    assert_eq!(status_of(&h, &cookie).await, "finished");
    let wait = send(&h, get("/login/email/wait", Some(&cookie))).await;
    assert!(wait.body.contains("in another tab"), "{}", wait.body);
}

#[tokio::test]
async fn the_link_in_another_browser_asks_for_the_number_and_the_waiting_tab_finishes() {
    let h = harness().await;
    known(&h, "alice", "alice@example.org").await;
    let cookie = start(&h, "alice@example.org").await;
    let m = mail(&h, 1).await;

    let page = send(&h, get(&link(&m[0]), None)).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("name=\"number\""), "{}", page.body);
    assert!(page.body.contains("on another device"));

    let n = number(&h, &cookie).await;
    let confirmed = send(
        &h,
        post_form(
            "/login/email/link",
            &format!("t={}&number={n}", token(&m[0])),
            None,
        ),
    )
    .await;
    assert_eq!(confirmed.status, StatusCode::OK);
    assert!(
        confirmed
            .body
            .contains("Go back to the tab where you started")
    );
    assert!(
        confirmed.cookie(SESSION_COOKIE).is_none(),
        "the other browser gets no session"
    );
    assert_eq!(status_of(&h, &cookie).await, "confirmed");

    let again = send(&h, get(&link(&m[0]), None)).await;
    assert!(again.body.contains("Already confirmed"), "{}", again.body);

    let finished = send(&h, post_form("/login/email/finish", "", Some(&cookie))).await;
    assert_eq!(finished.status, StatusCode::SEE_OTHER, "{}", finished.body);
    assert_eq!(logged_in_as(&h, &finished).await, "alice");
}

#[tokio::test]
async fn the_code_confirms_and_finishes_and_five_wrong_codes_kill_the_login() {
    let h = harness().await;
    known(&h, "alice", "alice@example.org").await;

    let cookie = start(&h, "alice@example.org").await;
    let m = mail(&h, 1).await;
    let reply = send(
        &h,
        post_form(
            "/login/email/code",
            &format!("code={}", code(&m[0])),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    assert_eq!(logged_in_as(&h, &reply).await, "alice");

    let cookie = start(&h, "alice@example.org").await;
    let m = mail(&h, 2).await;
    let right = code(&m[1]);
    let bad = format!("code={}", wrong_code(&right));
    for _ in 0..4 {
        let reply = send(&h, post_form("/login/email/code", &bad, Some(&cookie))).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(reply.body.contains("That code is wrong."));
    }
    assert_eq!(
        send(&h, post_form("/login/email/code", &bad, Some(&cookie)))
            .await
            .status,
        StatusCode::GONE
    );
    assert_eq!(status_of(&h, &cookie).await, "expired");
    let late = send(
        &h,
        post_form("/login/email/code", &format!("code={right}"), Some(&cookie)),
    )
    .await;
    assert_eq!(late.status, StatusCode::GONE);
}

#[tokio::test]
async fn without_email_login_the_routes_are_absent() {
    let h = build(None, Outbox::default()).await;
    assert_eq!(
        send(&h, post_form("/login/email", "email=a%40b.example", None))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(&h, get("/login/email/wait", None)).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn a_cross_origin_post_is_refused() {
    let h = harness().await;
    let request = Request::builder()
        .method("POST")
        .uri("/login/email/code")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(header::ORIGIN, "https://evil.example")
        .body(Body::from("code=123456"))
        .unwrap();
    assert_eq!(send(&h, request).await.status, StatusCode::FORBIDDEN);
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p brolly-server --test email_login > /tmp/t.log 2>&1; tail -20 /tmp/t.log`
Expected: every test fails — `POST /login/email` answers 404 (no route) where 303 is expected, or `create_passwordless_user`'s users have no route to log in. `without_email_login_the_routes_are_absent` passes already; that is fine.

### Task 3.6: The pages, the email and the poll

**Files:**
- Modify: `server/templates/base.html:2` (`<html lang="{% block lang %}en{% endblock %}">`)
- Create: `server/templates/email_login/wait.html`, `link.html`, `notice.html`, `_message.html`, `message.txt`
- Create: `server/src/email_login/pages.rs`
- Create: `server/static/email-login.js`
- Modify: `server/static/brolly.css` (one rule under `/* --- auth surfaces --- */`)

- [ ] **Step 1: Let a page name its language**

In `server/templates/base.html`, change `<html lang="en">` to `<html lang="{% block lang %}en{% endblock %}">`. Every existing page keeps `en`.

- [ ] **Step 2: The templates**

`server/templates/email_login/wait.html`:

```html
{% extends "base.html" %}
{% block lang %}{{ lang }}{% endblock %}
{% block title %}{{ t.wait_heading }} — {{ chrome.instance_name }}{% endblock %}
{% block header %}{% endblock %}
{% block footer %}{% endblock %}

{% block content %}
<div class="door">
  <div class="door-name">
    <div class="door-name-top">
      <h1>{{ chrome.instance_name }}</h1>
    </div>
    <p class="fine-print fine-print-wide">{% include "_fine_print.html" %}</p>
  </div>

  <div class="door-act">
    <div class="wrap">
      <h2>{{ t.wait_heading }}</h2>
      <p class="lede">{{ t.wait_sent }} <strong>{{ email }}</strong>.</p>
      <p>{{ t.wait_for_site }} <strong>{{ site }}</strong>.</p>

      {% if let Some(minutes) = limited_minutes %}
      <p class="error" role="alert">{{ t.limited_before }} {{ minutes }} {{ t.limited_after }}</p>
      {% endif %}
      {% if let Some(message) = error %}
      <p class="error" role="alert">{{ message }}</p>
      {% endif %}

      {% if let Some(number) = match_number %}
      <p>{{ t.wait_match }}</p>
      <p class="match-number">{{ number }}</p>

      <form method="post" action="/login/email/code" class="stack-form">
        <div class="field">
          <label for="code">{{ t.code_label }}</label>
          <input type="text" id="code" name="code" inputmode="numeric" autocomplete="one-time-code" maxlength="6" required>
        </div>
        <button type="submit" class="button button-primary">{{ t.code_submit }}</button>
      </form>

      {# The poll (email-login.js) submits this form on "confirmed"; without
         script, the button is the poll. #}
      <form method="post" action="/login/email/finish" id="finish-form" data-finished-text="{{ t.finished_body }}" data-expired-text="{{ t.expired_body }}">
        <noscript><button type="submit" class="button">{{ t.opened_link }}</button></noscript>
      </form>
      <p id="status" role="status" aria-live="polite"></p>

      <form method="post" action="/login/email/resend">
        <button type="submit" class="button">{{ t.resend }}</button>
      </form>
      {% endif %}

      <p class="fine-print">{{ t.wait_help }}</p>
      <p class="fine-print fine-print-narrow">{% include "_fine_print.html" %}</p>
    </div>
  </div>
</div>
<script src="/static/email-login.js" defer></script>
{% endblock %}
```

`server/templates/email_login/link.html`:

```html
{% extends "base.html" %}
{% block lang %}{{ lang }}{% endblock %}
{% block title %}{{ t.link_heading_before }} {{ site }}{% if ask_number %}{{ t.link_heading_elsewhere }}{% else %}{{ t.link_heading_here }}{% endif %} — {{ chrome.instance_name }}{% endblock %}
{% block header %}{% endblock %}
{% block footer %}{% endblock %}

{% block content %}
<div class="door">
  <div class="door-name">
    <div class="door-name-top">
      <h1>{{ chrome.instance_name }}</h1>
    </div>
    <p class="fine-print fine-print-wide">{% include "_fine_print.html" %}</p>
  </div>

  <div class="door-act">
    <div class="wrap">
      <h2>{{ t.link_heading_before }} {{ site }}{% if ask_number %}{{ t.link_heading_elsewhere }}{% else %}{{ t.link_heading_here }}{% endif %}</h2>
      {% if let Some(message) = error %}
      <p class="error" role="alert">{{ message }}</p>
      {% endif %}
      {# Opening this page changes nothing: a mail scanner that fetches every
         link confirms nothing (spec H3). The button, or the number, does. #}
      <form method="post" action="/login/email/link" class="stack-form">
        <input type="hidden" name="t" value="{{ token }}">
        {% if ask_number %}
        <div class="field">
          <label for="number">{{ t.number_label }}</label>
          <input type="text" id="number" name="number" inputmode="numeric" maxlength="3" autocomplete="off" required>
        </div>
        {% endif %}
        <button type="submit" class="button button-primary">{{ t.confirm }}</button>
      </form>
      <p class="fine-print fine-print-narrow">{% include "_fine_print.html" %}</p>
    </div>
  </div>
</div>
{% endblock %}
```

`server/templates/email_login/notice.html`:

```html
{% extends "base.html" %}
{% block lang %}{{ lang }}{% endblock %}
{% block title %}{{ heading }} — {{ chrome.instance_name }}{% endblock %}
{% block header %}{% endblock %}
{% block footer %}{% endblock %}

{% block content %}
<div class="door">
  <div class="door-name">
    <div class="door-name-top">
      <h1>{{ chrome.instance_name }}</h1>
    </div>
    <p class="fine-print fine-print-wide">{% include "_fine_print.html" %}</p>
  </div>

  <div class="door-act">
    <div class="wrap">
      <h2>{{ heading }}</h2>
      <p class="lede">{{ body }}</p>
      <p class="fine-print fine-print-narrow">{% include "_fine_print.html" %}</p>
    </div>
  </div>
</div>
{% endblock %}
```

`server/templates/email_login/message.txt`:

```
{{ t.mail_requested_before }} {{ site }}{{ t.mail_requested_after }}

{{ t.mail_code }} {{ code }}

{{ t.mail_link }}
{{ link }}

{{ t.mail_valid }}
{% if new_account %}
{{ t.mail_new_account_before }} {{ instance }}{{ t.mail_new_account_after }}
{% endif %}
{{ t.mail_ignore_before }} {{ instance }}{{ t.mail_ignore_after }}
```

`server/templates/email_login/_message.html` (underscored: an email, not a page, so the page invariants — one `h1`, `.wrap` — don't apply):

```html
{# The login email's HTML part (spec 2026-11-30, H5). No images, no
   tracking, no stylesheet: plain text in tags. #}
<!DOCTYPE html>
<html lang="{{ lang }}">
<head><meta charset="utf-8"><title>{{ t.subject_prefix }} {{ instance }}</title></head>
<body>
<p>{{ t.mail_requested_before }} {{ site }}{{ t.mail_requested_after }}</p>
<p>{{ t.mail_code }} <strong>{{ code }}</strong></p>
<p>{{ t.mail_link }}<br><a href="{{ link }}">{{ link }}</a></p>
<p>{{ t.mail_valid }}</p>
{% if new_account %}<p>{{ t.mail_new_account_before }} {{ instance }}{{ t.mail_new_account_after }}</p>{% endif %}
<p>{{ t.mail_ignore_before }} {{ instance }}{{ t.mail_ignore_after }}</p>
</body>
</html>
```

- [ ] **Step 3: The page structs and the email**

Create `server/src/email_login/pages.rs`:

```rust
//! The email login's pages and its email (spec 2026-11-30, H3, H5).

use super::locale::{Locale, Text};
use crate::Chrome;
use crate::mailer::Message;
use askama::Template;

#[derive(Template)]
#[template(path = "email_login/wait.html")]
pub struct WaitPage<'a> {
    pub chrome: Chrome<'a>,
    pub lang: &'static str,
    pub t: &'static Text,
    pub email: &'a str,
    pub site: &'a str,
    /// `None` when no row was written (a limited start, chunk 6): no
    /// number, no forms.
    pub match_number: Option<i16>,
    pub error: Option<&'a str>,
    pub limited_minutes: Option<u64>,
}

#[derive(Template)]
#[template(path = "email_login/link.html")]
pub struct LinkPage<'a> {
    pub chrome: Chrome<'a>,
    pub lang: &'static str,
    pub t: &'static Text,
    pub site: &'a str,
    pub token: &'a str,
    /// Another browser: ask for the waiting tab's number (spec H3).
    pub ask_number: bool,
    pub error: Option<&'a str>,
}

/// Every page that only says something.
#[derive(Clone, Copy, Debug)]
pub enum Notice {
    Expired,
    LinkExpired,
    Finished,
    Done,
    AlreadyConfirmed,
    Disabled,
    NotAnEmail,
}

#[derive(Template)]
#[template(path = "email_login/notice.html")]
pub struct NoticePage<'a> {
    pub chrome: Chrome<'a>,
    pub lang: &'static str,
    pub heading: &'static str,
    pub body: &'static str,
}

impl<'a> NoticePage<'a> {
    pub fn new(chrome: Chrome<'a>, locale: Locale, notice: Notice) -> Self {
        let t = locale.text();
        let (heading, body) = match notice {
            Notice::Expired => (t.expired_heading, t.expired_body),
            Notice::LinkExpired => (t.link_expired_heading, t.link_expired_body),
            Notice::Finished => (t.finished_heading, t.finished_body),
            Notice::Done => (t.done_heading, t.done_body),
            Notice::AlreadyConfirmed => (t.already_heading, t.done_body),
            Notice::Disabled => (t.disabled_heading, t.disabled_body),
            Notice::NotAnEmail => (t.not_email_heading, t.not_email_body),
        };
        NoticePage {
            chrome,
            lang: locale.tag(),
            heading,
            body,
        }
    }
}

#[derive(Template)]
#[template(path = "email_login/message.txt", escape = "none")]
struct MessageText<'a> {
    t: &'static Text,
    instance: &'a str,
    site: &'a str,
    link: &'a str,
    code: &'a str,
    new_account: bool,
}

#[derive(Template)]
#[template(path = "email_login/_message.html")]
struct MessageHtml<'a> {
    lang: &'static str,
    t: &'static Text,
    instance: &'a str,
    site: &'a str,
    link: &'a str,
    code: &'a str,
    new_account: bool,
}

/// What goes in the email. `site` is the full `redirect_uri`, or the
/// instance from `/login`; never `client_name` (spec H5).
pub struct Email<'a> {
    pub to: &'a str,
    pub instance: &'a str,
    pub site: &'a str,
    pub link: &'a str,
    pub code: &'a str,
    /// The new-account line (chunk 5).
    pub new_account: bool,
    pub locale: Locale,
}

impl Email<'_> {
    pub fn render(&self) -> Result<Message, askama::Error> {
        let t = self.locale.text();
        let text = MessageText {
            t,
            instance: self.instance,
            site: self.site,
            link: self.link,
            code: self.code,
            new_account: self.new_account,
        }
        .render()?;
        let html = MessageHtml {
            lang: self.locale.tag(),
            t,
            instance: self.instance,
            site: self.site,
            link: self.link,
            code: self.code,
            new_account: self.new_account,
        }
        .render()?;
        Ok(Message {
            to: self.to.to_string(),
            subject: format!("{} {}: {}", t.subject_prefix, self.instance, self.code),
            text,
            html,
        })
    }
}
```

Add `mod pages;` to `server/src/email_login/mod.rs`.

- [ ] **Step 4: The poll**

Create `server/static/email-login.js`:

```js
// The waiting tab's poll (spec 2026-11-30, H3). Every two seconds it asks
// where this browser's pending login stands: confirmed elsewhere, it submits
// the finish form; finished in another tab or expired, it says so and stops.
// Without script, the form's own button does the same job.
(() => {
  const form = document.getElementById('finish-form');
  const status = document.getElementById('status');
  if (!form || !status) return;
  // A form this page submits (the code, send again, finish) is already
  // moving the login on; a poll racing it would only start a second finish.
  let stopped = false;
  document.addEventListener('submit', () => {
    stopped = true;
  });
  const poll = async () => {
    if (stopped) return;
    try {
      const response = await fetch('/login/email/status', {
        credentials: 'same-origin',
        cache: 'no-store',
      });
      if (response.ok) {
        const { state } = await response.json();
        if (state === 'confirmed') {
          form.submit();
          return;
        }
        if (state === 'finished') {
          status.textContent = form.dataset.finishedText;
          return;
        }
        if (state === 'expired') {
          status.textContent = form.dataset.expiredText;
          return;
        }
      }
    } catch (_) {
      // A dropped connection is not an answer; ask again.
    }
    setTimeout(poll, 2000);
  };
  setTimeout(poll, 2000);
})();
```

- [ ] **Step 5: The number's style**

In `server/static/brolly.css`, after the `.auth-card` rules under `/* --- auth surfaces --- */`:

```css
/* The email login's match number (spec 2026-11-30, H3): read on one screen,
   typed on another. */
.match-number {
  font-size: var(--txt-2);
  font-weight: 700;
  letter-spacing: 0.2em;
  font-variant-numeric: tabular-nums;
}
```

- [ ] **Step 6: Check the invariants still hold for the new templates**

Run: `cargo test -p brolly-server --test ui_invariants > /tmp/t.log 2>&1; tail -20 /tmp/t.log`
Expected: one failure only — `every_form_post_is_same_origin_checked`, naming one of the `/login/email/*` actions (which one depends on directory order; the routes and list come in Task 3.7). Every other invariant passes: one `h1` and a `.wrap` per page, no literal colours, the stylesheet count unchanged (`.js` is not a stylesheet).

### Task 3.7: The handlers and the routes

**Files:**
- Modify: `server/src/email_login/mod.rs` (helpers, `routes()`)
- Create: `server/src/email_login/flow.rs`, `server/src/email_login/account.rs`
- Modify: `server/src/auth.rs` (`safe_next` and `session_cookie` → `pub(crate)`)
- Modify: `server/src/lib.rs` (door group merge; `SAME_ORIGIN_FORMS`)

- [ ] **Step 1: The shared plumbing in `mod.rs`**

Add below the `EmailLogin` impl in `server/src/email_login/mod.rs`:

(`mod pages;` is already there from Task 3.6.)

```rust
mod account;
mod flow;

use crate::AppState;
use axum::Router;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum_extra::extract::cookie::{Cookie, SameSite};
use brolly_identity::db::DbError;
use brolly_identity::email_logins::{self, PendingLogin};
use brolly_identity::extract;

// Chunk 7's `authorize` trigger is the first caller outside this module; it
// removes this `allow`.
#[allow(unused_imports)]
pub(crate) use flow::begin;

/// The email login's routes (spec 2026-11-30, H3). Merged into the door
/// group, so `apex_only` wraps them; every handler answers 404 while email
/// login is off.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/login/email", post(flow::start_from_login))
        .route("/login/email/wait", get(flow::wait))
        .route("/login/email/status", get(flow::status))
        .route("/login/email/code", post(flow::code))
        .route("/login/email/resend", post(flow::resend))
        .route(
            "/login/email/link",
            get(flow::link_page).post(flow::link_confirm),
        )
        .route("/login/email/finish", post(flow::finish))
}

/// An email address, lowercased, or `None`: one `@`, a non-empty local part,
/// a dotted domain, no whitespace, at most 254 bytes. Deliberately loose —
/// the mail server is the real check, and the email is the proof.
pub fn parse_email(raw: &str) -> Option<String> {
    let email = raw.trim().to_lowercase();
    if email.len() > 254 || email.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let (local, domain) = email.split_once('@')?;
    let valid = !local.is_empty()
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.');
    valid.then_some(email)
}

fn accept_language(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::ACCEPT_LANGUAGE)
        .and_then(|v| v.to_str().ok())
}

/// This browser's pending-login secret, read literally.
fn browser_secret(headers: &HeaderMap) -> Option<String> {
    extract::cookie_value(
        extract::EMAIL_LOGIN_COOKIE,
        headers
            .get_all(header::COOKIE)
            .iter()
            .map(HeaderValue::as_bytes),
    )
}

async fn waiting_row(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<Option<PendingLogin>, DbError> {
    match browser_secret(headers) {
        Some(secret) => email_logins::by_browser(&state.pool, &secret).await,
        None => Ok(None),
    }
}

/// Everything the `__Host-` prefix requires, for fifteen minutes.
fn browser_cookie(secret: String) -> Cookie<'static> {
    let mut cookie = Cookie::new(extract::EMAIL_LOGIN_COOKIE, secret);
    cookie.set_http_only(true);
    cookie.set_secure(true);
    cookie.set_same_site(SameSite::Lax);
    cookie.set_path("/");
    cookie.set_max_age(email_logins::LIFETIME);
    cookie
}

fn with_cookie(mut response: Response, cookie: &Cookie<'_>) -> Response {
    if let Ok(value) = HeaderValue::from_str(&cookie.to_string()) {
        response.headers_mut().append(header::SET_COOKIE, value);
    }
    response
}

/// What the page and the email call the site: the full `redirect_uri`, or
/// the instance from `/login`.
fn site_label(state: &AppState, row: &PendingLogin) -> String {
    row.site
        .clone()
        .unwrap_or_else(|| state.instance_name.clone())
}

fn not_found() -> Response {
    (StatusCode::NOT_FOUND, "not found").into_response()
}

fn server_error() -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "Something went wrong. Try again.",
    )
        .into_response()
}

#[cfg(test)]
mod parse_tests {
    use super::parse_email;

    #[test]
    fn addresses_are_lowercased_and_loosely_checked() {
        assert_eq!(
            parse_email(" Jane.Doe+x@Example.ORG "),
            Some("jane.doe+x@example.org".into())
        );
        for bad in [
            "",
            "jane",
            "@example.org",
            "jane@",
            "jane@example",
            "a@b@c.org",
            "ja ne@x.org",
            "jane@.org",
            "jane@x.org.",
        ] {
            assert_eq!(parse_email(bad), None, "{bad:?}");
        }
    }
}
```

- [ ] **Step 2: Account resolution**

Create `server/src/email_login/account.rs`:

```rust
//! Who a proven email logs in as (spec 2026-11-30, H4). Chunk 3 handles
//! the known, verified account; chunks 4 and 5 replace the two
//! `Unavailable` arms.

use crate::AppState;
use brolly_identity::db::{self, DbError, User};

pub(super) enum Resolved {
    LogIn(User),
    Disabled,
    /// Nothing to log in to yet: the finish answers as for an expired login.
    Unavailable,
}

pub(super) async fn resolve(state: &AppState, email: &str) -> Result<Resolved, DbError> {
    Ok(match db::find_by_email(&state.pool, email).await? {
        Some(user) if !user.is_active() => Resolved::Disabled,
        Some(user) if user.email_verified => Resolved::LogIn(user),
        // Chunk 4: the password-or-new-account step.
        Some(_) => Resolved::Unavailable,
        // Chunk 5: signup, under `BROLLY_EMAIL_SIGNUP`.
        None => Resolved::Unavailable,
    })
}
```

- [ ] **Step 3: The handlers**

Create `server/src/email_login/flow.rs`:

```rust
//! The email login's handlers (spec 2026-11-30, H3).

use super::locale::Locale;
use super::pages::{Email, LinkPage, Notice, NoticePage, WaitPage};
use super::{
    EmailLogin, accept_language, account, browser_cookie, browser_secret, not_found, parse_email,
    server_error, site_label, waiting_row, with_cookie,
};
use crate::auth::{safe_next, session_cookie};
use crate::ratelimit::ClientKey;
use crate::{AppState, render};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::{Extension, Form, Json};
use brolly_identity::db::{self, User};
use brolly_identity::email_logins::{self, CodeResult, MatchResult, PendingLogin, State as Row};
use serde::Deserialize;
use std::sync::Arc;

fn now() -> time::OffsetDateTime {
    time::OffsetDateTime::now_utc()
}

fn notice(state: &AppState, locale: Locale, status: StatusCode, notice: Notice) -> Response {
    (
        status,
        render(&NoticePage::new(state.chrome(), locale, notice)),
    )
        .into_response()
}

fn wait_page(
    state: &AppState,
    row: &PendingLogin,
    locale: Locale,
    error: Option<&str>,
    status: StatusCode,
) -> Response {
    let site = site_label(state, row);
    let page = WaitPage {
        chrome: state.chrome(),
        lang: locale.tag(),
        t: locale.text(),
        email: row.email.as_deref().unwrap_or_default(),
        site: &site,
        match_number: Some(row.match_number),
        error,
        limited_minutes: None,
    };
    (status, render(&page)).into_response()
}

fn link_page_for(
    state: &AppState,
    row: &PendingLogin,
    locale: Locale,
    token: &str,
    ask_number: bool,
    error: Option<&str>,
    status: StatusCode,
) -> Response {
    let site = site_label(state, row);
    let page = LinkPage {
        chrome: state.chrome(),
        lang: locale.tag(),
        t: locale.text(),
        site: &site,
        token,
        ask_number,
        error,
    };
    (status, render(&page)).into_response()
}

/// Start a pending login and send its email in the background. The one start
/// path: `/login`'s form here, `authorize` in chunk 7. `client` keys the send
/// gates (chunk 6).
pub(crate) async fn begin(
    state: &AppState,
    config: Arc<EmailLogin>,
    email: String,
    return_to: String,
    site: Option<String>,
    locale: Locale,
    _client: &str,
) -> Response {
    // Chunk 6: the send gates, checked here before anything is written.
    let started = match email_logins::start(
        &state.pool,
        &email,
        &return_to,
        site.as_deref(),
        locale.tag(),
    )
    .await
    {
        Ok(started) => started,
        Err(e) => {
            tracing::error!(error = %e, "starting an email login failed");
            return server_error();
        }
    };
    let site = site.unwrap_or_else(|| state.instance_name.clone());
    send_in_background(
        state,
        config,
        email,
        &started.link_token,
        &started.code,
        site,
        locale,
    );
    with_cookie(
        Redirect::to("/login/email/wait").into_response(),
        &browser_cookie(started.browser_secret),
    )
}

/// Decide and send in a spawned task, never in the request: a request that
/// waited on the account lookup or on SMTP would take longer exactly when
/// the address gets mail (spec H5). Nothing about the address is logged.
fn send_in_background(
    state: &AppState,
    config: Arc<EmailLogin>,
    email: String,
    link_token: &str,
    code: &str,
    site: String,
    locale: Locale,
) {
    let pool = state.pool.clone();
    let instance = state.instance_name.clone();
    let link = format!(
        "https://{}/login/email/link?t={link_token}",
        state.base_domain
    );
    let code = code.to_string();
    tokio::spawn(async move {
        let new_account = match db::find_by_email(&pool, &email).await {
            Ok(Some(_)) => false,
            // Chunk 5: with `config.signup`, the email with the new-account line.
            Ok(None) => return,
            Err(e) => {
                tracing::error!(error = %e, "looking up an email login's address failed");
                return;
            }
        };
        let message = match (Email {
            to: &email,
            instance: &instance,
            site: &site,
            link: &link,
            code: &code,
            new_account,
            locale,
        })
        .render()
        {
            Ok(message) => message,
            Err(e) => {
                tracing::error!(error = %e, "rendering a login email failed");
                return;
            }
        };
        if let Err(e) = config.mailer.send(&config.from, message).await {
            tracing::error!(error = %e, "sending a login email failed");
        }
    });
}

#[derive(Deserialize)]
pub struct EmailForm {
    email: String,
}

#[derive(Deserialize, Default)]
pub struct NextParam {
    next: Option<String>,
}

/// `POST /login/email`
pub async fn start_from_login(
    State(state): State<AppState>,
    Query(query): Query<NextParam>,
    Extension(ClientKey(client)): Extension<ClientKey>,
    headers: HeaderMap,
    Form(form): Form<EmailForm>,
) -> Response {
    let Some(config) = state.email_login.clone() else {
        return not_found();
    };
    let locale = Locale::negotiate(None, accept_language(&headers));
    let Some(email) = parse_email(&form.email) else {
        return notice(
            &state,
            locale,
            StatusCode::UNPROCESSABLE_ENTITY,
            Notice::NotAnEmail,
        );
    };
    let return_to = safe_next(query.next.as_deref())
        .unwrap_or("/account")
        .to_string();
    begin(&state, config, email, return_to, None, locale, &client).await
}

/// The waiting browser's row while it is pending or confirmed; otherwise the
/// answer to give instead.
async fn live_row(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<(PendingLogin, Locale), Response> {
    if state.email_login.is_none() {
        return Err(not_found());
    }
    let fallback = Locale::negotiate(None, accept_language(headers));
    let row = match waiting_row(state, headers).await {
        Ok(row) => row,
        Err(e) => {
            tracing::error!(error = %e, "reading a pending email login failed");
            return Err(server_error());
        }
    };
    let Some(row) = row else {
        return Err(notice(state, fallback, StatusCode::GONE, Notice::Expired));
    };
    let locale = Locale::from_tag(&row.locale);
    match row.state(now()) {
        Row::Pending | Row::Confirmed => Ok((row, locale)),
        Row::Finished => Err(notice(state, locale, StatusCode::OK, Notice::Finished)),
        Row::Expired => Err(notice(state, locale, StatusCode::GONE, Notice::Expired)),
    }
}

/// `GET /login/email/wait`
pub async fn wait(State(state): State<AppState>, headers: HeaderMap) -> Response {
    match live_row(&state, &headers).await {
        Ok((row, locale)) => wait_page(&state, &row, locale, None, StatusCode::OK),
        Err(answer) => answer,
    }
}

/// `GET /login/email/status`
pub async fn status(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if state.email_login.is_none() {
        return not_found();
    }
    let label = match waiting_row(&state, &headers).await {
        Ok(Some(row)) => match row.state(now()) {
            Row::Pending => "pending",
            Row::Confirmed => "confirmed",
            Row::Finished => "finished",
            Row::Expired => "expired",
        },
        Ok(None) => "expired",
        Err(e) => {
            tracing::error!(error = %e, "reading a pending email login failed");
            return server_error();
        }
    };
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(serde_json::json!({ "state": label })),
    )
        .into_response()
}

#[derive(Deserialize)]
pub struct CodeForm {
    code: String,
}

/// `POST /login/email/code`
pub async fn code(
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(form): Form<CodeForm>,
) -> Response {
    let (row, locale) = match live_row(&state, &headers).await {
        Ok(live) => live,
        Err(answer) => return answer,
    };
    if row.state(now()) == Row::Confirmed {
        return finish_row(&state, row, locale).await;
    }
    // Chunk 6: the `EmailCodeAddress` gate, consulted here.
    match email_logins::try_code(&state.pool, row.id, &form.code).await {
        Ok(CodeResult::Right) => finish_row(&state, row, locale).await,
        Ok(CodeResult::Wrong) => wait_page(
            &state,
            &row,
            locale,
            Some(locale.text().wrong_code),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        Ok(CodeResult::Dead) => notice(&state, locale, StatusCode::GONE, Notice::Expired),
        Err(e) => {
            tracing::error!(error = %e, "checking an email login code failed");
            server_error()
        }
    }
}

/// `POST /login/email/resend`
pub async fn resend(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let (row, locale) = match live_row(&state, &headers).await {
        Ok(live) => live,
        Err(answer) => return answer,
    };
    let back = Redirect::to("/login/email/wait").into_response();
    let Some(config) = state.email_login.clone() else {
        return not_found();
    };
    if row.state(now()) == Row::Confirmed {
        return back;
    }
    // Chunk 6: the send gates, as in `begin`.
    match email_logins::reissue(&state.pool, row.id).await {
        Ok(Some((link, code))) => {
            let email = row.email.clone().unwrap_or_default();
            let site = site_label(&state, &row);
            send_in_background(&state, config, email, &link, &code, site, locale);
            // The row's fifteen minutes restarted; so does this browser's
            // binding to it, or the cookie would die before the new link.
            match browser_secret(&headers) {
                Some(secret) => with_cookie(back, &browser_cookie(secret)),
                None => back,
            }
        }
        Ok(None) => back,
        Err(e) => {
            tracing::error!(error = %e, "reissuing an email login failed");
            server_error()
        }
    }
}

/// The row a link token names while it is pending or confirmed; otherwise
/// the "expired or used" answer.
async fn link_row(
    state: &AppState,
    headers: &HeaderMap,
    token: Option<&str>,
) -> Result<(PendingLogin, Locale), Response> {
    if state.email_login.is_none() {
        return Err(not_found());
    }
    let fallback = Locale::negotiate(None, accept_language(headers));
    let gone = |locale| notice(state, locale, StatusCode::GONE, Notice::LinkExpired);
    let Some(token) = token.filter(|t| !t.is_empty()) else {
        return Err(gone(fallback));
    };
    let row = match email_logins::by_link(&state.pool, token).await {
        Ok(row) => row,
        Err(e) => {
            tracing::error!(error = %e, "reading a pending email login failed");
            return Err(server_error());
        }
    };
    let Some(row) = row else {
        return Err(gone(fallback));
    };
    let locale = Locale::from_tag(&row.locale);
    match row.state(now()) {
        Row::Pending | Row::Confirmed => Ok((row, locale)),
        Row::Finished | Row::Expired => Err(gone(locale)),
    }
}

fn is_waiting_browser(headers: &HeaderMap, row: &PendingLogin) -> bool {
    browser_secret(headers).is_some_and(|secret| row.started_by(&secret))
}

#[derive(Deserialize)]
pub struct LinkQuery {
    t: Option<String>,
}

/// `GET /login/email/link` — changes nothing.
pub async fn link_page(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<LinkQuery>,
) -> Response {
    let (row, locale) = match link_row(&state, &headers, query.t.as_deref()).await {
        Ok(live) => live,
        Err(answer) => return answer,
    };
    let token = query.t.as_deref().unwrap_or_default();
    if is_waiting_browser(&headers, &row) {
        link_page_for(&state, &row, locale, token, false, None, StatusCode::OK)
    } else if row.state(now()) == Row::Confirmed {
        notice(&state, locale, StatusCode::OK, Notice::AlreadyConfirmed)
    } else {
        link_page_for(&state, &row, locale, token, true, None, StatusCode::OK)
    }
}

#[derive(Deserialize)]
pub struct LinkForm {
    t: String,
    #[serde(default)]
    number: Option<String>,
}

/// `POST /login/email/link`
pub async fn link_confirm(
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(form): Form<LinkForm>,
) -> Response {
    let (row, locale) = match link_row(&state, &headers, Some(&form.t)).await {
        Ok(live) => live,
        Err(answer) => return answer,
    };
    if is_waiting_browser(&headers, &row) {
        // The browser that asked: finish in this tab. The client completes
        // from IndexedDB; the waiting tab reads `finished`. A pending row is
        // confirmed and claimed in one statement, so the waiting tab's poll
        // cannot start a second finish while this one provisions.
        if row.state(now()) == Row::Confirmed {
            return finish_row(&state, row, locale).await;
        }
        return match email_logins::confirm_and_claim(&state.pool, row.id).await {
            Ok(Some(email)) => finish_claimed(&state, row, locale, email).await,
            Ok(None) => notice(&state, locale, StatusCode::GONE, Notice::LinkExpired),
            Err(e) => {
                tracing::error!(error = %e, "confirming an email login failed");
                server_error()
            }
        };
    }
    if row.state(now()) == Row::Confirmed {
        return notice(&state, locale, StatusCode::OK, Notice::AlreadyConfirmed);
    }
    let wrong = || {
        link_page_for(
            &state,
            &row,
            locale,
            &form.t,
            true,
            Some(locale.text().wrong_number),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
    };
    // Something that is not a three-digit number is a typo, not a guess: it
    // is answered as wrong and costs no try.
    let Some(number) = form
        .number
        .as_deref()
        .map(str::trim)
        .filter(|n| n.len() == 3)
        .and_then(|n| n.parse::<i16>().ok())
    else {
        return wrong();
    };
    match email_logins::try_match(&state.pool, row.id, number).await {
        Ok(MatchResult::Right) => notice(&state, locale, StatusCode::OK, Notice::Done),
        Ok(MatchResult::Wrong) => wrong(),
        Ok(MatchResult::Dead) => notice(&state, locale, StatusCode::GONE, Notice::LinkExpired),
        Err(e) => {
            tracing::error!(error = %e, "checking an email login number failed");
            server_error()
        }
    }
}

/// `POST /login/email/finish`
pub async fn finish(State(state): State<AppState>, headers: HeaderMap) -> Response {
    match live_row(&state, &headers).await {
        Ok((row, locale)) if row.state(now()) == Row::Confirmed => {
            finish_row(&state, row, locale).await
        }
        Ok(_) => Redirect::to("/login/email/wait").into_response(),
        Err(answer) => answer,
    }
}

/// A confirmed row, in the browser that started it: claim it (one finish
/// wins; a claimed row reads `finished`), then finish it.
async fn finish_row(state: &AppState, row: PendingLogin, locale: Locale) -> Response {
    match email_logins::claim(&state.pool, row.id).await {
        Ok(Some(email)) => finish_claimed(state, row, locale, email).await,
        Ok(None) => notice(state, locale, StatusCode::OK, Notice::Finished),
        Err(e) => {
            tracing::error!(error = %e, "claiming an email login failed");
            server_error()
        }
    }
}

/// A row this request has claimed: find the account and log in. Anything
/// short of a login releases the claim, so the row can be finished again
/// until it expires.
async fn finish_claimed(
    state: &AppState,
    row: PendingLogin,
    locale: Locale,
    email: String,
) -> Response {
    let answer = match account::resolve(state, &email).await {
        Ok(account::Resolved::LogIn(user)) => return log_in(state, &row, user).await,
        Ok(account::Resolved::Disabled) => {
            notice(state, locale, StatusCode::FORBIDDEN, Notice::Disabled)
        }
        Ok(account::Resolved::Unavailable) => {
            notice(state, locale, StatusCode::GONE, Notice::Expired)
        }
        Err(e) => {
            tracing::error!(error = %e, "resolving an email login's account failed");
            server_error()
        }
    };
    release(state, &row).await;
    answer
}

/// Give the claim back; a failure here only means the row waits for the
/// sweep.
async fn release(state: &AppState, row: &PendingLogin) {
    if let Err(e) = email_logins::release(&state.pool, row.id).await {
        tracing::error!(error = %e, "releasing an email login failed");
    }
}

/// Log `user` in for a claimed row: a fresh session, the row forgets its
/// address, back to `return_to`. The pending-login cookie stays until its
/// fifteen minutes run out: the waiting tab in this same browser reads
/// `finished` through it, and without it would read `expired`.
async fn log_in(state: &AppState, row: &PendingLogin, user: User) -> Response {
    let ttl = time::Duration::days(30);
    let token = match db::create_session(&state.pool, user.id, ttl, None).await {
        Ok(token) => token,
        Err(e) => {
            tracing::error!(error = %e, "session creation failed");
            release(state, row).await;
            return server_error();
        }
    };
    if let Err(e) = email_logins::complete(&state.pool, row.id).await {
        // The login stands; the sweep takes the address with the row.
        tracing::warn!(error = %e, "forgetting a finished email login's address failed");
    }
    with_cookie(
        Redirect::to(&row.return_to).into_response(),
        &session_cookie(token),
    )
}
```

- [ ] **Step 4: Visibility, routes, the same-origin list**

In `server/src/auth.rs`: `fn safe_next(` → `pub(crate) fn safe_next(`; `fn session_cookie(` → `pub(crate) fn session_cookie(`.

In `server/src/lib.rs`, in the `door` router, add `.merge(email_login::routes())` directly before `.layer(axum::middleware::from_fn_with_state(state.clone(), solid_oidc::apex_only))`. In `SAME_ORIGIN_FORMS`, after `"/logout",`, add:

```rust
    // The email login (spec 2026-11-30, H3). Listed exactly: the invariant
    // matches a literal form action against an exact entry only.
    "/login/email",
    "/login/email/code",
    "/login/email/resend",
    "/login/email/link",
    "/login/email/finish",
```

- [ ] **Step 5: Run the flow tests and the invariants**

Run: `cargo test -p brolly-server --test email_login --test ui_invariants > /tmp/t.log 2>&1 && tail -5 /tmp/t.log`
Expected: `test result: ok.` for both (6 in `email_login`).

### Task 3.8: The sweep

**Files:**
- Modify: `server/src/main.rs` (beside the firehose listener's `tokio::spawn`)

- [ ] **Step 1: Spawn it**

After the `tokio::spawn(brolly_atproto::firehose::listen(…))` block:

```rust
    // Pending email logins live fifteen minutes (spec 2026-11-30, H3); this
    // deletes the expired ones every five. Always running: rows outlive a
    // config change, and an empty sweep is one indexed DELETE.
    let sweep_pool = state.pool.clone();
    tokio::spawn(async move {
        let mut every = tokio::time::interval(std::time::Duration::from_secs(300));
        loop {
            every.tick().await;
            if let Err(e) = brolly_identity::email_logins::sweep(&sweep_pool).await {
                tracing::warn!(error = %e, "sweeping expired email logins failed");
            }
        }
    });
```

The sweep itself is tested in `identity/tests/email_logins.rs`; the spawn is wiring.

### Task 3.9: Lints, the full suite, commit, push

- [ ] **Step 1: Lint and test**

If Task 3.4 added `#[allow(dead_code)]` on `pub mod locale;`, remove it now.

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings > /tmp/clippy.log 2>&1 && ./tools/check-doc-paths.sh
export DOCKER_HOST=unix://$HOME/.orbstack/run/docker.sock
cargo test --workspace --no-fail-fast > /tmp/test.log 2>&1; grep -E "^test result|FAILED|panicked" /tmp/test.log | sort | uniq -c
```
Expected: clippy clean; every `test result: ok.` (rerun a lone `PoolTimedOut` or blob-quota failure by name before believing it).

- [ ] **Step 2: Commit and push**

```bash
git add server/templates/base.html server/templates/email_login/ \
        server/src/email_login/ server/static/email-login.js server/static/brolly.css \
        server/src/auth.rs server/src/lib.rs server/src/main.rs server/tests/email_login.rs
git commit -m "feat(email-login): the waiting tab, the link, the code and finish

A known, verified email can now log in by email from /login (spec
2026-11-30, H3): the waiting tab polls, the link page confirms with a button
in the browser that started and with the waiting tab's number anywhere else,
the code confirms from the waiting tab, and finish mints an ordinary session
and returns to where the login began. Mail is decided and sent from a
spawned task so the response never shows whether the address gets mail.
Dormant until BROLLY_SMTP_URL is set.

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
git push
```

---

## Chunk 3c: The edges of the flow

Test-only: the behaviours Chunk 3b built that its six tests don't pin — the number's three tries, a code on a confirmed row, used and expired links, resend, the identical waiting page, disabled and unverified accounts, the cookie's literal name, `next`. Each should pass on arrival; one that doesn't is a bug in Chunk 3b's handler of that name — fix it there, in this commit.

### Task 3.10: The edge tests

**Files:**
- Modify: `server/tests/email_login.rs` (append)

- [ ] **Step 1: Append the tests**

Append to `server/tests/email_login.rs`:

```rust
fn wrong(n: i16) -> i16 {
    if n == 999 { 998 } else { n + 1 }
}

#[tokio::test]
async fn three_wrong_numbers_kill_the_login() {
    let h = harness().await;
    known(&h, "alice", "alice@example.org").await;
    let cookie = start(&h, "alice@example.org").await;
    let m = mail(&h, 1).await;
    let n = number(&h, &cookie).await;
    let try_number = |x: i16| {
        post_form(
            "/login/email/link",
            &format!("t={}&number={x}", token(&m[0])),
            None,
        )
    };

    for _ in 0..2 {
        let reply = send(&h, try_number(wrong(n))).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(reply.body.contains("That number does not match"));
    }
    assert_eq!(
        send(&h, try_number(wrong(n))).await.status,
        StatusCode::GONE
    );
    assert_eq!(status_of(&h, &cookie).await, "expired");
    assert_eq!(send(&h, try_number(n)).await.status, StatusCode::GONE);
}

#[tokio::test]
async fn a_code_on_a_confirmed_login_just_finishes() {
    let h = harness().await;
    known(&h, "alice", "alice@example.org").await;
    let cookie = start(&h, "alice@example.org").await;
    let m = mail(&h, 1).await;
    let n = number(&h, &cookie).await;
    send(
        &h,
        post_form(
            "/login/email/link",
            &format!("t={}&number={n}", token(&m[0])),
            None,
        ),
    )
    .await;
    let reply = send(
        &h,
        post_form("/login/email/code", "code=anything", Some(&cookie)),
    )
    .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    assert_eq!(logged_in_as(&h, &reply).await, "alice");
}

#[tokio::test]
async fn a_used_link_and_an_expired_login_are_refused() {
    let h = harness().await;
    known(&h, "alice", "alice@example.org").await;
    let cookie = start(&h, "alice@example.org").await;
    let m = mail(&h, 1).await;
    send(
        &h,
        post_form(
            "/login/email/code",
            &format!("code={}", code(&m[0])),
            Some(&cookie),
        ),
    )
    .await;
    let used = send(&h, get(&link(&m[0]), None)).await;
    assert_eq!(used.status, StatusCode::GONE);
    assert!(used.body.contains("expired or was already used"));

    let cookie = start(&h, "alice@example.org").await;
    let m = mail(&h, 2).await;
    sqlx::query("UPDATE email_logins SET expires_at = now() - interval '1 second'")
        .execute(&h.db.pool)
        .await
        .unwrap();
    assert_eq!(
        send(&h, get(&link(&m[1]), None)).await.status,
        StatusCode::GONE
    );
    let late = send(
        &h,
        post_form(
            "/login/email/code",
            &format!("code={}", code(&m[1])),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(late.status, StatusCode::GONE);
    assert_eq!(status_of(&h, &cookie).await, "expired");
    assert_eq!(
        send(&h, get("/login/email/wait", Some(&cookie)))
            .await
            .status,
        StatusCode::GONE
    );
}

#[tokio::test]
async fn resend_replaces_link_and_code_and_keeps_the_number_and_its_tries() {
    let h = harness().await;
    known(&h, "alice", "alice@example.org").await;
    let cookie = start(&h, "alice@example.org").await;
    let first = mail(&h, 1).await;
    let n = number(&h, &cookie).await;
    let one_wrong = format!("t={}&number={}", token(&first[0]), wrong(n));
    send(&h, post_form("/login/email/link", &one_wrong, None)).await;

    let reply = send(&h, post_form("/login/email/resend", "", Some(&cookie))).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    let refreshed = reply
        .set_cookies
        .iter()
        .find(|c| c.starts_with(EMAIL_LOGIN_COOKIE));
    let refreshed = refreshed.expect("resend restarts the cookie with the row");
    assert!(refreshed.contains("Max-Age=900"), "{refreshed}");
    assert_eq!(
        reply.cookie(EMAIL_LOGIN_COOKIE).as_deref(),
        Some(cookie.as_str())
    );
    let both = mail(&h, 2).await;
    assert_ne!(token(&both[0]), token(&both[1]));
    assert_eq!(
        send(&h, get(&link(&both[0]), None)).await.status,
        StatusCode::GONE
    );
    assert_eq!(number(&h, &cookie).await, n);

    let try_new = format!("t={}&number={}", token(&both[1]), wrong(n));
    assert_eq!(
        send(&h, post_form("/login/email/link", &try_new, None))
            .await
            .status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        send(&h, post_form("/login/email/link", &try_new, None))
            .await
            .status,
        StatusCode::GONE,
        "the try before the resend still counts"
    );
}

#[tokio::test]
async fn resend_on_a_confirmed_login_sends_nothing() {
    let h = harness().await;
    known(&h, "alice", "alice@example.org").await;
    let cookie = start(&h, "alice@example.org").await;
    let m = mail(&h, 1).await;
    let n = number(&h, &cookie).await;
    send(
        &h,
        post_form(
            "/login/email/link",
            &format!("t={}&number={n}", token(&m[0])),
            None,
        ),
    )
    .await;
    let reply = send(&h, post_form("/login/email/resend", "", Some(&cookie))).await;
    assert_eq!(reply.location.as_deref(), Some("/login/email/wait"));
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(h.outbox.messages().len(), 1);
}

#[tokio::test]
async fn the_waiting_page_is_the_same_whoever_owns_the_address() {
    let h = harness().await;
    known(&h, "alice", "alice@example.org").await;
    let bob = known(&h, "bob", "bob@example.org").await;
    sqlx::query("UPDATE users SET status = 'disabled' WHERE id = $1")
        .bind(bob.id)
        .execute(&h.db.pool)
        .await
        .unwrap();
    db::create_user(
        &h.db.pool,
        "carol",
        Some("carol@example.org"),
        "password-1234",
        "member",
    )
    .await
    .unwrap();

    let mut pages = Vec::new();
    for email in [
        "alice@example.org",
        "bob@example.org",
        "carol@example.org",
        "dave@example.org",
    ] {
        let cookie = start(&h, email).await;
        let n = number(&h, &cookie).await;
        let page = send(&h, get("/login/email/wait", Some(&cookie))).await;
        pages.push((
            page.status,
            page.body.replace(email, "EMAIL").replace(
                &format!("class=\"match-number\">{n}<"),
                "class=\"match-number\">N<",
            ),
            status_of(&h, &cookie).await,
        ));
    }
    assert!(pages.windows(2).all(|w| w[0] == w[1]), "{pages:#?}");

    let messages = mail(&h, 3).await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let mut to: Vec<String> = h.outbox.messages().into_iter().map(|m| m.to).collect();
    to.sort();
    assert_eq!(
        to,
        ["alice@example.org", "bob@example.org", "carol@example.org"]
    );
    assert_eq!(messages.len(), 3);
}

#[tokio::test]
async fn a_disabled_account_is_told_so_and_gets_no_session() {
    let h = harness().await;
    let bob = known(&h, "bob", "bob@example.org").await;
    sqlx::query("UPDATE users SET status = 'disabled' WHERE id = $1")
        .bind(bob.id)
        .execute(&h.db.pool)
        .await
        .unwrap();
    let cookie = start(&h, "bob@example.org").await;
    let m = mail(&h, 1).await;
    let reply = send(
        &h,
        post_form(
            "/login/email/code",
            &format!("code={}", code(&m[0])),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert!(reply.body.contains("disabled"));
    assert!(reply.cookie(SESSION_COOKIE).is_none());
}

// Chunk 4 replaces this test: an unverified account with a password gets the
// password-or-new-account step instead.
#[tokio::test]
async fn an_unverified_account_is_not_handed_over() {
    let h = harness().await;
    db::create_user(
        &h.db.pool,
        "carol",
        Some("carol@example.org"),
        "password-1234",
        "member",
    )
    .await
    .unwrap();
    let cookie = start(&h, "carol@example.org").await;
    let m = mail(&h, 1).await;
    let reply = send(
        &h,
        post_form(
            "/login/email/code",
            &format!("code={}", code(&m[0])),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::GONE);
    assert!(reply.cookie(SESSION_COOKIE).is_none());
}

#[tokio::test]
async fn only_the_waiting_browsers_own_cookie_counts() {
    let h = harness().await;
    known(&h, "alice", "alice@example.org").await;
    let cookie = start(&h, "alice@example.org").await;
    let m = mail(&h, 1).await;
    // What a member subdomain could plant: the name without the prefix.
    let lookalike = cookie.trim_start_matches("__Host-");
    assert_eq!(status_of(&h, lookalike).await, "expired");
    // Another browser's live cookie is not this row's.
    let other = start(&h, "alice@example.org").await;
    mail(&h, 2).await;
    let page = send(&h, get(&link(&m[0]), Some(&other))).await;
    assert!(page.body.contains("name=\"number\""), "{}", page.body);
}

#[tokio::test]
async fn next_stays_on_this_host_and_a_non_email_is_refused() {
    let h = harness().await;
    known(&h, "alice", "alice@example.org").await;
    let cases = [
        ("https://evil.example/", "/account"),
        ("/account/apps", "/account/apps"),
    ];
    for (sent, (next, landing)) in (1..).zip(cases) {
        let started = send(
            &h,
            post_form(
                &format!("/login/email?next={}", enc(next)),
                "email=alice%40example.org",
                None,
            ),
        )
        .await;
        let cookie = started.cookie(EMAIL_LOGIN_COOKIE).unwrap();
        let m = mail(&h, sent).await;
        let reply = send(
            &h,
            post_form(
                "/login/email/code",
                &format!("code={}", code(&m[sent - 1])),
                Some(&cookie),
            ),
        )
        .await;
        assert_eq!(reply.location.as_deref(), Some(landing));
    }

    let refused = send(&h, post_form("/login/email", "email=not-an-address", None)).await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(refused.cookie(EMAIL_LOGIN_COOKIE).is_none());
}

#[tokio::test]
async fn a_finish_while_another_holds_the_claim_starts_nothing() {
    let h = harness().await;
    known(&h, "alice", "alice@example.org").await;
    let cookie = start(&h, "alice@example.org").await;
    let m = mail(&h, 1).await;
    let n = number(&h, &cookie).await;
    let confirm = format!("t={}&number={n}", token(&m[0]));
    send(&h, post_form("/login/email/link", &confirm, None)).await;

    // Another finish (the link tab, say) holds the claim while it works.
    let secret = cookie.split_once('=').unwrap().1;
    let row = brolly_identity::email_logins::by_browser(&h.db.pool, secret)
        .await
        .unwrap()
        .unwrap();
    assert!(
        brolly_identity::email_logins::claim(&h.db.pool, row.id)
            .await
            .unwrap()
            .is_some()
    );

    let status = send(&h, get("/login/email/status", Some(&cookie))).await;
    assert!(status.body.contains("finished"), "{}", status.body);
    let second = send(&h, post_form("/login/email/finish", "", Some(&cookie))).await;
    assert!(
        second.body.contains("You can close this one."),
        "{}",
        second.body
    );
    assert!(second.cookie(SESSION_COOKIE).is_none());

    // Released (the other finish failed), the waiting tab can finish.
    brolly_identity::email_logins::release(&h.db.pool, row.id)
        .await
        .unwrap();
    let third = send(&h, post_form("/login/email/finish", "", Some(&cookie))).await;
    assert!(third.cookie(SESSION_COOKIE).is_some());
    // The waiting tab keeps its cookie, and through it reads `finished`.
    assert!(third.cookie(EMAIL_LOGIN_COOKIE).is_none());
    let after = send(&h, get("/login/email/status", Some(&cookie))).await;
    assert!(after.body.contains("finished"), "{}", after.body);
}

#[tokio::test]
async fn the_email_login_is_apex_only() {
    let h = harness().await;
    let on_a_member_host = Request::builder()
        .uri("/login/email/wait")
        .header(header::HOST, "alice.brolly.test")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        send(&h, on_a_member_host).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn the_poll_is_served_as_javascript() {
    let h = harness().await;
    let response = h
        .router
        .clone()
        .oneshot(get("/static/email-login.js", None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let kind = response
        .headers()
        .get(header::CONTENT_TYPE)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(kind.contains("javascript"), "{kind}");
}
```

- [ ] **Step 2: Run them**

Run: `export DOCKER_HOST=unix://$HOME/.orbstack/run/docker.sock; cargo test -p brolly-server --test email_login > /tmp/t.log 2>&1 && tail -5 /tmp/t.log`
Expected: `test result: ok. 19 passed`.

- [ ] **Step 3: Lint, commit, push**

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings > /tmp/clippy.log 2>&1 && ./tools/check-doc-paths.sh
git add server/tests/email_login.rs   # plus any handler fixed in Step 2
git commit -m "test(email-login): the edges of the flow

The number's three tries over the row's life, a code on a confirmed row,
used and expired links, resend keeping the number and its tries, the same
waiting page for every kind of address, disabled and unverified accounts,
the cookie's literal name, and next staying on this host (spec 2026-11-30,
H3, H4, H7).

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
git push
```

## Chunk 4: Unverified accounts

An email login that reaches an account whose email was never proven, and that has a password, stops at a one-time step: the password, or a new account (spec H4). The step is never shown while the row is claimed: finish releases its claim and renders the step, and the step's own post claims the row again, does its work, and releases on anything short of a login. Until chunk 5 lands, "a new account" unlinks the address and finish answers as for an unknown address (410); that is dormant behind `BROLLY_SMTP_URL`, and chunk 5 completes it.

### Task 4.1: `has_password`, `mark_email_verified`, `unlink_email`

**Files:**
- Modify: `identity/src/db.rs` (after `find_by_email`)
- Test: `identity/tests/persistence.rs`

- [ ] **Step 1: Write the failing test**

Append to `identity/tests/persistence.rs`:

```rust
#[tokio::test]
async fn an_email_is_proven_and_can_be_unlinked_without_touching_the_password() {
    let (_db, pool) = fresh().await;
    let user = db::create_user(
        &pool,
        "jane",
        Some("Jane@Example.org"),
        "jane-password-1",
        "member",
    )
    .await
    .unwrap();
    assert!(!user.email_verified, "registration never proves an email");
    assert!(db::has_password(&pool, user.id).await.unwrap());

    db::mark_email_verified(&pool, user.id).await.unwrap();
    let user = db::find_by_email(&pool, "jane@example.org")
        .await
        .unwrap()
        .unwrap();
    assert!(user.email_verified);

    db::unlink_email(&pool, user.id).await.unwrap();
    assert!(
        db::find_by_email(&pool, "jane@example.org")
            .await
            .unwrap()
            .is_none()
    );
    let user = db::find_by_id(&pool, user.id).await.unwrap().unwrap();
    assert_eq!(user.email, None);
    assert!(!user.email_verified);
    assert!(
        db::authenticate(&pool, "jane", "jane-password-1")
            .await
            .is_ok(),
        "the old account keeps its password"
    );

    // The address is free again, and a passwordless account has no password.
    let fresh = db::create_passwordless_user(&pool, "jane-417", "jane@example.org", "member")
        .await
        .unwrap();
    assert!(!db::has_password(&pool, fresh.id).await.unwrap());
}
```

- [ ] **Step 2: Run it to make sure it fails**

Run: `cargo test -p brolly-identity --test persistence an_email_is_proven > /tmp/x.log 2>&1; tail -20 /tmp/x.log`
Expected: compile error, `cannot find function has_password in module db`.

- [ ] **Step 3: Implement**

In `identity/src/db.rs`, after `find_by_email`:

```rust
/// Does the member have a password at all? Email-only accounts (email login,
/// H4) don't. `false` for no such member, which no caller distinguishes.
pub async fn has_password(pool: &PgPool, user_id: Uuid) -> Result<bool, DbError> {
    let row: Option<(bool,)> =
        sqlx::query_as("SELECT password_hash IS NOT NULL FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(pool)
            .await?;
    Ok(row.is_some_and(|(has,)| has))
}

/// The member's address is proven: an email login reached it (email login,
/// H4). Registration never sets this; it takes an address on trust.
pub async fn mark_email_verified(pool: &PgPool, user_id: Uuid) -> Result<(), DbError> {
    sqlx::query("UPDATE users SET email_verified = true WHERE id = $1")
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Take the address off an account (email login, H4): whoever proved it
/// chose a new account over the old one's password. The old account keeps
/// its data, its password and its sessions; it is no longer reachable by
/// this address, which is now free for the new account.
pub async fn unlink_email(pool: &PgPool, user_id: Uuid) -> Result<(), DbError> {
    sqlx::query("UPDATE users SET email = NULL, email_verified = false WHERE id = $1")
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(())
}
```

- [ ] **Step 4: Run the identity tests**

Run: `cargo test -p brolly-identity > /tmp/x.log 2>&1; grep -E "^test result|FAILED|panicked" /tmp/x.log`
Expected: every `test result: ok.` — the new test passes, and `email_logins` keeps its 7.

### Task 4.2: The step — strings, page, resolution, handler, route

**Files:**
- Modify: `server/src/email_login/locale.rs` (`Text`, `EN`, `NL`)
- Create: `server/templates/email_login/claim.html`
- Modify: `server/src/email_login/pages.rs` (`ClaimPage`)
- Modify: `server/src/email_login/mod.rs` (`minutes`; the route)
- Modify: `server/src/email_login/account.rs` (`Resolved::Claim`)
- Modify: `server/src/email_login/flow.rs` (`finish_claimed`; `claim_page`; `claim`)
- Modify: `server/src/lib.rs` (`SAME_ORIGIN_FORMS` gains `"/login/email/claim"`)
- Test: `server/tests/email_login.rs`

- [ ] **Step 1: Give the test harness the limiter**

The step's gate tests spend the `Signup` gate directly. In `server/tests/email_login.rs`:
- add a field `limiter: std::sync::Arc<brolly_server::ratelimit::Limiter>,` to the `Harness` struct;
- in `build`, bind `let limiter = std::sync::Arc::new(brolly_server::ratelimit::Limiter::new());` directly before `let state = AppState {`, and set the literal's `limiter` field to `limiter.clone()`;
- add `limiter,` to the `Harness { … }` literal that ends `build`.

- [ ] **Step 2: Write the failing tests**

Delete chunk 3c's placeholder test, which this step replaces: the comment `// Chunk 4 replaces this test: …` (two lines), the `#[tokio::test]` under it, and the whole function `an_unverified_account_is_not_handed_over`.

Then append:

```rust
/// Email login on, and `BROLLY_EMAIL_SIGNUP` on.
async fn harness_signup() -> Harness {
    let (config, outbox) = EmailLogin::capture(true);
    build(Some(config), outbox).await
}

/// Carol registered with an address nobody has proven, and a password.
async fn unproven_carol(h: &Harness) -> db::User {
    db::create_user(
        &h.db.pool,
        "carol",
        Some("carol@example.org"),
        "carol-password-1",
        "member",
    )
    .await
    .unwrap()
}

/// Start, read the code, type it: an unproven account lands on the step.
/// The first email of the test.
async fn to_the_step(h: &Harness) -> (String, Reply) {
    let cookie = start(h, "carol@example.org").await;
    let m = mail(h, 1).await;
    let body = format!("code={}", code(&m[0]));
    let reply = send(h, post_form("/login/email/code", &body, Some(&cookie))).await;
    (cookie, reply)
}

const STEP: &str = "This address has an account with a password";
const RIGHT: &str = "choice=password&password=carol-password-1";

#[tokio::test]
async fn an_unproven_account_with_a_password_asks_for_it_once() {
    let h = harness().await;
    let carol = unproven_carol(&h).await;

    let (cookie, step) = to_the_step(&h).await;
    assert_eq!(step.status, StatusCode::OK);
    assert!(step.body.contains(STEP), "{}", step.body);
    assert!(step.body.contains("Password for carol"));
    assert!(
        step.cookie(SESSION_COOKIE).is_none(),
        "no login before the step"
    );
    assert_eq!(
        status_of(&h, &cookie).await,
        "confirmed",
        "the step holds no claim"
    );

    let bad = "choice=password&password=nope";
    let wrong = send(&h, post_form("/login/email/claim", bad, Some(&cookie))).await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    assert!(wrong.body.contains("That password is wrong."));
    assert!(wrong.cookie(SESSION_COOKIE).is_none());
    assert_eq!(
        status_of(&h, &cookie).await,
        "confirmed",
        "released after a wrong password"
    );

    let right = send(&h, post_form("/login/email/claim", RIGHT, Some(&cookie))).await;
    assert_eq!(right.status, StatusCode::SEE_OTHER, "{}", right.body);
    assert_eq!(right.location.as_deref(), Some("/account"));
    assert_eq!(logged_in_as(&h, &right).await, "carol");
    let carol = db::find_by_id(&h.db.pool, carol.id).await.unwrap().unwrap();
    assert!(carol.email_verified, "the step proves the address");

    // From now on the address goes straight through.
    let again = start(&h, "carol@example.org").await;
    let m = mail(&h, 2).await;
    let body = format!("code={}", code(&m[1]));
    let straight = send(&h, post_form("/login/email/code", &body, Some(&again))).await;
    assert_eq!(straight.status, StatusCode::SEE_OTHER);
    assert_eq!(logged_in_as(&h, &straight).await, "carol");
}

#[tokio::test]
async fn a_disabled_unproven_account_gets_the_disabled_page_not_the_step() {
    let h = harness().await;
    let carol = unproven_carol(&h).await;
    sqlx::query("UPDATE users SET status = 'disabled' WHERE id = $1")
        .bind(carol.id)
        .execute(&h.db.pool)
        .await
        .unwrap();

    let (_, reply) = to_the_step(&h).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert!(reply.body.contains("disabled"), "{}", reply.body);
    assert!(!reply.body.contains(STEP));
    assert!(reply.cookie(SESSION_COOKIE).is_none());
}

#[tokio::test]
async fn a_new_account_unlinks_the_address_and_leaves_the_old_account_whole() {
    let h = harness_signup().await;
    let carol = unproven_carol(&h).await;
    let (cookie, step) = to_the_step(&h).await;
    assert!(step.body.contains("Start a new account"));

    let reply = send(
        &h,
        post_form("/login/email/claim", "choice=new", Some(&cookie)),
    )
    .await;
    if reply.cookie(SESSION_COOKIE).is_some() {
        let who = logged_in_as(&h, &reply).await;
        assert_ne!(who, "carol", "never the old account without its password");
    }
    let old = db::find_by_id(&h.db.pool, carol.id).await.unwrap().unwrap();
    assert_eq!(old.email, None, "the address is off the old account");
    let pool = &h.db.pool;
    assert!(
        db::authenticate(pool, "carol", "carol-password-1")
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn with_signup_off_the_step_offers_only_the_password() {
    let h = harness().await;
    let carol = unproven_carol(&h).await;
    let (cookie, step) = to_the_step(&h).await;
    assert!(step.body.contains("Enter it to continue."), "{}", step.body);
    assert!(
        !step.body.contains("new account"),
        "no new-account wording: {}",
        step.body
    );

    let reply = send(
        &h,
        post_form("/login/email/claim", "choice=new", Some(&cookie)),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    let old = db::find_by_id(&h.db.pool, carol.id).await.unwrap().unwrap();
    assert_eq!(
        old.email.as_deref(),
        Some("carol@example.org"),
        "nothing unlinked"
    );
}

#[tokio::test]
async fn a_new_account_the_signup_gate_refuses_changes_nothing() {
    let h = harness_signup().await;
    let carol = unproven_carol(&h).await;
    let (cookie, _) = to_the_step(&h).await;
    // Tests carry no X-Forwarded-For and no peer: the client key is "unknown".
    while h.limiter.check(Gate::Signup, "unknown").is_ok() {}

    let reply = send(
        &h,
        post_form("/login/email/claim", "choice=new", Some(&cookie)),
    )
    .await;
    assert_eq!(reply.status, StatusCode::TOO_MANY_REQUESTS);
    let limited = "Too many new accounts from this network";
    assert!(reply.body.contains(limited), "{}", reply.body);
    let old = db::find_by_id(&h.db.pool, carol.id).await.unwrap().unwrap();
    assert_eq!(
        old.email.as_deref(),
        Some("carol@example.org"),
        "refused before unlinking"
    );
    assert_eq!(status_of(&h, &cookie).await, "confirmed", "released");
}

#[tokio::test]
async fn two_tabs_on_the_step_the_first_answer_wins() {
    let h = harness().await;
    unproven_carol(&h).await;
    let (cookie, _) = to_the_step(&h).await;

    let (a, b) = tokio::join!(
        send(&h, post_form("/login/email/claim", RIGHT, Some(&cookie))),
        send(&h, post_form("/login/email/claim", RIGHT, Some(&cookie))),
    );
    let (winner, loser) = if a.status == StatusCode::SEE_OTHER {
        (a, b)
    } else {
        (b, a)
    };
    assert_eq!(winner.status, StatusCode::SEE_OTHER);
    assert_eq!(logged_in_as(&h, &winner).await, "carol");
    assert!(loser.body.contains("in another tab"), "{}", loser.body);
    assert!(loser.cookie(SESSION_COOKIE).is_none());
}

#[tokio::test]
async fn the_step_needs_the_cookie_and_a_confirmed_login() {
    let h = harness().await;
    unproven_carol(&h).await;

    let no_cookie = send(&h, post_form("/login/email/claim", RIGHT, None)).await;
    assert_eq!(no_cookie.status, StatusCode::GONE);
    assert!(no_cookie.body.contains("This login has expired"));

    let unconfirmed = start(&h, "carol@example.org").await;
    let early = send(
        &h,
        post_form("/login/email/claim", RIGHT, Some(&unconfirmed)),
    )
    .await;
    assert_eq!(early.status, StatusCode::GONE);
    assert!(early.cookie(SESSION_COOKIE).is_none());
}
```

Add `use brolly_server::ratelimit::Gate;` to the file's imports.

- [ ] **Step 3: Run them to make sure they fail**

Run: `cargo test -p brolly-server --test email_login -- unproven step new_account > /tmp/x.log 2>&1; grep -E "^test |test result" /tmp/x.log`
Expected: seven tests run; six fail and one passes.
- **Fail:**
  - `an_unproven_account_with_a_password_asks_for_it_once`
  - `a_new_account_unlinks_the_address_and_leaves_the_old_account_whole`
  - `with_signup_off_the_step_offers_only_the_password`
  - `a_new_account_the_signup_gate_refuses_changes_nothing`

  These four reach chunk 3's 410 "expired" instead of the step.
- **Also fail:** `two_tabs_on_the_step_the_first_answer_wins` and `the_step_needs_the_cookie_and_a_confirmed_login`, because `/login/email/claim` is unrouted and answers 404.
- **Already passes:** `a_disabled_unproven_account_gets_the_disabled_page_not_the_step`, since chunk 3 answers a disabled account before anything else. It's here to keep that true.

- [ ] **Step 4: The strings**

In `server/src/email_login/locale.rs`, add to `struct Text`, after `not_email_body`:

```rust
    pub claim_heading: &'static str,
    pub claim_intro: &'static str,
    pub claim_intro_password_only: &'static str,
    pub claim_password_label: &'static str,
    pub claim_continue: &'static str,
    pub claim_new_explainer: &'static str,
    pub claim_new: &'static str,
    pub claim_wrong_password: &'static str,
    pub signup_limited_before: &'static str,
    pub signup_limited_after: &'static str,
```

to `EN`, after `not_email_body` (no apostrophes: askama escapes them and the tests match text literally):

```rust
    claim_heading: "This address has an account with a password",
    claim_intro: "Enter the password of that account to continue, or start a new account \
        without it. The old account keeps its data but will no longer be linked to this address.",
    claim_intro_password_only: "This address is on an account that has a password. \
        Enter it to continue.",
    claim_password_label: "Password for",
    claim_continue: "Continue",
    claim_new_explainer: "A new, empty account for this address. \
        The old account keeps its data and its password.",
    claim_new: "Start a new account",
    claim_wrong_password: "That password is wrong.",
    signup_limited_before: "Too many new accounts from this network. Try again in",
    signup_limited_after: "minutes.",
```

and to `NL`, after `not_email_body`:

```rust
    claim_heading: "Dit adres hoort bij een account met een wachtwoord",
    claim_intro: "Vul het wachtwoord van dat account in om door te gaan, of begin zonder \
        een nieuw account. Het oude account houdt zijn gegevens, maar is niet meer aan dit \
        adres gekoppeld.",
    claim_intro_password_only: "Dit adres hoort bij een account met een wachtwoord. \
        Vul het in om door te gaan.",
    claim_password_label: "Wachtwoord voor",
    claim_continue: "Doorgaan",
    claim_new_explainer: "Een nieuw, leeg account voor dit adres. \
        Het oude account houdt zijn gegevens en zijn wachtwoord.",
    claim_new: "Begin een nieuw account",
    claim_wrong_password: "Dat wachtwoord klopt niet.",
    signup_limited_before: "Te veel nieuwe accounts vanaf dit netwerk. Probeer het over",
    signup_limited_after: "minuten opnieuw.",
```

- [ ] **Step 5: The template and the page struct**

Create `server/templates/email_login/claim.html` (chunk 3's door layout):

```html
{% extends "base.html" %}
{% block lang %}{{ lang }}{% endblock %}
{% block title %}{{ t.claim_heading }} — {{ chrome.instance_name }}{% endblock %}
{% block header %}{% endblock %}
{% block footer %}{% endblock %}

{% block content %}
<div class="door">
  <div class="door-name">
    <div class="door-name-top">
      <h1>{{ chrome.instance_name }}</h1>
    </div>
    <p class="fine-print fine-print-wide">{% include "_fine_print.html" %}</p>
  </div>

  <div class="door-act">
    <div class="wrap">
      <h2>{{ t.claim_heading }}</h2>
      {# With signup off there is nowhere else for the address to go, so the
         page never mentions a new account (spec H4). #}
      {% if offer_new %}
      <p class="lede">{{ t.claim_intro }}</p>
      {% else %}
      <p class="lede">{{ t.claim_intro_password_only }}</p>
      {% endif %}

      {% if let Some(message) = error %}
      <p class="error" role="alert">{{ message }}</p>
      {% endif %}

      <form method="post" action="/login/email/claim" class="stack-form">
        <input type="hidden" name="choice" value="password">
        <div class="field">
          <label for="password">{{ t.claim_password_label }} {{ username }}</label>
          <input type="password" id="password" name="password" required autocomplete="current-password">
        </div>
        <button type="submit" class="button button-primary">{{ t.claim_continue }}</button>
      </form>

      {% if offer_new %}
      <form method="post" action="/login/email/claim" class="stack-form">
        <input type="hidden" name="choice" value="new">
        <p>{{ t.claim_new_explainer }}</p>
        <button type="submit" class="button">{{ t.claim_new }}</button>
      </form>
      {% endif %}
      <p class="fine-print fine-print-narrow">{% include "_fine_print.html" %}</p>
    </div>
  </div>
</div>
{% endblock %}
```

In `server/src/email_login/pages.rs`, after `LinkPage`:

```rust
/// The unverified account's step (spec H4). `offer_new` is
/// `BROLLY_EMAIL_SIGNUP`: with signup off the address has nowhere else to go.
#[derive(Template)]
#[template(path = "email_login/claim.html")]
pub struct ClaimPage<'a> {
    pub chrome: Chrome<'a>,
    pub lang: &'static str,
    pub t: &'static Text,
    pub username: &'a str,
    pub offer_new: bool,
    pub error: Option<&'a str>,
}
```

- [ ] **Step 6: `minutes` and the route**

In `server/src/email_login/mod.rs`, after `site_label`:

```rust
/// A wait in whole minutes, rounded up so the number named is never shorter
/// than the wait, and never zero.
fn minutes(wait: std::time::Duration) -> u64 {
    (wait.as_secs_f64() / 60.0).ceil().max(1.0) as u64
}

#[cfg(test)]
mod minutes_tests {
    use super::minutes;
    use std::time::Duration;

    #[test]
    fn minutes_round_up_and_never_say_zero() {
        assert_eq!(minutes(Duration::from_secs(1)), 1);
        assert_eq!(minutes(Duration::from_secs(61)), 2);
        assert_eq!(minutes(Duration::from_secs(3600)), 60);
    }
}
```

In `routes()`, after `.route("/login/email/finish", post(flow::finish))`:

```rust
        .route("/login/email/claim", post(flow::claim))
```

In `flow.rs`, add `minutes` to the `use super::{…}` list, `ClaimPage` to the `use super::pages::{…}` line, `DbError` to `use brolly_identity::db::{self, User};` (making it `{self, DbError, User}`), and replace `use crate::ratelimit::ClientKey;` with `use crate::ratelimit::{ClientKey, Gate, too_many};`.

- [ ] **Step 7: The resolution**

Replace the whole of `server/src/email_login/account.rs` with:

```rust
//! Who a proven email logs in as (spec 2026-11-30, H4). Chunk 5 replaces
//! the `Unavailable` arm for an unknown address.

use crate::AppState;
use brolly_identity::db::{self, DbError, User};

pub(super) enum Resolved {
    LogIn(User),
    Disabled,
    /// Unverified, with a password: the step before anything else (H4).
    Claim(User),
    /// Nothing to log in to yet: the finish answers as for an expired login.
    Unavailable,
}

pub(super) async fn resolve(state: &AppState, email: &str) -> Result<Resolved, DbError> {
    let Some(user) = db::find_by_email(&state.pool, email).await? else {
        // Chunk 5: signup, under `BROLLY_EMAIL_SIGNUP`.
        return Ok(Resolved::Unavailable);
    };
    // Disabled first, verified or not: an admin's disable is not something an
    // email can step around (H4).
    if !user.is_active() {
        return Ok(Resolved::Disabled);
    }
    // A proven address, or no password for anyone else to hold.
    if user.email_verified || !db::has_password(&state.pool, user.id).await? {
        return Ok(Resolved::LogIn(user));
    }
    Ok(Resolved::Claim(user))
}
```

- [ ] **Step 8: `finish_claimed` shows the step, released**

In `server/src/email_login/flow.rs`, replace the whole function `finish_claimed` with:

```rust
/// A row this request has claimed: find the account and log in. Anything
/// short of a login releases the claim, so the row can be finished again
/// until it expires — the step included: it is never rendered while the row
/// is claimed, so its own post can claim it (spec H4).
async fn finish_claimed(
    state: &AppState,
    row: PendingLogin,
    locale: Locale,
    email: String,
) -> Response {
    let answer = match account::resolve(state, &email).await {
        Ok(account::Resolved::LogIn(user)) => return log_in(state, &row, user).await,
        Ok(account::Resolved::Claim(user)) => {
            claim_page(state, locale, &user.username, None, StatusCode::OK)
        }
        Ok(account::Resolved::Disabled) => {
            notice(state, locale, StatusCode::FORBIDDEN, Notice::Disabled)
        }
        Ok(account::Resolved::Unavailable) => {
            notice(state, locale, StatusCode::GONE, Notice::Expired)
        }
        Err(e) => {
            tracing::error!(error = %e, "resolving an email login's account failed");
            server_error()
        }
    };
    release(state, &row).await;
    answer
}

fn claim_page(
    state: &AppState,
    locale: Locale,
    username: &str,
    error: Option<&str>,
    status: StatusCode,
) -> Response {
    let page = ClaimPage {
        chrome: state.chrome(),
        lang: locale.tag(),
        t: locale.text(),
        username,
        offer_new: offer_new(state),
        error,
    };
    (status, render(&page)).into_response()
}

/// `BROLLY_EMAIL_SIGNUP`: may the step offer a new account?
fn offer_new(state: &AppState) -> bool {
    state.email_login.as_ref().is_some_and(|c| c.signup)
}
```

- [ ] **Step 9: The handler**

Append to `server/src/email_login/flow.rs`:

```rust
#[derive(Deserialize)]
pub struct ClaimForm {
    choice: String,
    #[serde(default)]
    password: String,
}

/// `POST /login/email/claim` — the unverified account's step (spec H4).
///
/// Finish's guards: the waiting browser's cookie and a confirmed row. The
/// handler claims the row before anything else, so of two tabs on the step
/// the first post wins and the other reads `finished`; it releases the claim
/// on anything short of a login.
pub async fn claim(
    State(state): State<AppState>,
    Extension(ClientKey(client)): Extension<ClientKey>,
    headers: HeaderMap,
    Form(form): Form<ClaimForm>,
) -> Response {
    let (row, locale) = match live_row(&state, &headers).await {
        Ok(live) => live,
        Err(answer) => return answer,
    };
    if row.state(now()) != Row::Confirmed {
        return notice(&state, locale, StatusCode::GONE, Notice::Expired);
    }
    let email = match email_logins::claim(&state.pool, row.id).await {
        Ok(Some(email)) => email,
        Ok(None) => return notice(&state, locale, StatusCode::OK, Notice::Finished),
        Err(e) => {
            tracing::error!(error = %e, "claiming an email login failed");
            return server_error();
        }
    };
    let user = match account::resolve(&state, &email).await {
        Ok(account::Resolved::Claim(user)) => user,
        // The address was unlinked by another tab, or the account was
        // verified or disabled meanwhile: finish answers that, claim held.
        Ok(_) => return finish_claimed(&state, row, locale, email).await,
        Err(e) => {
            tracing::error!(error = %e, "resolving the claim step failed");
            release(&state, &row).await;
            return server_error();
        }
    };
    let t = locale.text();

    let answer = match form.choice.as_str() {
        "password" => {
            // `/login`'s two gates, so the step is no cheaper a password
            // oracle than the login form.
            let account = format!("user:{}", user.username);
            let gates = state
                .limiter
                .check(Gate::Login, &format!("addr:{client}"))
                .and_then(|()| state.limiter.check(Gate::Login, &account));
            match gates {
                Err(wait) => too_many(wait),
                Ok(()) => match db::authenticate(&state.pool, &user.username, &form.password).await
                {
                    Ok(user) => match db::mark_email_verified(&state.pool, user.id).await {
                        Ok(()) => return log_in(&state, &row, user).await,
                        Err(e) => {
                            tracing::error!(error = %e, "marking an email verified failed");
                            server_error()
                        }
                    },
                    Err(DbError::BadCredentials) => claim_page(
                        &state,
                        locale,
                        &user.username,
                        Some(t.claim_wrong_password),
                        StatusCode::UNAUTHORIZED,
                    ),
                    Err(e) => {
                        tracing::error!(error = %e, "checking the claim password failed");
                        server_error()
                    }
                },
            }
        }
        "new" if offer_new(&state) => {
            // The token before the unlink (H4): a refusal leaves the address
            // where it was.
            match state.limiter.check(Gate::Signup, &client) {
                Err(wait) => {
                    let message = format!(
                        "{} {} {}",
                        t.signup_limited_before,
                        minutes(wait),
                        t.signup_limited_after
                    );
                    claim_page(
                        &state,
                        locale,
                        &user.username,
                        Some(&message),
                        StatusCode::TOO_MANY_REQUESTS,
                    )
                }
                Ok(()) => match db::unlink_email(&state.pool, user.id).await {
                    Ok(()) => {
                        tracing::info!(user = %user.id, "an email login unlinked an unproven account");
                        return finish_claimed(&state, row, locale, email).await;
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "unlinking an email failed");
                        server_error()
                    }
                },
            }
        }
        _ => claim_page(
            &state,
            locale,
            &user.username,
            None,
            StatusCode::BAD_REQUEST,
        ),
    };
    release(&state, &row).await;
    answer
}
```

- [ ] **Step 10: The same-origin entry**

Chunk 3 lists `/login/email`, `/login/email/code`, `/login/email/resend`, `/login/email/link` and `/login/email/finish` exactly. In `server/src/lib.rs`, after `"/login/email/finish",`:

```rust
    "/login/email/claim",
```

- [ ] **Step 11: Run the tests**

Run: `cargo test -p brolly-server --test email_login --test ui_invariants > /tmp/x.log 2>&1; grep -E "^test result|FAILED" /tmp/x.log`
Expected: `test result: ok.` for both — 25 in `email_login`: chunk 3's 19 (6 from 3b, 13 from 3c), minus the one deleted, plus 7. Then run `cargo test -p brolly-server --lib email_login > /tmp/u.log 2>&1; tail -3 /tmp/u.log`; expect `ok`.

### Task 4.3: Lints, commit, push

- [ ] **Step 1:** `cargo fmt --all && cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings > /tmp/clippy.log 2>&1 && ./tools/check-doc-paths.sh`
Expected: no output from the format check, no warnings, nothing from doc-paths.

- [ ] **Step 2: Commit and push**

```bash
git add identity/src/db.rs identity/tests/persistence.rs \
  server/src/email_login/locale.rs server/src/email_login/pages.rs \
  server/src/email_login/account.rs server/src/email_login/flow.rs \
  server/src/email_login/mod.rs server/src/lib.rs \
  server/templates/email_login/claim.html server/tests/email_login.rs
git commit -m "feat(email-login): an unproven account asks for its password once (H4)

/register takes an email on trust, so an account can carry an address
someone else owns, or one an attacker set up with a victim's address and a
password the attacker knows. Logging in by email must not hand the
address's owner such an account: no revocation list reaches its app
passwords, linked WebIDs and pod grants. The first email login to an
unverified account with a password asks for that password, or, with signup
on, unlinks the address so a new account can take it. The step is never
shown while the row is claimed; its post claims, and releases on anything
short of a login. The new-account branch provisions in the next commit;
until then, and until BROLLY_SMTP_URL is set, it is dormant.

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
git push
```

---

## Chunk 5: New emails

With `BROLLY_EMAIL_SIGNUP=1`, an unknown address gets an account at finish — after the email is proven, never before — with a username derived from its local part (spec H4).

### Task 5.1: Username derivation

**Files:**
- Create: `server/src/email_login/username.rs`
- Modify: `server/src/email_login/mod.rs` (`mod username;` after `mod flow;`)
- Modify: `server/Cargo.toml` (`rand`)

- [ ] **Step 1: Write the failing tests**

Create `server/src/email_login/username.rs` containing only the tests:

```rust
#[cfg(test)]
mod tests {
    use super::{base, candidates};
    use crate::auth::validate_username;

    /// A deterministic "random" source: 417, 418, 419, …
    fn counter() -> impl FnMut() -> u32 {
        let mut n = 416;
        move || {
            n += 1;
            n
        }
    }

    #[test]
    fn the_base_is_the_local_part_made_subdomain_safe() {
        assert_eq!(base("Jane.Doe+news@x.org"), "jane-doe");
        assert_eq!(base("o'brien..smith@x.org"), "o-brien-smith");
        assert_eq!(base("--weird__name--@x.org"), "weird-name");
        assert_eq!(base("+tag@x.org"), "");
        assert_eq!(base("Ünïcode@x.org"), "n-code");
    }

    #[test]
    fn a_long_local_part_is_cut_without_a_trailing_hyphen() {
        // 27 letters, a dot as the 28th character, then 12 more: 40.
        let local = format!("{}.{}", "a".repeat(27), "b".repeat(12));
        assert_eq!(local.len(), 40);
        let cut = base(&format!("{local}@x.org"));
        assert_eq!(cut, "a".repeat(27));
        assert!(!cut.ends_with('-'));
    }

    #[test]
    fn candidates_are_the_base_then_five_suffixes_then_a_fallback() {
        let all = candidates("jane.doe@x.org", counter());
        assert_eq!(
            all[..6],
            [
                "jane-doe",
                "jane-doe-417",
                "jane-doe-418",
                "jane-doe-419",
                "jane-doe-420",
                "jane-doe-421"
            ]
        );
        assert_eq!(all.len(), 7);
        let fallback = &all[6];
        assert_eq!(fallback.len(), 8);
        assert!(
            fallback
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        );
    }

    #[test]
    fn a_reserved_or_unusable_base_starts_at_the_suffix() {
        assert_eq!(candidates("admin@x.org", counter())[0], "admin-417");
        assert_eq!(
            candidates("a@x.org", counter())[0],
            "a-417",
            "one letter is too short"
        );
        assert_eq!(
            candidates("+tag@x.org", counter()).len(),
            1,
            "only the fallback"
        );
    }

    #[test]
    fn every_candidate_is_a_valid_username() {
        let emails = [
            "Jane.Doe+x@x.org",
            "admin@x.org",
            "+@x.org",
            "xn--abc@x.org",
            "Ünïcode@x.org",
        ];
        for email in emails {
            for candidate in candidates(email, rand::random::<u32>) {
                assert!(
                    validate_username(&candidate).is_ok(),
                    "{email} → {candidate}"
                );
            }
        }
    }
}
```

Add `mod username;` to `server/src/email_login/mod.rs` after `mod flow;`, and to `server/Cargo.toml` under `[dependencies]`, after `uuid`:

```toml
# Usernames for email-only accounts (email login, H4). The same 0.10 copy
# brolly-identity already links.
rand = "0.10.2"
```

- [ ] **Step 2: Run them to make sure they fail**

Run: `cargo test -p brolly-server --lib email_login::username > /tmp/x.log 2>&1; tail -15 /tmp/x.log`
Expected: compile error, `unresolved imports super::base, super::candidates`.

- [ ] **Step 3: Implement**

Above the tests in `server/src/email_login/username.rs`:

```rust
//! The username an email-only account gets (email login, spec H4).
//!
//! Usernames are subdomains, so the address must never appear: the local
//! part is cut to what `validate_username` accepts, and a collision, a
//! reservation or an unusable result takes a random three-digit suffix.

use crate::auth::validate_username;

/// Room for `-NNN` inside the 32-character limit.
const BASE_MAX: usize = 28;
const SUFFIX_TRIES: usize = 5;
const FALLBACK_LEN: usize = 8;
const FALLBACK_ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";

/// The local part, lowercased, from the first `+` dropped, every run of
/// characters outside `[a-z0-9]` one `-`, cut to 28 and trimmed of `-`.
/// Trimmed after the cut, so a cut landing on a hyphen leaves none.
pub(super) fn base(email: &str) -> String {
    let local = email.rsplit_once('@').map_or(email, |(local, _)| local);
    let local = local.split('+').next().unwrap_or_default().to_lowercase();
    let mut out = String::new();
    for c in local.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let cut: String = out.chars().take(BASE_MAX).collect();
    cut.trim_matches('-').to_string()
}

/// Every username to try, in order: the base if it is usable, up to five
/// suffixed forms, then one random fallback. The caller tries each until
/// provisioning stops answering `UsernameTaken`; `random` is injected so the
/// order is testable.
pub(super) fn candidates(email: &str, mut random: impl FnMut() -> u32) -> Vec<String> {
    let base = base(email);
    let mut out = Vec::with_capacity(SUFFIX_TRIES + 2);
    if validate_username(&base).is_ok() {
        out.push(base.clone());
    }
    for _ in 0..SUFFIX_TRIES {
        let candidate = format!("{base}-{:03}", random() % 1000);
        if validate_username(&candidate).is_ok() && !out.contains(&candidate) {
            out.push(candidate);
        }
    }
    let fallback: String = (0..FALLBACK_LEN)
        .map(|_| {
            let i = random() as usize % FALLBACK_ALPHABET.len();
            char::from(FALLBACK_ALPHABET.get(i).copied().unwrap_or(b'a'))
        })
        .collect();
    out.push(fallback);
    out
}
```

- [ ] **Step 4: Run them**

Run: `cargo test -p brolly-server --lib email_login::username > /tmp/x.log 2>&1; tail -5 /tmp/x.log`
Expected: `test result: ok. 5 passed`.

### Task 5.2: Provisioning at finish, the step's new account, the email's new-account line

**Files:**
- Modify: `server/src/email_login/account.rs` (`Resolved::Create`, `create`, `CreateError`)
- Modify: `server/src/email_login/flow.rs` (`send_in_background`; `code`, `link_confirm`, `finish`, `finish_row`, `finish_claimed`, `claim` thread `client`; `new_account`; `retry_page`)
- Modify: `server/src/email_login/mod.rs` (`retry_after`)
- Modify: `server/src/email_login/pages.rs` (`RetryPage`)
- Create: `server/templates/email_login/retry.html`
- Modify: `server/src/email_login/locale.rs` (`signup_limited_heading`, `try_again`)
- Test: `server/tests/email_login.rs`

- [ ] **Step 1: Write the failing tests**

Append to `server/tests/email_login.rs`:

```rust
/// The secret half of a `name=secret` cookie pair.
fn secret_of(cookie: &str) -> &str {
    cookie.split_once('=').unwrap().1
}

#[tokio::test]
async fn a_new_email_gets_an_account_when_the_login_finishes_and_not_before() {
    let h = harness_signup().await;
    let cookie = start(&h, "new.person@example.org").await;
    let m = mail(&h, 1).await;
    let line = "This will create an account on brolly.test";
    assert!(m[0].text.contains(line), "{}", m[0].text);
    let before = db::find_by_email(&h.db.pool, "new.person@example.org")
        .await
        .unwrap();
    assert!(before.is_none(), "no account before the address is proven");

    let body = format!("code={}", code(&m[0]));
    let reply = send(&h, post_form("/login/email/code", &body, Some(&cookie))).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    assert_eq!(logged_in_as(&h, &reply).await, "new-person");
    let user = db::find_by_email(&h.db.pool, "new.person@example.org")
        .await
        .unwrap()
        .unwrap();
    assert!(user.email_verified);
    let sql = "SELECT password_hash IS NULL FROM users WHERE id = $1";
    let (no_password,): (bool,) = sqlx::query_as(sql)
        .bind(user.id)
        .fetch_one(&h.db.pool)
        .await
        .unwrap();
    assert!(no_password);

    // A WebID other Solid servers can log in with: it names this issuer and the pod.
    let mut request = get("/profile", None);
    let headers = request.headers_mut();
    headers.insert(header::HOST, "new-person.brolly.test".parse().unwrap());
    headers.insert(header::ACCEPT, "text/turtle".parse().unwrap());
    let profile = send(&h, request).await;
    assert_eq!(profile.status, StatusCode::OK);
    for needle in [
        "oidcIssuer",
        "https://brolly.test",
        "storage",
        "https://new-person.brolly.test/",
    ] {
        assert!(profile.body.contains(needle), "{needle}: {}", profile.body);
    }
}

#[tokio::test]
async fn a_taken_username_takes_a_suffix() {
    let h = harness_signup().await;
    db::create_user(&h.db.pool, "jane-doe", None, "someone-elses-1", "member")
        .await
        .unwrap();
    let cookie = start(&h, "jane.doe@example.org").await;
    let m = mail(&h, 1).await;
    let body = format!("code={}", code(&m[0]));
    let reply = send(&h, post_form("/login/email/code", &body, Some(&cookie))).await;
    let username = logged_in_as(&h, &reply).await;
    let suffix = username.strip_prefix("jane-doe-").expect("suffixed");
    assert_eq!(suffix.len(), 3);
    assert!(suffix.chars().all(|c| c.is_ascii_digit()));
}

#[tokio::test]
async fn two_finishes_for_one_new_email_make_one_account() {
    let h = harness_signup().await;
    let first = start(&h, "twin@example.org").await;
    let second = start(&h, "twin@example.org").await;
    for cookie in [&first, &second] {
        let row = brolly_identity::email_logins::by_browser(&h.db.pool, secret_of(cookie))
            .await
            .unwrap()
            .unwrap();
        let confirmed = brolly_identity::email_logins::confirm(&h.db.pool, row.id).await;
        assert!(confirmed.unwrap());
    }

    let (a, b) = tokio::join!(
        send(&h, post_form("/login/email/finish", "", Some(&first))),
        send(&h, post_form("/login/email/finish", "", Some(&second))),
    );
    assert_eq!(logged_in_as(&h, &a).await, "twin");
    assert_eq!(
        logged_in_as(&h, &b).await,
        "twin",
        "the loser found the winner's account"
    );
    let sql = "SELECT count(*) FROM users WHERE username LIKE 'twin%'";
    let (accounts,): (i64,) = sqlx::query_as(sql).fetch_one(&h.db.pool).await.unwrap();
    assert_eq!(accounts, 1, "one account, so one pod");
}

#[tokio::test]
async fn the_signup_gate_at_finish_leaves_the_login_to_retry() {
    let h = harness_signup().await;
    let cookie = start(&h, "later@example.org").await;
    let m = mail(&h, 1).await;
    while h.limiter.check(Gate::Signup, "unknown").is_ok() {}

    let body = format!("code={}", code(&m[0]));
    let reply = send(&h, post_form("/login/email/code", &body, Some(&cookie))).await;
    assert_eq!(reply.status, StatusCode::TOO_MANY_REQUESTS);
    let limited = "Too many new accounts from this network";
    assert!(reply.body.contains(limited), "{}", reply.body);
    assert!(
        reply.body.contains("action=\"/login/email/finish\""),
        "a way to try again"
    );
    let account = db::find_by_email(&h.db.pool, "later@example.org")
        .await
        .unwrap();
    assert!(account.is_none());
    assert_eq!(
        status_of(&h, &cookie).await,
        "confirmed",
        "released, so it can be retried"
    );
}

#[tokio::test]
async fn the_steps_new_account_is_a_fresh_one() {
    let h = harness_signup().await;
    unproven_carol(&h).await;
    let (cookie, _) = to_the_step(&h).await;

    let reply = send(
        &h,
        post_form("/login/email/claim", "choice=new", Some(&cookie)),
    )
    .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    let username = logged_in_as(&h, &reply).await;
    assert!(username.starts_with("carol-"), "carol is taken: {username}");
    let fresh = db::find_by_email(&h.db.pool, "carol@example.org")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(fresh.username, username);
    assert!(fresh.email_verified);
}
```

- [ ] **Step 2: Run them to make sure they fail**

Run: `cargo test -p brolly-server --test email_login -- new_email taken_username two_finishes signup_gate_at_finish steps_new > /tmp/x.log 2>&1; grep -E "^test |test result" /tmp/x.log`
Expected: five tests run and all fail — no mail goes to an unknown address yet, finish answers it 410, and the step's new account ends on that 410 too.

- [ ] **Step 3: `Create`, `create`, `CreateError`**

Replace the whole of `server/src/email_login/account.rs` with:

```rust
//! Who a proven email logs in as, or which account it gets (spec
//! 2026-11-30, H4).

use crate::AppState;
use crate::provision::{self, AccountError, NewAccount};
use brolly_identity::db::{self, DbError, User};

pub(super) enum Resolved {
    LogIn(User),
    Disabled,
    /// Unverified, with a password: the step before anything else (H4).
    Claim(User),
    /// No account, and signup is on: one is made at finish (H4).
    Create,
    /// Nothing to log in to: the finish answers as for an expired login.
    Unavailable,
}

pub(super) async fn resolve(state: &AppState, email: &str) -> Result<Resolved, DbError> {
    let Some(user) = db::find_by_email(&state.pool, email).await? else {
        let signup = state.email_login.as_ref().is_some_and(|c| c.signup);
        return Ok(if signup {
            Resolved::Create
        } else {
            Resolved::Unavailable
        });
    };
    // Disabled first, verified or not: an admin's disable is not something an
    // email can step around (H4).
    if !user.is_active() {
        return Ok(Resolved::Disabled);
    }
    // A proven address, or no password for anyone else to hold.
    if user.email_verified || !db::has_password(&state.pool, user.id).await? {
        return Ok(Resolved::LogIn(user));
    }
    Ok(Resolved::Claim(user))
}

/// Why [`create`] made no account.
pub(super) enum CreateError {
    /// The address became somebody's first: another finish, `/register` or
    /// the service API. The caller resolves again.
    EmailTaken,
    /// Already logged.
    Failed,
}

/// Provision an email-only account for a proven address (H4): no password,
/// the email verified, a username from [`super::username::candidates`].
/// Everything every other signup gets, through the one `provision::account`,
/// which undoes itself on a partial failure (chunk 2).
///
/// The `Signup` token is the caller's to take — finish takes it, and the
/// step takes it before it unlinks anything — so one account never costs two.
pub(super) async fn create(state: &AppState, email: &str) -> Result<User, CreateError> {
    for username in super::username::candidates(email, rand::random::<u32>) {
        let new = NewAccount {
            username: &username,
            email: Some(email),
            password: None,
            role: "member",
        };
        let made = provision::account(
            &state.pool,
            &state.stores,
            &state.commits,
            new,
            &state.base_domain,
            state.plc_client.as_ref(),
        )
        .await;
        match made {
            Ok((user, event)) => {
                if let Some(event) = event {
                    // The fast path; the log is the durable record.
                    let _ = state
                        .commits
                        .send(brolly_atproto::firehose::Event::Identity(event));
                }
                tracing::info!(user = %user.id, "an email login made an account");
                return Ok(user);
            }
            Err(AccountError::UsernameTaken) => continue,
            Err(AccountError::EmailTaken) => return Err(CreateError::EmailTaken),
            Err(e) => {
                tracing::error!(error = %e, "provisioning an email login's account failed");
                return Err(CreateError::Failed);
            }
        }
    }
    tracing::error!("every username candidate for an email login was taken");
    Err(CreateError::Failed)
}
```

- [ ] **Step 4: The retry page**

`Text` gains, after `signup_limited_after`, `pub signup_limited_heading: &'static str,` and `pub try_again: &'static str,`.
- `EN`: `signup_limited_heading: "Your account is not made yet",` and `try_again: "Try again",`.
- `NL`: `signup_limited_heading: "Je account is nog niet aangemaakt",` and `try_again: "Opnieuw proberen",`.

Create `server/templates/email_login/retry.html`:

```html
{% extends "base.html" %}
{% block lang %}{{ lang }}{% endblock %}
{% block title %}{{ t.signup_limited_heading }} — {{ chrome.instance_name }}{% endblock %}
{% block header %}{% endblock %}
{% block footer %}{% endblock %}

{% block content %}
<div class="door">
  <div class="door-name">
    <div class="door-name-top">
      <h1>{{ chrome.instance_name }}</h1>
    </div>
    <p class="fine-print fine-print-wide">{% include "_fine_print.html" %}</p>
  </div>

  <div class="door-act">
    <div class="wrap">
      <h2>{{ t.signup_limited_heading }}</h2>
      <p class="error" role="alert">{{ t.signup_limited_before }} {{ minutes }} {{ t.signup_limited_after }}</p>
      {# The claim was released (spec H4): posting finish again is the retry.
         No poll here, so the page cannot loop on its own 429. #}
      <form method="post" action="/login/email/finish" class="stack-form">
        <button type="submit" class="button button-primary">{{ t.try_again }}</button>
      </form>
      <p class="fine-print fine-print-narrow">{% include "_fine_print.html" %}</p>
    </div>
  </div>
</div>
{% endblock %}
```

In `pages.rs`, after `ClaimPage`:

```rust
/// A proven new address the `Signup` gate refused at finish (spec H4).
#[derive(Template)]
#[template(path = "email_login/retry.html")]
pub struct RetryPage<'a> {
    pub chrome: Chrome<'a>,
    pub lang: &'static str,
    pub t: &'static Text,
    pub minutes: u64,
}
```

In `mod.rs`, after `minutes`:

```rust
/// `Retry-After` in whole seconds, rounded up — `ratelimit::too_many`'s rule.
fn retry_after(response: &mut Response, wait: std::time::Duration) {
    let seconds = wait.as_secs_f64().ceil().max(1.0) as u64;
    if let Ok(value) = HeaderValue::from_str(&seconds.to_string()) {
        response.headers_mut().insert(header::RETRY_AFTER, value);
    }
}
```

In `flow.rs`, add `retry_after` to the `use super::{…}` list and `RetryPage` to the `use super::pages::{…}` line.

- [ ] **Step 5: The client reaches finish; finish creates**

The `Signup` gate is keyed by the client's address, which `finish_row`'s callers don't extract yet. In `server/src/email_login/flow.rs`, replace these whole functions.

`code`:

```rust
/// `POST /login/email/code`
pub async fn code(
    State(state): State<AppState>,
    Extension(ClientKey(client)): Extension<ClientKey>,
    headers: HeaderMap,
    Form(form): Form<CodeForm>,
) -> Response {
    let (row, locale) = match live_row(&state, &headers).await {
        Ok(live) => live,
        Err(answer) => return answer,
    };
    if row.state(now()) == Row::Confirmed {
        return finish_row(&state, row, locale, &client).await;
    }
    // Chunk 6: the `EmailCodeAddress` gate, consulted here.
    match email_logins::try_code(&state.pool, row.id, &form.code).await {
        Ok(CodeResult::Right) => finish_row(&state, row, locale, &client).await,
        Ok(CodeResult::Wrong) => wait_page(
            &state,
            &row,
            locale,
            Some(locale.text().wrong_code),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        Ok(CodeResult::Dead) => notice(&state, locale, StatusCode::GONE, Notice::Expired),
        Err(e) => {
            tracing::error!(error = %e, "checking an email login code failed");
            server_error()
        }
    }
}
```

`link_confirm`:

```rust
/// `POST /login/email/link`
pub async fn link_confirm(
    State(state): State<AppState>,
    Extension(ClientKey(client)): Extension<ClientKey>,
    headers: HeaderMap,
    Form(form): Form<LinkForm>,
) -> Response {
    let (row, locale) = match link_row(&state, &headers, Some(&form.t)).await {
        Ok(live) => live,
        Err(answer) => return answer,
    };
    if is_waiting_browser(&headers, &row) {
        // The browser that asked: finish in this tab. The client completes
        // from IndexedDB; the waiting tab reads `finished`. A pending row is
        // confirmed and claimed in one statement, so the waiting tab's poll
        // cannot start a second finish while this one provisions.
        if row.state(now()) == Row::Confirmed {
            return finish_row(&state, row, locale, &client).await;
        }
        return match email_logins::confirm_and_claim(&state.pool, row.id).await {
            Ok(Some(email)) => finish_claimed(&state, row, locale, email, &client).await,
            Ok(None) => notice(&state, locale, StatusCode::GONE, Notice::LinkExpired),
            Err(e) => {
                tracing::error!(error = %e, "confirming an email login failed");
                server_error()
            }
        };
    }
    if row.state(now()) == Row::Confirmed {
        return notice(&state, locale, StatusCode::OK, Notice::AlreadyConfirmed);
    }
    let wrong = || {
        link_page_for(
            &state,
            &row,
            locale,
            &form.t,
            true,
            Some(locale.text().wrong_number),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
    };
    // Something that is not a three-digit number is a typo, not a guess: it
    // is answered as wrong and costs no try.
    let Some(number) = form
        .number
        .as_deref()
        .map(str::trim)
        .filter(|n| n.len() == 3)
        .and_then(|n| n.parse::<i16>().ok())
    else {
        return wrong();
    };
    match email_logins::try_match(&state.pool, row.id, number).await {
        Ok(MatchResult::Right) => notice(&state, locale, StatusCode::OK, Notice::Done),
        Ok(MatchResult::Wrong) => wrong(),
        Ok(MatchResult::Dead) => notice(&state, locale, StatusCode::GONE, Notice::LinkExpired),
        Err(e) => {
            tracing::error!(error = %e, "checking an email login number failed");
            server_error()
        }
    }
}
```

`finish`:

```rust
/// `POST /login/email/finish`
pub async fn finish(
    State(state): State<AppState>,
    Extension(ClientKey(client)): Extension<ClientKey>,
    headers: HeaderMap,
) -> Response {
    match live_row(&state, &headers).await {
        Ok((row, locale)) if row.state(now()) == Row::Confirmed => {
            finish_row(&state, row, locale, &client).await
        }
        Ok(_) => Redirect::to("/login/email/wait").into_response(),
        Err(answer) => answer,
    }
}
```

`finish_row`:

```rust
/// A confirmed row, in the browser that started it: claim it (one finish
/// wins; a claimed row reads `finished`), then finish it.
async fn finish_row(state: &AppState, row: PendingLogin, locale: Locale, client: &str) -> Response {
    match email_logins::claim(&state.pool, row.id).await {
        Ok(Some(email)) => finish_claimed(state, row, locale, email, client).await,
        Ok(None) => notice(state, locale, StatusCode::OK, Notice::Finished),
        Err(e) => {
            tracing::error!(error = %e, "claiming an email login failed");
            server_error()
        }
    }
}
```

`finish_claimed` (chunk 4's), now with `client` and the `Create` arm:

```rust
/// A row this request has claimed: find or make the account and log in.
/// Anything short of a login releases the claim, so the row can be finished
/// again until it expires — the step included: it is never rendered while
/// the row is claimed, so its own post can claim it (spec H4).
async fn finish_claimed(
    state: &AppState,
    row: PendingLogin,
    locale: Locale,
    email: String,
    client: &str,
) -> Response {
    let answer = match account::resolve(state, &email).await {
        Ok(account::Resolved::LogIn(user)) => return log_in(state, &row, user).await,
        Ok(account::Resolved::Create) => match new_account(state, locale, &email, client).await {
            Ok(user) => return log_in(state, &row, user).await,
            Err(answer) => answer,
        },
        Ok(account::Resolved::Claim(user)) => {
            claim_page(state, locale, &user.username, None, StatusCode::OK)
        }
        Ok(account::Resolved::Disabled) => {
            notice(state, locale, StatusCode::FORBIDDEN, Notice::Disabled)
        }
        Ok(account::Resolved::Unavailable) => {
            notice(state, locale, StatusCode::GONE, Notice::Expired)
        }
        Err(e) => {
            tracing::error!(error = %e, "resolving an email login's account failed");
            server_error()
        }
    };
    release(state, &row).await;
    answer
}

/// A new account for a proven address (spec H4): the `Signup` token, then
/// provisioning. Losing the race to `EmailTaken` resolves once more and takes
/// the winner's account — there is no lock; `users.email`'s `UNIQUE` is the
/// arbiter. `Err` is the answer to give, after the caller releases.
async fn new_account(
    state: &AppState,
    locale: Locale,
    email: &str,
    client: &str,
) -> Result<User, Response> {
    if let Err(wait) = state.limiter.check(Gate::Signup, client) {
        return Err(retry_page(state, locale, wait));
    }
    match account::create(state, email).await {
        Ok(user) => Ok(user),
        Err(account::CreateError::Failed) => Err(server_error()),
        Err(account::CreateError::EmailTaken) => match account::resolve(state, email).await {
            Ok(account::Resolved::LogIn(user)) => Ok(user),
            Ok(account::Resolved::Claim(user)) => Err(claim_page(
                state,
                locale,
                &user.username,
                None,
                StatusCode::OK,
            )),
            Ok(account::Resolved::Disabled) => Err(notice(
                state,
                locale,
                StatusCode::FORBIDDEN,
                Notice::Disabled,
            )),
            Ok(_) => Err(notice(state, locale, StatusCode::GONE, Notice::Expired)),
            Err(e) => {
                tracing::error!(error = %e, "resolving an email login's account failed");
                Err(server_error())
            }
        },
    }
}

/// The `Signup` gate refused a proven new address: the claim is released,
/// and the page offers to post finish again.
fn retry_page(state: &AppState, locale: Locale, wait: std::time::Duration) -> Response {
    let page = RetryPage {
        chrome: state.chrome(),
        lang: locale.tag(),
        t: locale.text(),
        minutes: minutes(wait),
    };
    let mut response = (StatusCode::TOO_MANY_REQUESTS, render(&page)).into_response();
    retry_after(&mut response, wait);
    response
}
```

- [ ] **Step 6: The step's new account provisions**

Replace the whole function `claim` (chunk 4's) with:

```rust
/// `POST /login/email/claim` — the unverified account's step (spec H4).
///
/// Finish's guards: the waiting browser's cookie and a confirmed row. The
/// handler claims the row before anything else, so of two tabs on the step
/// the first post wins and the other reads `finished`; it releases the claim
/// on anything short of a login.
pub async fn claim(
    State(state): State<AppState>,
    Extension(ClientKey(client)): Extension<ClientKey>,
    headers: HeaderMap,
    Form(form): Form<ClaimForm>,
) -> Response {
    let (row, locale) = match live_row(&state, &headers).await {
        Ok(live) => live,
        Err(answer) => return answer,
    };
    if row.state(now()) != Row::Confirmed {
        return notice(&state, locale, StatusCode::GONE, Notice::Expired);
    }
    let email = match email_logins::claim(&state.pool, row.id).await {
        Ok(Some(email)) => email,
        Ok(None) => return notice(&state, locale, StatusCode::OK, Notice::Finished),
        Err(e) => {
            tracing::error!(error = %e, "claiming an email login failed");
            return server_error();
        }
    };
    let user = match account::resolve(&state, &email).await {
        Ok(account::Resolved::Claim(user)) => user,
        // The address was unlinked by another tab, or the account was
        // verified or disabled meanwhile: finish answers that, claim held.
        Ok(_) => return finish_claimed(&state, row, locale, email, &client).await,
        Err(e) => {
            tracing::error!(error = %e, "resolving the claim step failed");
            release(&state, &row).await;
            return server_error();
        }
    };
    let t = locale.text();

    let answer = match form.choice.as_str() {
        "password" => {
            // `/login`'s two gates, so the step is no cheaper a password
            // oracle than the login form.
            let account = format!("user:{}", user.username);
            let gates = state
                .limiter
                .check(Gate::Login, &format!("addr:{client}"))
                .and_then(|()| state.limiter.check(Gate::Login, &account));
            match gates {
                Err(wait) => too_many(wait),
                Ok(()) => match db::authenticate(&state.pool, &user.username, &form.password).await
                {
                    Ok(user) => match db::mark_email_verified(&state.pool, user.id).await {
                        Ok(()) => return log_in(&state, &row, user).await,
                        Err(e) => {
                            tracing::error!(error = %e, "marking an email verified failed");
                            server_error()
                        }
                    },
                    Err(DbError::BadCredentials) => claim_page(
                        &state,
                        locale,
                        &user.username,
                        Some(t.claim_wrong_password),
                        StatusCode::UNAUTHORIZED,
                    ),
                    Err(e) => {
                        tracing::error!(error = %e, "checking the claim password failed");
                        server_error()
                    }
                },
            }
        }
        "new" if offer_new(&state) => {
            // The token before the unlink (H4): a refusal leaves the address
            // where it was. Provisioned here rather than through
            // `new_account`, which would take a second token.
            match state.limiter.check(Gate::Signup, &client) {
                Err(wait) => {
                    let message = format!(
                        "{} {} {}",
                        t.signup_limited_before,
                        minutes(wait),
                        t.signup_limited_after
                    );
                    claim_page(
                        &state,
                        locale,
                        &user.username,
                        Some(&message),
                        StatusCode::TOO_MANY_REQUESTS,
                    )
                }
                Ok(()) => match db::unlink_email(&state.pool, user.id).await {
                    Ok(()) => {
                        tracing::info!(user = %user.id, "an email login unlinked an unproven account");
                        match account::create(&state, &email).await {
                            Ok(user) => return log_in(&state, &row, user).await,
                            Err(account::CreateError::EmailTaken) => {
                                return finish_claimed(&state, row, locale, email, &client).await;
                            }
                            // The address is unlinked and the claim released:
                            // a retried finish resolves it as a new email.
                            Err(account::CreateError::Failed) => server_error(),
                        }
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "unlinking an email failed");
                        server_error()
                    }
                },
            }
        }
        _ => claim_page(
            &state,
            locale,
            &user.username,
            None,
            StatusCode::BAD_REQUEST,
        ),
    };
    release(&state, &row).await;
    answer
}
```

- [ ] **Step 7: The new-account line**

Replace the whole function `send_in_background` with:

```rust
/// Decide and send in a spawned task, never in the request: a request that
/// waited on the account lookup or on SMTP would take longer exactly when
/// the address gets mail (spec H5). Nothing about the address is logged.
fn send_in_background(
    state: &AppState,
    config: Arc<EmailLogin>,
    email: String,
    link_token: &str,
    code: &str,
    site: String,
    locale: Locale,
) {
    let pool = state.pool.clone();
    let instance = state.instance_name.clone();
    let link = format!(
        "https://{}/login/email/link?t={link_token}",
        state.base_domain
    );
    let code = code.to_string();
    tokio::spawn(async move {
        let new_account = match db::find_by_email(&pool, &email).await {
            Ok(Some(_)) => false,
            // With signup on, the new-account line (spec H5); off, no mail.
            Ok(None) if config.signup => true,
            Ok(None) => return,
            Err(e) => {
                tracing::error!(error = %e, "looking up an email login's address failed");
                return;
            }
        };
        let message = match (Email {
            to: &email,
            instance: &instance,
            site: &site,
            link: &link,
            code: &code,
            new_account,
            locale,
        })
        .render()
        {
            Ok(message) => message,
            Err(e) => {
                tracing::error!(error = %e, "rendering a login email failed");
                return;
            }
        };
        if let Err(e) = config.mailer.send(&config.from, message).await {
            tracing::error!(error = %e, "sending a login email failed");
        }
    });
}
```

- [ ] **Step 8: Run the tests**

Run: `cargo test -p brolly-server --test email_login --test ui_invariants > /tmp/x.log 2>&1; grep -E "^test result|FAILED" /tmp/x.log`
Expected: `test result: ok.` for both, with 30 in `email_login`. `retry.html` posts to `/login/email/finish`, which chunk 3 already lists.

### Task 5.3: Lints, commit, push

- [ ] **Step 1:** `cargo fmt --all && cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings > /tmp/clippy.log 2>&1 && ./tools/check-doc-paths.sh`
Expected: no output from the format check, no warnings, nothing from doc-paths.

- [ ] **Step 2: Commit and push**

```bash
git add server/Cargo.toml Cargo.lock \
  server/src/email_login/username.rs server/src/email_login/mod.rs \
  server/src/email_login/account.rs server/src/email_login/flow.rs \
  server/src/email_login/pages.rs server/src/email_login/locale.rs \
  server/templates/email_login/retry.html server/tests/email_login.rs
git commit -m "feat(email-login): a new email gets an account when its login finishes (H4)

With BROLLY_EMAIL_SIGNUP on, an unknown address is told an account will be
made, and finish makes it, after the address is proven and never before,
through the same provision::account every signup uses: no password, the
email verified, a username from the local part with a three-digit suffix on
collision. Two finishes racing for one address meet at users.email's UNIQUE
constraint; the loser logs in to the winner's account. The Signup gate is
taken once, at finish or at the step; a refusal releases the claim so
finish can be retried.

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
git push
```

---

## Chunk 6: Limits

The four new gates (spec H6): three on sending, one on wrong codes. A limited start writes nothing; the page reads the same for every address; the log names the gate.

### Task 6.1: The gates, buckets that remember their size, `check_with` and `peek`

**Files:**
- Modify: `server/src/ratelimit.rs`

- [ ] **Step 1: Write the failing tests**

Append inside `mod tests` in `server/src/ratelimit.rs`:

```rust
#[test]
fn the_email_gates_have_the_specs_numbers() {
    let hour = Duration::from_secs(3600);
    assert_eq!(Gate::EmailSendAddress.burst(), 3);
    assert_eq!(
        Gate::EmailSendAddress.refill_every(),
        Duration::from_secs(5 * 60)
    );
    assert_eq!(Gate::EmailSendIp.burst(), 10);
    assert_eq!(
        Gate::EmailSendIp.refill_every(),
        Duration::from_secs(3 * 60)
    );
    assert_eq!(Gate::EmailSendInstance.burst(), 200);
    assert_eq!(Gate::EmailSendInstance.refill_every() * 200, hour);
    assert_eq!(Gate::EmailCodeAddress.burst(), 10);
    assert_eq!(
        Gate::EmailCodeAddress.refill_every() * 10,
        hour * 24,
        "ten a day"
    );
}

#[test]
fn check_with_uses_the_burst_it_is_given() {
    let limiter = Limiter::new();
    let now = Instant::now();
    let refill = Duration::from_secs(1800);
    let gate = Gate::EmailSendInstance;
    for _ in 0..2 {
        assert!(
            limiter
                .check_with_at(gate, "instance", 2, refill, now)
                .is_ok()
        );
    }
    let wait = limiter
        .check_with_at(gate, "instance", 2, refill, now)
        .unwrap_err();
    assert!(wait <= refill);
    assert!(
        limiter
            .check_with_at(gate, "instance", 2, refill, now + wait)
            .is_ok()
    );
}

#[test]
fn a_pruned_bucket_is_judged_by_its_own_size() {
    // A configured instance gate larger than the default, partly spent.
    let limiter = Limiter::new();
    let now = Instant::now();
    let (gate, burst, refill) = (Gate::EmailSendInstance, 500, Duration::from_secs_f64(7.2));
    for _ in 0..300 {
        limiter
            .check_with_at(gate, "instance", burst, refill, now)
            .unwrap();
    }
    // Enough other buckets to make the next check prune.
    for i in 0..=PRUNE_ABOVE {
        limiter
            .check_at(Gate::Login, &format!("k{i}"), now)
            .unwrap();
    }
    let later = now + Duration::from_secs(60);
    limiter.check_at(Gate::Login, "trigger", later).unwrap();
    // 200 left, plus 60 s of refill: about 208, not a fresh 500.
    let granted = (0..500)
        .take_while(|_| {
            limiter
                .check_with_at(gate, "instance", burst, refill, later)
                .is_ok()
        })
        .count();
    assert_eq!(granted, 208, "a part-spent bucket is never pruned as full");
}

#[test]
fn peek_says_whether_a_token_is_there_without_spending_it() {
    let limiter = Limiter::new();
    let now = Instant::now();
    let (gate, key) = (Gate::EmailCodeAddress, "email:a@x");
    assert!(limiter.peek_at(gate, key, now), "a fresh key is full");
    for _ in 0..gate.burst() {
        assert!(limiter.peek_at(gate, key, now));
        limiter.check_at(gate, key, now).unwrap();
    }
    assert!(!limiter.peek_at(gate, key, now));
    assert!(
        !limiter.peek_at(gate, key, now),
        "peeking spent and refilled nothing"
    );
    assert!(limiter.peek_at(gate, key, now + gate.refill_every()));
}
```

- [ ] **Step 2: Run them to make sure they fail**

Run: `cargo test -p brolly-server --lib ratelimit > /tmp/x.log 2>&1; tail -10 /tmp/x.log`
Expected: compile errors — no variant `EmailSendAddress`, no methods `check_with_at` or `peek_at`.

- [ ] **Step 3: The gates**

Add to `enum Gate`, after `ServicePassword`:

```rust
    /// One address's login emails (email login, H6): every start and
    /// resend, whether or not the address has an account.
    EmailSendAddress,
    /// One client address's login emails, across every address it asks for.
    EmailSendIp,
    /// The instance's login emails. Its burst is `BROLLY_EMAIL_HOURLY_LIMIT`,
    /// passed through [`Limiter::check_with`]; the numbers here are the
    /// default's (200 an hour).
    EmailSendInstance,
    /// Wrong codes for one address, across every pending login for it: ten
    /// a day, so the six-digit code is not worth guessing (H6).
    EmailCodeAddress,
```

In `burst()`, after `Gate::ServicePassword => 10,`:

```rust
            Gate::EmailSendAddress => 3,
            Gate::EmailSendIp => 10,
            Gate::EmailSendInstance => 200,
            Gate::EmailCodeAddress => 10,
```

In `refill_every()`, after the `Gate::ServicePassword` arm:

```rust
            Gate::EmailSendAddress => Duration::from_secs(5 * 60),
            Gate::EmailSendIp => Duration::from_secs(3 * 60),
            // 200 an hour.
            Gate::EmailSendInstance => Duration::from_secs(18),
            // 2.4 hours: ten a day.
            Gate::EmailCodeAddress => Duration::from_secs(8640),
```

- [ ] **Step 4: Buckets that remember their size**

Replace the whole `struct Bucket` and the whole `impl Limiter` block with:

```rust
/// A token bucket: `tokens` as of `at`, refilled lazily on the next look.
/// It remembers the burst and refill it was last checked with, so pruning
/// judges a bucket whose size is configuration (`check_with`) by that size
/// and not by its gate's default.
struct Bucket {
    tokens: f64,
    at: Instant,
    burst: f64,
    refill: f64,
}

impl Limiter {
    pub fn new() -> Self {
        Limiter {
            buckets: Mutex::new(HashMap::new()),
        }
    }

    /// Spend one attempt for `key` at `gate`. `Err` carries how long until
    /// the next attempt would be allowed.
    pub fn check(&self, gate: Gate, key: &str) -> Result<(), Duration> {
        self.check_at(gate, key, Instant::now())
    }

    pub fn check_at(&self, gate: Gate, key: &str, now: Instant) -> Result<(), Duration> {
        self.check_with_at(gate, key, gate.burst(), gate.refill_every(), now)
    }

    /// [`Limiter::check`] with a burst and refill the caller supplies, for a
    /// gate whose size is configuration (`EmailSendInstance`).
    pub fn check_with(
        &self,
        gate: Gate,
        key: &str,
        burst: u32,
        refill: Duration,
    ) -> Result<(), Duration> {
        self.check_with_at(gate, key, burst, refill, Instant::now())
    }

    pub fn check_with_at(
        &self,
        gate: Gate,
        key: &str,
        burst: u32,
        refill: Duration,
        now: Instant,
    ) -> Result<(), Duration> {
        let burst = f64::from(burst);
        let refill = refill.as_secs_f64();
        let mut buckets = self.buckets.lock().unwrap_or_else(PoisonError::into_inner);

        if buckets.len() > PRUNE_ABOVE {
            // A bucket refilled to its own burst is what a fresh key would
            // start from, so dropping it loses nothing.
            buckets.retain(|_, b| {
                let elapsed = now.saturating_duration_since(b.at).as_secs_f64();
                b.tokens + elapsed / b.refill < b.burst
            });
        }

        let bucket = buckets.entry((gate, key.to_string())).or_insert(Bucket {
            tokens: burst,
            at: now,
            burst,
            refill,
        });
        let elapsed = now.saturating_duration_since(bucket.at).as_secs_f64();
        bucket.tokens = (bucket.tokens + elapsed / refill).min(burst);
        bucket.at = now;
        bucket.burst = burst;
        bucket.refill = refill;

        if bucket.tokens >= 1.0 {
            bucket.tokens -= 1.0;
            Ok(())
        } else {
            let wait = (1.0 - bucket.tokens) * refill;
            Err(Duration::from_secs_f64(wait))
        }
    }

    /// Would `check` let one attempt through? Spends nothing — for a gate
    /// counted only on failure (`EmailCodeAddress`: asked first, spent on a
    /// wrong code).
    pub fn peek(&self, gate: Gate, key: &str) -> bool {
        self.peek_at(gate, key, Instant::now())
    }

    pub fn peek_at(&self, gate: Gate, key: &str, now: Instant) -> bool {
        let buckets = self.buckets.lock().unwrap_or_else(PoisonError::into_inner);
        match buckets.get(&(gate, key.to_string())) {
            None => gate.burst() >= 1,
            Some(b) => {
                let elapsed = now.saturating_duration_since(b.at).as_secs_f64();
                (b.tokens + elapsed / b.refill).min(b.burst) >= 1.0
            }
        }
    }
}
```

Add to the module doc comment's first paragraph: "and, for email login (H6), every login email — per address, per client and per instance — and every wrong code per address."

- [ ] **Step 5: Run them**

Run: `cargo test -p brolly-server --lib ratelimit > /tmp/x.log 2>&1; tail -5 /tmp/x.log`
Expected: `test result: ok. 8 passed`.

### Task 6.2: Wiring — sends at `begin` and `resend`, wrong codes at `code`

**Files:**
- Modify: `server/src/email_login/flow.rs`
- Modify: `server/src/email_login/locale.rs` (`too_many_codes`)
- Modify: `server/templates/email_login/wait.html`
- Test: `server/tests/email_login.rs`

- [ ] **Step 1: Write the failing tests**

Append to `server/tests/email_login.rs`:

```rust
/// The request as the client at `ip` (the `client_address` layer reads the
/// rightmost `X-Forwarded-For`).
fn as_client(ip: &str, mut request: Request<Body>) -> Request<Body> {
    let value = ip.parse().unwrap();
    request.headers_mut().insert("x-forwarded-for", value);
    request
}

async fn start_from(h: &Harness, email: &str, ip: &str) -> Reply {
    let body = format!("email={}", enc(email));
    send(h, as_client(ip, post_form("/login/email", &body, None))).await
}

async fn rows(h: &Harness) -> i64 {
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM email_logins")
        .fetch_one(&h.db.pool)
        .await
        .unwrap();
    n
}

async fn with_hourly_limit(limit: u32) -> Harness {
    let (mut config, outbox) = EmailLogin::capture(true);
    config.hourly_limit = limit;
    build(Some(config), outbox).await
}

#[tokio::test]
async fn an_address_gets_three_login_emails_then_waits() {
    let h = harness().await;
    known(&h, "alice", "alice@example.org").await;
    for i in 0..3 {
        let reply = start_from(&h, "alice@example.org", &format!("203.0.113.{i}")).await;
        assert_eq!(reply.status, StatusCode::SEE_OTHER, "start {i}");
    }
    let limited = start_from(&h, "alice@example.org", "203.0.113.9").await;
    assert_eq!(limited.status, StatusCode::TOO_MANY_REQUESTS);
    let message = "Too many login emails. Try again in";
    assert!(limited.body.contains(message), "{}", limited.body);
    assert!(
        limited.cookie(EMAIL_LOGIN_COOKIE).is_none(),
        "no cookie for a limited start"
    );
    let code_form = "action=\"/login/email/code\"";
    assert!(!limited.body.contains(code_form), "no row, so no forms");
    assert!(!limited.body.contains("We sent a link"), "nothing was sent");
    assert_eq!(rows(&h).await, 3, "no row for a limited start");
    mail(&h, 3).await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(h.outbox.messages().len(), 3, "no mail for a limited start");
}

#[tokio::test]
async fn a_client_gets_ten_login_emails_then_waits() {
    let h = harness().await;
    for i in 0..10 {
        let reply = start_from(&h, &format!("p{i}@example.org"), "198.51.100.7").await;
        assert_eq!(reply.status, StatusCode::SEE_OTHER, "start {i}");
    }
    let limited = start_from(&h, "p10@example.org", "198.51.100.7").await;
    assert_eq!(limited.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(rows(&h).await, 10);
}

#[tokio::test]
async fn the_instance_gate_is_as_large_as_the_configuration_says() {
    let h = with_hourly_limit(2).await;
    let a = start_from(&h, "a@example.org", "192.0.2.1").await;
    assert_eq!(a.status, StatusCode::SEE_OTHER);
    let b = start_from(&h, "b@example.org", "192.0.2.2").await;
    assert_eq!(b.status, StatusCode::SEE_OTHER);
    let limited = start_from(&h, "c@example.org", "192.0.2.3").await;
    assert_eq!(limited.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(limited.cookie(EMAIL_LOGIN_COOKIE).is_none());
}

#[tokio::test]
async fn the_limited_page_is_the_same_for_every_address() {
    let h = with_hourly_limit(1).await;
    known(&h, "alice", "alice@example.org").await;
    let bob = known(&h, "bob", "bob@example.org").await;
    sqlx::query("UPDATE users SET status = 'disabled' WHERE id = $1")
        .bind(bob.id)
        .execute(&h.db.pool)
        .await
        .unwrap();
    unproven_carol(&h).await;
    // Spend the instance's one email.
    start_from(&h, "spend@example.org", "192.0.2.50").await;

    let emails = [
        "alice@example.org",
        "bob@example.org",
        "carol@example.org",
        "dave@example.org",
    ];
    let mut pages = Vec::new();
    for (i, email) in emails.into_iter().enumerate() {
        let reply = start_from(&h, email, &format!("192.0.2.{i}")).await;
        assert!(
            !reply.body.contains(email),
            "the limited page names no address"
        );
        pages.push((reply.status, reply.body));
    }
    assert_eq!(pages[0].0, StatusCode::TOO_MANY_REQUESTS);
    assert!(
        pages.windows(2).all(|w| w[0] == w[1]),
        "the page names nothing about the address"
    );
}

#[tokio::test]
async fn resend_is_a_send() {
    let h = harness().await;
    known(&h, "alice", "alice@example.org").await;
    let cookie = start(&h, "alice@example.org").await;
    for _ in 0..2 {
        let reply = send(&h, post_form("/login/email/resend", "", Some(&cookie))).await;
        assert_eq!(reply.status, StatusCode::SEE_OTHER);
    }
    let limited = send(&h, post_form("/login/email/resend", "", Some(&cookie))).await;
    assert_eq!(limited.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(limited.body.contains("Too many login emails"));
    let number = "class=\"match-number\"";
    assert!(
        limited.body.contains(number),
        "the row is live: its number stays"
    );
    mail(&h, 3).await;
}

#[tokio::test]
async fn ten_wrong_codes_close_codes_for_the_address_but_not_the_link() {
    let h = harness().await;
    known(&h, "alice", "alice@example.org").await;
    // Two logins, five wrong codes each: the fifth kills each row (H3), so
    // every guess lands on a live one, and the address's gate is spent.
    for sent in 1..=2 {
        let cookie = start(&h, "alice@example.org").await;
        let m = mail(&h, sent).await;
        let bad = format!("code={}", wrong_code(&code(&m[sent - 1])));
        for _ in 0..5 {
            send(&h, post_form("/login/email/code", &bad, Some(&cookie))).await;
        }
    }

    let cookie = start(&h, "alice@example.org").await;
    let m = mail(&h, 3).await;
    let body = format!("code={}", code(&m[2]));
    let refused = send(&h, post_form("/login/email/code", &body, Some(&cookie))).await;
    assert_eq!(refused.status, StatusCode::TOO_MANY_REQUESTS);
    let message = "Too many wrong codes for this address. Use the link in the email.";
    assert!(refused.body.contains(message), "{}", refused.body);
    assert!(
        refused.cookie(SESSION_COOKIE).is_none(),
        "even the right code is refused"
    );
    let row = brolly_identity::email_logins::by_browser(&h.db.pool, secret_of(&cookie))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        row.code_attempts, 0,
        "the refusal does not count against the row"
    );

    let confirm = format!("t={}", token(&m[2]));
    let link = send(&h, post_form("/login/email/link", &confirm, Some(&cookie))).await;
    assert_eq!(link.status, StatusCode::SEE_OTHER, "the link still works");
    assert_eq!(logged_in_as(&h, &link).await, "alice");
}
```

- [ ] **Step 2: Run them to make sure they fail**

Run: `cargo test -p brolly-server --test email_login -- three_login_emails ten_login_emails instance_gate limited_page resend_is ten_wrong_codes > /tmp/x.log 2>&1; grep -E "^test |test result" /tmp/x.log`
Expected: six tests run and all fail, because nothing limits a start, a resend or a code yet.

- [ ] **Step 3: The string, and no "we sent" without a send**

`Text` gains `pub too_many_codes: &'static str,` after `wrong_code`.
- `EN`, after `wrong_code`: `too_many_codes: "Too many wrong codes for this address. Use the link in the email.",`
- `NL`, after `wrong_code`: `too_many_codes: "Te veel verkeerde codes voor dit adres. Gebruik de link in de e-mail.",`

A send refusal reuses chunk 3's `limited_before` / `limited_after`, which `wait.html` renders around `limited_minutes`.

In `server/templates/email_login/wait.html`, the line

```html
      <p class="lede">{{ t.wait_sent }} <strong>{{ email }}</strong>.</p>
```

becomes:

```html
      {# A limited start has no row and sent nothing (spec H6). #}
      {% if match_number.is_some() %}
      <p class="lede">{{ t.wait_sent }} <strong>{{ email }}</strong>.</p>
      {% endif %}
```

- [ ] **Step 4: The send gates and the limited page**

In `flow.rs`, after `link_page_for`:

```rust
/// The three send gates (spec H6), for `begin` and `resend` alike. Every
/// address is counted the same whether or not it has an account, so a
/// refusal says nothing about it, and the log names the gate and never the
/// address. Checked in turn, like `/login`'s two: a later refusal leaves the
/// earlier tokens spent, the cheaper error.
fn send_gates(
    state: &AppState,
    config: &EmailLogin,
    email: &str,
    client: &str,
) -> Result<(), Duration> {
    let limiter = &state.limiter;
    if let Err(wait) = limiter.check(Gate::EmailSendAddress, &format!("email:{email}")) {
        tracing::info!(gate = "EmailSendAddress", "a login email was refused");
        return Err(wait);
    }
    if let Err(wait) = limiter.check(Gate::EmailSendIp, &format!("addr:{client}")) {
        tracing::info!(gate = "EmailSendIp", "a login email was refused");
        return Err(wait);
    }
    let hourly = config.hourly_limit.max(1);
    let refill = Duration::from_secs_f64(3600.0 / f64::from(hourly));
    if let Err(wait) = limiter.check_with(Gate::EmailSendInstance, "instance", hourly, refill) {
        tracing::warn!(
            gate = "EmailSendInstance",
            hourly_limit = hourly,
            "the instance's login emails are spent; raise BROLLY_EMAIL_HOURLY_LIMIT \
             if this is real traffic"
        );
        return Err(wait);
    }
    Ok(())
}

/// The waiting page, refusing a send. Built from the locale, the site and
/// the wait only — the address is not shown when nothing was sent — so it
/// cannot differ by whose address it is. A start has no row: `match_number:
/// None` drops the number and the forms. A resend keeps its row's number.
fn limited(
    state: &AppState,
    locale: Locale,
    email: &str,
    site: &str,
    match_number: Option<i16>,
    wait: Duration,
) -> Response {
    let page = WaitPage {
        chrome: state.chrome(),
        lang: locale.tag(),
        t: locale.text(),
        email,
        site,
        match_number,
        error: None,
        limited_minutes: Some(minutes(wait)),
    };
    let mut response = (StatusCode::TOO_MANY_REQUESTS, render(&page)).into_response();
    retry_after(&mut response, wait);
    response
}
```

Add `use std::time::Duration;` to `flow.rs`.

Replace the whole function `begin` with:

```rust
/// Start a pending login and send its email in the background. The one start
/// path: `/login`'s form here, `authorize` in chunk 7. `client` keys the send
/// gates.
pub(crate) async fn begin(
    state: &AppState,
    config: Arc<EmailLogin>,
    email: String,
    return_to: String,
    site: Option<String>,
    locale: Locale,
    client: &str,
) -> Response {
    // The send gates (spec H6), before anything is written: a limited start
    // leaves no row, no cookie and no mail.
    if let Err(wait) = send_gates(state, &config, &email, client) {
        let site = site.as_deref().unwrap_or(state.instance_name.as_str());
        return limited(state, locale, &email, site, None, wait);
    }
    let started = match email_logins::start(
        &state.pool,
        &email,
        &return_to,
        site.as_deref(),
        locale.tag(),
    )
    .await
    {
        Ok(started) => started,
        Err(e) => {
            tracing::error!(error = %e, "starting an email login failed");
            return server_error();
        }
    };
    let site = site.unwrap_or_else(|| state.instance_name.clone());
    send_in_background(
        state,
        config,
        email,
        &started.link_token,
        &started.code,
        site,
        locale,
    );
    with_cookie(
        Redirect::to("/login/email/wait").into_response(),
        &browser_cookie(started.browser_secret),
    )
}
```

Replace the whole function `resend` with:

```rust
/// `POST /login/email/resend`
pub async fn resend(
    State(state): State<AppState>,
    Extension(ClientKey(client)): Extension<ClientKey>,
    headers: HeaderMap,
) -> Response {
    let (row, locale) = match live_row(&state, &headers).await {
        Ok(live) => live,
        Err(answer) => return answer,
    };
    let back = Redirect::to("/login/email/wait").into_response();
    let Some(config) = state.email_login.clone() else {
        return not_found();
    };
    if row.state(now()) == Row::Confirmed {
        return back;
    }
    let email = row.email.clone().unwrap_or_default();
    let site = site_label(&state, &row);
    // A resend is a send (spec H6).
    if let Err(wait) = send_gates(&state, &config, &email, &client) {
        return limited(&state, locale, &email, &site, Some(row.match_number), wait);
    }
    match email_logins::reissue(&state.pool, row.id).await {
        Ok(Some((link, code))) => {
            send_in_background(&state, config, email, &link, &code, site, locale);
            // The row's fifteen minutes restarted; so does this browser's
            // binding to it, or the cookie would die before the new link.
            match browser_secret(&headers) {
                Some(secret) => with_cookie(back, &browser_cookie(secret)),
                None => back,
            }
        }
        Ok(None) => back,
        Err(e) => {
            tracing::error!(error = %e, "reissuing an email login failed");
            server_error()
        }
    }
}
```

- [ ] **Step 5: The code gate**

Replace the whole function `code` (chunk 5's) with:

```rust
/// `POST /login/email/code`
pub async fn code(
    State(state): State<AppState>,
    Extension(ClientKey(client)): Extension<ClientKey>,
    headers: HeaderMap,
    Form(form): Form<CodeForm>,
) -> Response {
    let (row, locale) = match live_row(&state, &headers).await {
        Ok(live) => live,
        Err(answer) => return answer,
    };
    if row.state(now()) == Row::Confirmed {
        return finish_row(&state, row, locale, &client).await;
    }
    // Asked first, spent only on a wrong code (spec H6). A refusal does not
    // touch the row: the owner's own login keeps its five tries and its link.
    let key = format!("email:{}", row.email.as_deref().unwrap_or_default());
    if !state.limiter.peek(Gate::EmailCodeAddress, &key) {
        tracing::info!(gate = "EmailCodeAddress", "a login code was refused");
        return wait_page(
            &state,
            &row,
            locale,
            Some(locale.text().too_many_codes),
            StatusCode::TOO_MANY_REQUESTS,
        );
    }
    match email_logins::try_code(&state.pool, row.id, &form.code).await {
        Ok(CodeResult::Right) => finish_row(&state, row, locale, &client).await,
        Ok(CodeResult::Wrong) => {
            let _ = state.limiter.check(Gate::EmailCodeAddress, &key);
            wait_page(
                &state,
                &row,
                locale,
                Some(locale.text().wrong_code),
                StatusCode::UNPROCESSABLE_ENTITY,
            )
        }
        Ok(CodeResult::Dead) => {
            let _ = state.limiter.check(Gate::EmailCodeAddress, &key);
            notice(&state, locale, StatusCode::GONE, Notice::Expired)
        }
        Err(e) => {
            tracing::error!(error = %e, "checking an email login code failed");
            server_error()
        }
    }
}
```

- [ ] **Step 6: Run the tests**

Run: `cargo test -p brolly-server --test email_login --test ui_invariants > /tmp/x.log 2>&1; grep -E "^test result|FAILED" /tmp/x.log`
Expected: `test result: ok.` for both, with 36 in `email_login`. Chunk 3's tests stay inside the gates: at most two starts per address, and at most five from the harness's one `unknown` client. If one trips a gate, give it distinct addresses or use `start_from` with distinct IPs rather than loosening a gate.

### Task 6.3: Lints, the full suite, commit, push

- [ ] **Step 1:** `cargo fmt --all && cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings > /tmp/clippy.log 2>&1 && ./tools/check-doc-paths.sh`
Expected: no output from the format check, no warnings, nothing from doc-paths.

- [ ] **Step 2:** The whole suite, since the gates sit on shared paths: `export DOCKER_HOST=unix://$HOME/.orbstack/run/docker.sock; cargo test --workspace --no-fail-fast > /tmp/all.log 2>&1; grep -E "test result|FAILED|panicked" /tmp/all.log | sort | uniq -c`
Expected: every `test result: ok.`; rerun any lone `PoolTimedOut` failure singly before believing it.

- [ ] **Step 3: Commit and push**

```bash
git add server/src/ratelimit.rs server/src/email_login/flow.rs \
  server/src/email_login/locale.rs server/templates/email_login/wait.html \
  server/tests/email_login.rs
git commit -m "feat(email-login): limits on sends and wrong codes (H6)

Login emails cost the instance and reach people who may not have asked,
so every start and resend passes three gates: the address (3, then one
per five minutes), the client (10, then one per three minutes) and the
instance (BROLLY_EMAIL_HOURLY_LIMIT an hour), before any row, cookie or
mail exists. Wrong codes are counted per address across every pending
login for it, ten a day, which takes the six-digit code from roughly even
odds over a year of patient guessing to about one in 270. The refusal is
asked before the code is read and spends nothing on the row, so the link
still works. Every gate counts every address alike, so no refusal says
whether an address has an account; the log names the gate, never the
address, and warns when the instance's hourly allowance runs out. Buckets
now remember their own size, so pruning can no longer refill a configured
instance gate early.

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
git push
```

## Chunk 7: The triggers

The flow exists behind `POST /login/email`; this chunk connects it to the two
places a visitor arrives from: `authorize` with an email `login_hint` (H1), and
the "Log in with email" form on `/login` (H2). Both stay dormant until
`BROLLY_SMTP_URL` is set — `state.email_login` is `None` — and with it `None`,
every path below is today's.

### Task 7.1: `login_hint` and `ui_locales` travel with the request (H1)

**Files:**
- Modify: `server/src/solid_oidc.rs` (`AuthorizeParams`, `authorize_target`, and the unit test `the_login_redirect_reconstructs_the_whole_request` in its `mod tests`)

The pending login's `return_to` is `authorize_target(&params)`. Without the two
new fields it would come back without the hint — and the second authorize, now
with a session, could not tell a hinted request from a plain one — and without
the locale the visitor asked for.

- [ ] **Step 1: Extend the unit test so it fails**

In `server/src/solid_oidc.rs`, `mod tests`, replace the `AuthorizeParams`
literal and the expected list in `the_login_redirect_reconstructs_the_whole_request`:

```rust
        let params = AuthorizeParams {
            response_type: Some("code".into()),
            client_id: Some("urn:uuid:abc".into()),
            redirect_uri: Some("https://app.example/cb".into()),
            scope: "openid webid".into(),
            state: Some("xyz".into()),
            nonce: None,
            code_challenge: Some("chal".into()),
            code_challenge_method: Some("S256".into()),
            dpop_jkt: None,
            prompt: Some("login".into()),
            login_hint: Some("Visitor@Example.org".into()),
            ui_locales: Some("nl en".into()),
        };
        let target = authorize_target(&params);
        assert!(target.starts_with("/oauth/solid/authorize?"));
        for expected in [
            "response_type=code",
            "client_id=urn%3Auuid%3Aabc",
            "scope=openid+webid",
            "state=xyz",
            "code_challenge=chal",
            "code_challenge_method=S256",
            // Email login (H1): the hint and the locale come back with the
            // visitor, exactly as sent.
            "login_hint=Visitor%40Example.org",
            "ui_locales=nl+en",
        ] {
```

(The rest of the test — the `nonce=` and `prompt=` absences — stays.)

- [ ] **Step 2: Run it to see it fail**

Run: `cargo test -p brolly-server --lib the_login_redirect_reconstructs_the_whole_request > /tmp/t71.log 2>&1; tail -20 /tmp/t71.log`
Expected: compile error, `struct AuthorizeParams has no field named login_hint`.

- [ ] **Step 3: Add the fields and carry them**

In `AuthorizeParams`, after `prompt`:

```rust
    /// OIDC Core §3.1.2.1. An email address here starts an email login
    /// (email-login spec, H1) when email login is on; anything else is
    /// ignored, as it always was.
    login_hint: Option<String>,
    /// OIDC Core §3.1.2.1: the visitor's preferred languages, space
    /// separated. Read only by the email login's locale (H5).
    ui_locales: Option<String>,
```

In `authorize_target`, extend the array (after `("dpop_jkt", &params.dpop_jkt),`):

```rust
        ("login_hint", &params.login_hint),
        ("ui_locales", &params.ui_locales),
```

and add one sentence to its doc comment: "`login_hint` and `ui_locales` ride
along: an email login's `return_to` is this URL, and the request it returns
to must still be the one the client sent (email-login spec, H1)."

- [ ] **Step 4: Run the test to see it pass**

Run: `cargo test -p brolly-server --lib the_login_redirect_reconstructs_the_whole_request > /tmp/t71.log 2>&1 && tail -3 /tmp/t71.log`
Expected: `test result: ok. 1 passed`.

### Task 7.2: What counts as a visit (H1)

**Files:**
- Modify: `server/src/email_login/mod.rs` (one function, and its unit test in the existing `mod tests`)

The address check is chunk 3's `email_login::parse_email` (lowercased; one
`@`, a non-empty local part, a dotted domain, no whitespace, ≤254 bytes); the
trigger reuses it unchanged. What `authorize` needs on top is the one rule
`POST /login/email` doesn't: a GET starts a login only as a top-level
navigation.

- [ ] **Step 1: Write the failing unit test**

Append inside the existing `#[cfg(test)] mod tests` of `server/src/email_login/mod.rs`
(its `use super::*;` already brings `HeaderMap` and `HeaderValue` from chunk 3's
`use axum::http::{HeaderMap, HeaderValue, StatusCode, header};`):

```rust
fn fetch_headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (name, value) in pairs {
        map.append(*name, HeaderValue::from_static(value));
    }
    map
}

#[test]
fn only_a_top_level_navigation_starts_an_email_login() {
    let top_level =
        |pairs: &[(&'static str, &'static str)]| is_top_level_navigation(&fetch_headers(pairs));
    // A browser that names its destination must name a document.
    assert!(top_level(&[("sec-fetch-dest", "document")]));
    assert!(top_level(&[("sec-fetch-dest", "Document")]));
    // One that sends no Fetch Metadata at all (an old browser, a script)
    // is not refused for its age.
    assert!(top_level(&[]));
    for embedded in ["iframe", "image", "script", "empty", "frame", "object"] {
        let mut map = HeaderMap::new();
        map.insert("sec-fetch-dest", HeaderValue::from_str(embedded).unwrap());
        assert!(!is_top_level_navigation(&map), "{embedded}");
    }
    // Speculation-rules prefetches send `Sec-Fetch-Dest: document` too.
    let document = ("sec-fetch-dest", "document");
    for prefetch in [
        &[document, ("sec-purpose", "prefetch")][..],
        &[document, ("sec-purpose", "prefetch;prerender")][..],
        &[document, ("sec-purpose", "Prefetch")][..],
        &[("purpose", "prefetch")][..],
    ] {
        assert!(!top_level(prefetch), "{prefetch:?}");
    }
}
```

- [ ] **Step 2: Run it to see it fail**

Run: `cargo test -p brolly-server --lib email_login::tests > /tmp/t72.log 2>&1; tail -20 /tmp/t72.log`
Expected: compile error, `cannot find function is_top_level_navigation`.

- [ ] **Step 3: Implement**

Add to `server/src/email_login/mod.rs`, after `parse_email`:

```rust
/// Is this request a top-level navigation, the only kind that may start an
/// email login from `authorize` (spec H1)?
///
/// `authorize` is a GET, so any page can load it in an iframe or as an image
/// and make brolly send mail from its visitors' browsers. A browser that sends
/// `Sec-Fetch-Dest` must say `document`; one that sends none is let through.
/// Speculation-rules prefetches also say `document`, and say what they are in
/// `Sec-Purpose` (or the older `Purpose`), so either naming `prefetch` is
/// refused.
pub fn is_top_level_navigation(headers: &HeaderMap) -> bool {
    let document = headers
        .get("sec-fetch-dest")
        .is_none_or(|v| v.as_bytes().eq_ignore_ascii_case(b"document"));
    let prefetch = ["sec-purpose", "purpose"].iter().any(|name| {
        headers.get_all(*name).iter().any(|v| {
            v.to_str()
                .is_ok_and(|s| s.to_ascii_lowercase().contains("prefetch"))
        })
    });
    document && !prefetch
}
```

- [ ] **Step 4: Run it to see it pass**

Run: `cargo test -p brolly-server --lib email_login::tests > /tmp/t72.log 2>&1 && tail -3 /tmp/t72.log`
Expected: `test result: ok.`

### Task 7.3: The trigger in `authorize` (H1)

**Files:**
- Modify: `server/src/solid_oidc.rs` (`authorize`: imports, signature, the session branch)
- Modify: `server/src/email_login/mod.rs` (the `begin` re-export loses its `allow`)
- Test: `server/tests/email_login.rs` (append; chunk 3's harness: `Harness { db, router, outbox, .. }`, `harness()`, `build(Option<EmailLogin>, Outbox)`, `Reply { status, location, set_cookies, body }` with `cookie(name)`, `send`, the request builders `get`/`post_form`, and `known`, `mail`, `code`)

- [ ] **Step 1: Write the failing tests**

Append to `server/tests/email_login.rs`:

```rust
// --- the triggers (spec H1) ---------------------------------------------------

const SITE_REDIRECT: &str = "https://site.example/index.html";
/// A well-formed S256 challenge; nothing here redeems it.
const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
const NAVIGATION: &[(&str, &str)] = &[
    ("sec-fetch-dest", "document"),
    ("sec-fetch-mode", "navigate"),
];

/// Email login on with signup on, so an unknown address is mailed and the
/// absence of mail means something.
async fn with_signup() -> Harness {
    let (config, outbox) = EmailLogin::capture(true);
    build(Some(config), outbox).await
}

/// `BROLLY_SMTP_URL` unset.
async fn email_login_off() -> Harness {
    build(None, Outbox::default()).await
}

fn json_of(reply: &Reply) -> serde_json::Value {
    serde_json::from_str(&reply.body)
        .unwrap_or_else(|e| panic!("expected JSON, got {}: {e}", reply.body))
}

/// One query parameter of the reply's redirect.
fn redirect_param(reply: &Reply, key: &str) -> Option<String> {
    let location = reply.location.as_deref()?;
    let query = location.split_once('?').map(|(_, q)| q).unwrap_or("");
    form_urlencoded::parse(query.as_bytes())
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
}

/// A site registered the way solid-site-session registers (its `src/oidc.js:52-74`).
async fn register_site(h: &Harness) -> String {
    let request = Request::builder()
        .method("POST")
        .uri("/oauth/solid/register")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::json!({
                "client_name": "https://site.example/",
                "redirect_uris": [SITE_REDIRECT],
                "grant_types": ["authorization_code", "refresh_token"],
                "response_types": ["code"],
                "token_endpoint_auth_method": "none",
                "scope": "openid webid offline_access",
                "application_type": "web",
            })
            .to_string(),
        ))
        .unwrap();
    let reply = send(h, request).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    json_of(&reply)["client_id"].as_str().unwrap().to_string()
}

/// The authorize URL solid-site-session builds (`src/oidc.js:76-85`), with
/// `overrides` replacing or adding parameters — an empty value removes one.
fn site_authorize(client_id: &str, overrides: &[(&str, &str)]) -> String {
    let mut pairs: Vec<(&str, &str)> = vec![
        ("response_type", "code"),
        ("client_id", client_id),
        ("redirect_uri", SITE_REDIRECT),
        ("scope", "openid webid offline_access"),
        ("code_challenge", CHALLENGE),
        ("code_challenge_method", "S256"),
        ("state", "site-state"),
        ("nonce", "site-nonce"),
        ("prompt", "consent"),
    ];
    for (key, value) in overrides {
        pairs.retain(|(k, _)| k != key);
        if !value.is_empty() {
            pairs.push((*key, *value));
        }
    }
    let mut query = form_urlencoded::Serializer::new(String::new());
    for (key, value) in pairs {
        query.append_pair(key, value);
    }
    format!("/oauth/solid/authorize?{}", query.finish())
}

/// A GET of `url` with `headers`, as a browser tab would send it.
fn navigate(url: &str, cookie: Option<&str>, headers: &[(&str, &str)]) -> Request<Body> {
    let mut request = Request::builder().uri(url);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    request.body(Body::empty()).unwrap()
}

/// A session cookie for `user`, as `/login` would have set.
async fn signed_in(h: &Harness, user: &db::User) -> String {
    let token = db::create_session(&h.db.pool, user.id, time::Duration::days(1), None)
        .await
        .unwrap();
    format!("{SESSION_COOKIE}={token}")
}

/// Every pending login: `(email, site, return_to, locale)`.
async fn pending_logins(h: &Harness) -> Vec<(Option<String>, Option<String>, String, String)> {
    sqlx::query_as("SELECT email, site, return_to, locale FROM email_logins ORDER BY created_at")
        .fetch_all(&h.db.pool)
        .await
        .unwrap()
}

/// Nothing was sent: the background send has had its chance and taken none.
async fn assert_no_mail(h: &Harness) {
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(h.outbox.messages().is_empty(), "mail was sent");
}

/// The trigger's refusals all land where today's request did.
fn assert_today(reply: &Reply) {
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    let location = reply.location.as_deref().unwrap();
    assert!(location.starts_with("/login?next="), "{location}");
}

#[tokio::test]
async fn an_email_hint_on_a_navigation_starts_an_email_login() {
    let h = with_signup().await;
    let client = register_site(&h).await;
    let url = site_authorize(&client, &[("login_hint", "Visitor@Example.org")]);
    let reply = send(&h, navigate(&url, None, NAVIGATION)).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    assert_eq!(reply.location.as_deref(), Some("/login/email/wait"));
    reply
        .cookie(EMAIL_LOGIN_COOKIE)
        .expect("the waiting browser's cookie");

    let rows = pending_logins(&h).await;
    assert_eq!(rows.len(), 1);
    let (email, site, return_to, locale) = &rows[0];
    assert_eq!(email.as_deref(), Some("visitor@example.org"));
    assert_eq!(
        site.as_deref(),
        Some(SITE_REDIRECT),
        "the site is the redirect_uri"
    );
    assert!(
        return_to.starts_with("/oauth/solid/authorize?"),
        "{return_to}"
    );
    for kept in [
        "login_hint=Visitor%40Example.org",
        "state=site-state",
        "nonce=site-nonce",
        "redirect_uri=https%3A%2F%2Fsite.example%2Findex.html",
    ] {
        assert!(return_to.contains(kept), "{kept} missing from {return_to}");
    }
    assert!(!return_to.contains("prompt="), "{return_to}");
    assert_eq!(locale, "en");

    let m = mail(&h, 1).await;
    assert_eq!(m[0].to, "visitor@example.org");
    assert!(
        m[0].text
            .contains(&format!("A login to {SITE_REDIRECT} was requested")),
        "{}",
        m[0].text
    );
}

#[tokio::test]
async fn a_request_without_fetch_metadata_still_starts_one() {
    let h = harness().await;
    let client = register_site(&h).await;
    let url = site_authorize(&client, &[("login_hint", "visitor@example.org")]);
    let reply = send(&h, navigate(&url, None, &[])).await;
    assert_eq!(reply.location.as_deref(), Some("/login/email/wait"));
    assert_eq!(pending_logins(&h).await.len(), 1);
}

#[tokio::test]
async fn an_embedded_or_prefetched_authorize_sends_nothing() {
    let h = with_signup().await;
    let client = register_site(&h).await;
    let url = site_authorize(&client, &[("login_hint", "visitor@example.org")]);
    for headers in [
        &[("sec-fetch-dest", "iframe")][..],
        &[("sec-fetch-dest", "image")][..],
        &[("sec-fetch-dest", "document"), ("sec-purpose", "prefetch")][..],
        &[
            ("sec-fetch-dest", "document"),
            ("sec-purpose", "prefetch;prerender"),
        ][..],
        &[("purpose", "prefetch")][..],
    ] {
        assert_today(&send(&h, navigate(&url, None, headers)).await);
    }
    assert!(pending_logins(&h).await.is_empty());
    assert_no_mail(&h).await;
}

#[tokio::test]
async fn the_locale_comes_from_ui_locales_then_accept_language() {
    let h = harness().await;
    let client = register_site(&h).await;
    let asked = site_authorize(
        &client,
        &[("login_hint", "a@example.org"), ("ui_locales", "nl en")],
    );
    send(&h, navigate(&asked, None, NAVIGATION)).await;
    let browser = site_authorize(&client, &[("login_hint", "b@example.org")]);
    send(
        &h,
        navigate(
            &browser,
            None,
            &[
                ("sec-fetch-dest", "document"),
                ("accept-language", "nl-NL,nl;q=0.9"),
            ],
        ),
    )
    .await;
    let locales: Vec<String> = pending_logins(&h).await.into_iter().map(|r| r.3).collect();
    assert_eq!(locales, ["nl", "nl"]);
}

#[tokio::test]
async fn the_hinted_accounts_own_session_goes_straight_to_consent() {
    let h = harness().await;
    let client = register_site(&h).await;
    let alice = known(&h, "alice", "alice@example.org").await;
    let cookie = signed_in(&h, &alice).await;
    let url = site_authorize(&client, &[("login_hint", "Alice@Example.org")]);
    let reply = send(&h, navigate(&url, Some(&cookie), NAVIGATION)).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert!(
        reply.body.contains(r#"name="request""#),
        "the consent screen"
    );
    assert!(pending_logins(&h).await.is_empty());
    assert_no_mail(&h).await;
}

#[tokio::test]
async fn any_other_session_takes_the_email_step() {
    let h = harness().await;
    let client = register_site(&h).await;
    // The address on an account, but never proven: the session is not proof.
    let unproven = db::create_user(
        &h.db.pool,
        "bob",
        Some("bob@example.org"),
        "correct-horse-battery-staple",
        "member",
    )
    .await
    .unwrap();
    // Another account altogether.
    let carol = known(&h, "carol", "carol@example.org").await;
    for (session_of, hint) in [(&unproven, "bob@example.org"), (&carol, "dave@example.org")] {
        let cookie = signed_in(&h, session_of).await;
        let url = site_authorize(&client, &[("login_hint", hint)]);
        let reply = send(&h, navigate(&url, Some(&cookie), NAVIGATION)).await;
        assert_eq!(
            reply.location.as_deref(),
            Some("/login/email/wait"),
            "{hint}: {} {}",
            reply.status,
            reply.body
        );
    }
    assert_eq!(pending_logins(&h).await.len(), 2);
}

#[tokio::test]
async fn prompt_login_takes_the_email_step_even_for_the_right_session() {
    let h = harness().await;
    let client = register_site(&h).await;
    let alice = known(&h, "alice", "alice@example.org").await;
    let cookie = signed_in(&h, &alice).await;
    let url = site_authorize(
        &client,
        &[("login_hint", "alice@example.org"), ("prompt", "login")],
    );
    let reply = send(&h, navigate(&url, Some(&cookie), NAVIGATION)).await;
    assert_eq!(reply.location.as_deref(), Some("/login/email/wait"));
    // Coming back must not ask again, or the visitor loops.
    let (_, _, return_to, _) = &pending_logins(&h).await[0];
    assert!(!return_to.contains("prompt="), "{return_to}");
}

#[tokio::test]
async fn prompt_none_needs_the_hinted_accounts_own_session() {
    let h = with_signup().await;
    let client = register_site(&h).await;
    let alice = known(&h, "alice", "alice@example.org").await;
    let carol = known(&h, "carol", "carol@example.org").await;
    let url = site_authorize(
        &client,
        &[("login_hint", "alice@example.org"), ("prompt", "none")],
    );

    let nobody = send(&h, navigate(&url, None, NAVIGATION)).await;
    assert_eq!(
        redirect_param(&nobody, "error").as_deref(),
        Some("login_required")
    );
    let carols = signed_in(&h, &carol).await;
    let wrong = send(&h, navigate(&url, Some(&carols), NAVIGATION)).await;
    assert_eq!(
        redirect_param(&wrong, "error").as_deref(),
        Some("login_required")
    );
    // The right session gets past the hint; with no remembered consent, the
    // answer is the consent error, not the login one.
    let alices = signed_in(&h, &alice).await;
    let right = send(&h, navigate(&url, Some(&alices), NAVIGATION)).await;
    assert_eq!(
        redirect_param(&right, "error").as_deref(),
        Some("consent_required")
    );

    assert!(
        pending_logins(&h).await.is_empty(),
        "prompt=none never mails"
    );
    assert_no_mail(&h).await;
}

#[tokio::test]
async fn a_hint_that_is_not_an_email_is_ignored() {
    let h = harness().await;
    let client = register_site(&h).await;
    for hint in [
        "alice",
        "https://alice.example/profile#me",
        "alice@localhost",
    ] {
        let url = site_authorize(&client, &[("login_hint", hint)]);
        assert_today(&send(&h, navigate(&url, None, NAVIGATION)).await);
    }
    assert!(pending_logins(&h).await.is_empty());
}

#[tokio::test]
async fn with_email_login_off_a_hint_changes_nothing() {
    let h = email_login_off().await;
    let client = register_site(&h).await;
    let url = site_authorize(&client, &[("login_hint", "visitor@example.org")]);
    assert_today(&send(&h, navigate(&url, None, NAVIGATION)).await);
    assert!(pending_logins(&h).await.is_empty());
}

#[tokio::test]
async fn the_typed_code_brings_the_visitor_back_to_the_request_they_started() {
    let h = with_signup().await;
    let client = register_site(&h).await;
    let url = site_authorize(&client, &[("login_hint", "visitor@example.org")]);
    let started = send(&h, navigate(&url, None, NAVIGATION)).await;
    let waiting = started
        .cookie(EMAIL_LOGIN_COOKIE)
        .expect("the waiting browser's cookie");
    let m = mail(&h, 1).await;

    let finished = send(
        &h,
        post_form(
            "/login/email/code",
            &format!("code={}", code(&m[0])),
            Some(&waiting),
        ),
    )
    .await;
    assert_eq!(finished.status, StatusCode::SEE_OTHER, "{}", finished.body);
    let back = finished.location.clone().unwrap();
    assert_eq!(back, pending_logins(&h).await[0].2, "return_to, exactly");

    let session = finished.cookie(SESSION_COOKIE).expect("a session");
    let consent = send(&h, navigate(&back, Some(&session), NAVIGATION)).await;
    assert_eq!(consent.status, StatusCode::OK, "{}", consent.body);
    assert!(
        consent.body.contains(r#"name="request""#),
        "the consent screen"
    );
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p brolly-server --test email_login > /tmp/t73.log 2>&1; grep -E "^test |FAILED|panicked" /tmp/t73.log | head -40`
Expected: of the eleven new tests, seven fail and four already pass.
- **Fail** — an email hint still takes today's path:
  `an_email_hint_on_a_navigation_starts_an_email_login`,
  `a_request_without_fetch_metadata_still_starts_one` and
  `prompt_login_takes_the_email_step_even_for_the_right_session` land on
  `/login?next=`; `the_locale_comes_from_ui_locales_then_accept_language`
  finds no rows; `any_other_session_takes_the_email_step` gets the consent
  screen; `prompt_none_needs_the_hinted_accounts_own_session` gets
  `consent_required` for Carol's session; and
  `the_typed_code_brings_the_visitor_back_to_the_request_they_started` finds no
  waiting cookie.
- **Pass already** — they pin today's behaviour, which must survive:
  `an_embedded_or_prefetched_authorize_sends_nothing`,
  `the_hinted_accounts_own_session_goes_straight_to_consent`,
  `a_hint_that_is_not_an_email_is_ignored`,
  `with_email_login_off_a_hint_changes_nothing`.

Every test that was there before this task still passes.

- [ ] **Step 3: Wire the trigger into `authorize`**

In `server/src/solid_oidc.rs`:

Imports — add:

```rust
use axum::Extension;

use crate::email_login::{self, locale::Locale};
use crate::ratelimit::ClientKey;
```

Signature — `authorize` gains the caller's address, which `begin` keys the
send gates on (the `client_address` layer is app-wide, so it is always there):

```rust
pub async fn authorize(
    State(state): State<AppState>,
    Extension(ClientKey(client)): Extension<ClientKey>,
    headers: HeaderMap,
    Query(params): Query<AuthorizeParams>,
) -> Response {
```

Replace the line

```rust
    let session = session_user(&state, &headers).await;
```

with:

```rust
    // An email `login_hint` (email-login spec, H1): read only when email login
    // is on, and only when it is an address — any other hint is ignored, as
    // it always was. With one, a session answers the request only if it is
    // that address's account with the address proven; any other session is
    // treated as none, so `prompt=none` answers `login_required` and an
    // interactive request takes the email step.
    let email_config = state.email_login.clone();
    let hinted = email_config
        .as_ref()
        .and(params.login_hint.as_deref())
        .and_then(email_login::parse_email);
    let session = session_user(&state, &headers)
        .await
        .filter(|user| match hinted.as_deref() {
            Some(email) => user.email_verified && user.email.as_deref() == Some(email),
            None => true,
        });
```

Then, in the interactive branch, replace

```rust
    let user = match session {
        Some(user) if !fresh_login => user,
        _ => {
            // Send them to log in, and back to this exact request afterwards.
```

with

```rust
    let user = match session {
        Some(user) if !fresh_login => user,
        _ => {
            // The email step (H1): only from a top-level navigation, so a
            // page cannot make its visitors' browsers send mail by loading
            // this URL in a frame or an image, or by prefetching it. Anything
            // else falls through to today's login page. `begin` is the one
            // start path, the same as `/login`'s email form.
            if let (Some(config), Some(email)) = (email_config, hinted)
                && email_login::is_top_level_navigation(&headers)
            {
                let locale = Locale::negotiate(
                    params.ui_locales.as_deref(),
                    headers
                        .get(header::ACCEPT_LANGUAGE)
                        .and_then(|v| v.to_str().ok()),
                );
                return email_login::begin(
                    &state,
                    config,
                    email,
                    authorize_target(&params),
                    Some(redirect_uri.to_string()),
                    locale,
                    &client,
                )
                .await;
            }
            // Send them to log in, and back to this exact request afterwards.
```

(`email_login::begin` is chunk 3's `pub(crate) use flow::begin;`. If chunk 6
changed its parameter list, match it — the arguments above are chunk 3's:
`(&AppState, Arc<EmailLogin>, email: String, return_to: String,
site: Option<String>, Locale, client: &str)`. The rest of the arm — the
`/login?next=` redirect — is unchanged. The silent branch needs no edit: it
already answers `login_required` when `session` is `None`, and the filter above
made a mismatched session `None`.)

Update the comment above the interactive branch — "`prompt=login` forces the
login page even with a session" — to add: "With an email hint, the email step
stands in for the login page (email-login spec, H1)."

In `server/src/email_login/mod.rs`, `authorize` is now the caller chunk 3's
re-export was waiting for. Delete the two comment lines and the attribute
above it, leaving:

```rust
pub(crate) use flow::begin;
```

- [ ] **Step 4: Run the tests to see them pass**

Run: `cargo test -p brolly-server --test email_login > /tmp/t73.log 2>&1 && tail -3 /tmp/t73.log`
Expected: `test result: ok.`

Then the suites `authorize` already had, which must not move:

Run: `cargo test -p brolly-server --test solid_oidc_flow --test solid_token_access > /tmp/t73b.log 2>&1 && grep "test result" /tmp/t73b.log`
Expected: two `test result: ok.` lines.

### Task 7.4: "Log in with email" on `/login` (H2)

**Files:**
- Modify: `server/src/auth.rs` (`AuthPage`, `login_page`, its two callers, `register_page`, both arms of `reset_page`)
- Modify: `server/templates/auth.html`
- Modify: `server/tests/ui_invariants.rs` (pin the dynamic action)
- Test: `server/tests/email_login.rs` (append)

`POST /login/email` and its `next` handling are chunk 3's (`flow::start_from_login`:
form field `email`, query `next` through `safe_next`, default `/account`;
chunk 3c's `next_stays_on_this_host_and_a_non_email_is_refused` tests it).
This task only renders the form that posts there.

- [ ] **Step 1: Write the failing tests**

Append to `server/tests/email_login.rs`:

```rust
// --- "Log in with email" on /login (spec H2) -------------------------------------

#[tokio::test]
async fn the_login_page_offers_email_beside_the_password() {
    let h = harness().await;
    let page = send(&h, get("/login?next=%2Faccount%2Fapps", None)).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(
        page.body
            .contains(r#"<form method="post" action="/login/email?next=%2Faccount%2Fapps""#),
        "the email form carries next: {}",
        page.body
    );
    assert!(page.body.contains(r#"name="email""#));
    assert!(page.body.contains("Log in with email"));
    // The password form is still there.
    assert!(page.body.contains(r#"name="password""#));
    // A failed password login re-renders the page with both forms.
    let failed = send(
        &h,
        post_form(
            "/login",
            "username=nobody&password=wrong-password-123",
            None,
        ),
    )
    .await;
    assert_eq!(failed.status, StatusCode::UNAUTHORIZED);
    assert!(failed.body.contains(r#"action="/login/email""#));
}

#[tokio::test]
async fn the_login_page_offers_no_email_when_email_login_is_off() {
    let h = email_login_off().await;
    let page = send(&h, get("/login", None)).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(!page.body.contains("/login/email"));
    assert!(!page.body.contains("Log in with email"));
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p brolly-server --test email_login the_login_page > /tmp/t74.log 2>&1; grep -E "^test |panicked" /tmp/t74.log`
Expected: `the_login_page_offers_email_beside_the_password` fails (no email form).

- [ ] **Step 3: Render the form**

In `server/src/auth.rs`:

Add the field to `AuthPage`, after `alternate`:

```rust
    /// The "Log in with email" form's action, `/login/email` carrying the
    /// page's `next` (email-login spec, H2). `None` on every page but the
    /// login page, and on the login page when email login is off.
    email_action: Option<String>,
```

Add a helper beside `login_action`:

```rust
/// The email form's action (email-login spec, H2), or `None` when email login
/// is off. Carries `next` through `safe_next`, as the password form does.
fn email_login_action(state: &AppState, next: Option<&str>) -> Option<String> {
    state.email_login.as_ref()?;
    Some(match safe_next(next) {
        Some(next) => {
            let query: String = form_urlencoded::Serializer::new(String::new())
                .append_pair("next", next)
                .finish();
            format!("/login/email?{query}")
        }
        None => "/login/email".to_string(),
    })
}
```

`login_page` takes the email action and puts it on the page:

```rust
fn login_page<'a>(
    state: &'a AppState,
    error: Option<&'a str>,
    username: &str,
    action: &'a str,
    email_action: Option<String>,
) -> AuthPage<'a> {
```

and in its `AuthPage { … }` literal add `email_action,`.

Its two callers pass it:
- `login_form`: `render(&login_page(&state, None, "", &action, email_login_action(&state, query.next.as_deref())))`
- `login_submit` (the `BadCredentials` arm): add the argument
  `email_login_action(&state, query.next.as_deref()),` after `&action,`.

`grep -n "AuthPage {" server/src/auth.rs` lists four literals: `login_page`'s
(line 153 at plan time, given `email_action` above), `register_page`'s (195)
and both arms of `reset_page` (1035, 1048). Those other three get
`email_action: None,`.

In `server/templates/auth.html`, directly after the main form's
`{% endif %}` (the one closing `{% if !fields.is_empty() %}`) and before the
`alternate` paragraph:

```html
      {% if let Some(email_action) = email_action %}
      <form method="post" action="{{ email_action }}" class="stack-form">
        <div class="field">
          <label for="login-email">Or get a login link by email</label>
          <input type="email" id="login-email" name="email" required autocomplete="email">
        </div>
        <button type="submit" class="button">Log in with email</button>
      </form>
      {% endif %}
```

No new heading (the page keeps its one `h1`), no new class (`stack-form` and
`button` already exist), and the control is labelled. The page itself stays
English, like the rest of brolly outside the email login's own pages (spec
Non-goals).

In `server/tests/ui_invariants.rs`, `every_form_post_is_same_origin_checked`,
add `"/login/email"` to the `for dynamic in [ … ]` list — the action is
templated, so the template scan skips it, and the pin is what keeps chunk 3's
exact `"/login/email"` entry in `SAME_ORIGIN_FORMS`.

- [ ] **Step 4: Run the tests to see them pass**

Run: `cargo test -p brolly-server --test email_login --test ui_invariants --test auth_flow > /tmp/t74.log 2>&1 && grep "test result" /tmp/t74.log`
Expected: three `test result: ok.` lines.

### Task 7.5: Lint, commit, push

- [ ] **Step 1: The whole suite**

Run: `export DOCKER_HOST=unix://$HOME/.orbstack/run/docker.sock; cargo test --workspace --no-fail-fast > /tmp/c7.log 2>&1; grep -E "test result|FAILED|panicked" /tmp/c7.log | grep -v "ok\." | head`
Expected: nothing but known flakes (`PoolTimedOut`, the blob-quota test); rerun any single failing test before believing it.

- [ ] **Step 2: Lints**

Run: `cargo fmt --all && cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings > /tmp/c7c.log 2>&1 && ./tools/check-doc-paths.sh && echo LINT-OK`
Expected: `LINT-OK`.

- [ ] **Step 3: Commit and push**

```bash
git add server/src/solid_oidc.rs server/src/email_login/mod.rs server/src/auth.rs \
        server/templates/auth.html server/tests/ui_invariants.rs server/tests/email_login.rs
git status --short   # nothing else of yours staged; unrelated work stays unstaged
git commit -m "feat(email-login): login_hint on authorize, and an email form on /login

An email login_hint now replaces the login page with the email step when
email login is on: only on a top-level navigation (Sec-Fetch-Dest document,
no prefetch), only when the session is not already that address's proven
account, and with prompt=none answering login_required for any other
session. /login gets a second form beside the password one. Off
(BROLLY_SMTP_URL unset), every path is today's. Spec H1, H2.

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
git push
```

---

## Chunk 8: The contract, end to end, and docs

### Task 8.1: The contract test — solid-site-session's script, request for request

**Files:**
- Create: `server/tests/email_login_contract.rs`

Two runs of what solid-site-session does, in its order, with its bodies,
checking each answer the way the client checks it: one confirmed by the typed
code, one by the link from another browser with the number followed by the
waiting tab's finish (spec Testing, "The contract"). Both assert the same ID
token claims and the same pod ownership; the first also covers CORS, the
profile and refresh rotation. The client retries once on a `use_dpop_nonce`
answer (`src/oidc.js:114-119`, `src/tokens.js:83`); brolly's Solid endpoints
issue no nonces, so the test sends the client's first request only and
asserts it succeeds — a nonce-free DPoP proof is accepted. Every step cites
the client line it mirrors (`/Users/nk/Stucco/BV/apps/solid-site-session/src`).
Its own file and harness, so it reads as the client's script and nothing else.

- [ ] **Step 1: Write the test**

Create `server/tests/email_login_contract.rs`:

```rust
//! The contract solid-site-session holds an email login to (email-login spec,
//! "The contract"): discovery, dynamic registration, authorize with
//! `login_hint`, the email — confirmed once by the typed code, once by the
//! link from another browser with the number — the code exchange with DPoP,
//! the ID token, the profile, a pod read, refresh rotation, and CORS from the
//! site's origin. Each step names the client line it mirrors in
//! `solid-site-session/src`; when the client changes, this changes with it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use brolly_identity::db;
use brolly_identity::extract::{EMAIL_LOGIN_COOKIE, SESSION_COOKIE};
use brolly_server::email_login::EmailLogin;
use brolly_server::mailer::Outbox;
use brolly_server::{AppState, app};
use http_body_util::BodyExt;
use p256::ecdsa::SigningKey;
use p256::ecdsa::signature::Signer;
use sha2::{Digest, Sha256};
use tower::ServiceExt;

const BASE: &str = "brolly.test";
const SITE: &str = "https://site.example";
const SITE_ROOT: &str = "https://site.example/";
const REDIRECT: &str = "https://site.example/index.html";
const SCOPE: &str = "openid webid offline_access"; // src/oidc.js:9

struct Harness {
    _db: brolly_test_support::TestDb,
    _dir: tempfile::TempDir,
    router: axum::Router,
    outbox: Outbox,
}

async fn harness() -> Harness {
    let db = brolly_test_support::postgres().await;
    db::MIGRATOR.run(&db.pool).await.expect("migrations");
    let dir = tempfile::tempdir().expect("tempdir");
    let (email_login, outbox) = EmailLogin::capture(true);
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
        stores: std::sync::Arc::new(
            brolly_store::StoreManager::open(dir.path(), 4, 60).expect("stores"),
        ),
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
        email_login: Some(std::sync::Arc::new(email_login)),
        commits: tokio::sync::broadcast::channel(64).0,
        plc_client: None,
        appview: None,
        clients: std::sync::Arc::new(brolly_server::client_metadata::StaticClients::default()),
        client_jwks: std::sync::Arc::new(brolly_server::client_metadata::StaticDocuments::default()),
        solid_clients: std::sync::Arc::new(
            brolly_server::client_metadata::StaticClientDocuments::default(),
        ),
        issuer_discovery: std::sync::Arc::new(
            brolly_server::client_metadata::StaticDocuments::default(),
        ),
        issuer_jwks: std::sync::Arc::new(brolly_server::client_metadata::StaticDocuments::default()),
        webid_documents: std::sync::Arc::new(
            brolly_server::client_metadata::StaticDocuments::default(),
        ),
    };
    Harness {
        _db: db,
        _dir: dir,
        router: app(state, concat!(env!("CARGO_MANIFEST_DIR"), "/static")),
        outbox,
    }
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Reply {
    fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.body)
            .unwrap_or_else(|e| panic!("expected JSON, got {}: {e}", self.body))
    }
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|v| v.to_str().ok())
    }
    fn location(&self) -> &str {
        self.header("location").expect("a Location header")
    }
    fn redirect_params(&self) -> std::collections::HashMap<String, String> {
        let query = self
            .location()
            .split_once('?')
            .map(|(_, q)| q)
            .unwrap_or("");
        form_urlencoded::parse(query.as_bytes())
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect()
    }
    /// The `name=value` this response set for `name`.
    fn cookie(&self, name: &str) -> String {
        self.headers
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find(|c| c.starts_with(&format!("{name}=")) && !c.contains("Max-Age=0"))
            .unwrap_or_else(|| panic!("no {name} cookie"))
            .split(';')
            .next()
            .unwrap()
            .to_string()
    }
}

async fn send(h: &Harness, request: Request<Body>) -> Reply {
    let response = h.router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body = String::from_utf8_lossy(&bytes).to_string();
    Reply {
        status,
        headers,
        body,
    }
}

/// A request to `host`; `path` is the path and query.
fn on(host: &str, method: &str, path: &str) -> axum::http::request::Builder {
    Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, host)
}

fn form(pairs: &[(&str, &str)]) -> String {
    let mut s = form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        s.append_pair(k, v);
    }
    s.finish()
}

/// A form post on the apex, with or without a browser's cookie.
fn post(path: &str, body: String, cookie: Option<&str>) -> Request<Body> {
    let mut request =
        on(BASE, "POST", path).header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    request.body(Body::from(body)).unwrap()
}

/// A GET on the apex, with or without a browser's cookie.
fn fetch(path: &str, cookie: Option<&str>) -> Request<Body> {
    let mut request = on(BASE, "GET", path);
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    request.body(Body::empty()).unwrap()
}

// --- the client's crypto (src/dpop.js) ----------------------------------------

/// A proof as `createProof` makes it (src/dpop.js:27-35): `jwk` without `alg`
/// (src/dpop.js:12-15), `htu` without query, `ath` only for resources. No
/// `nonce`: the client adds one only when a server names one, and brolly's
/// Solid endpoints name none.
fn proof(key: &SigningKey, htm: &str, htu: &str, access_token: Option<&str>) -> String {
    let sec1 = key.verifying_key().to_sec1_bytes();
    let header = serde_json::json!({
        "typ": "dpop+jwt",
        "alg": "ES256",
        "jwk": {
            "kty": "EC",
            "crv": "P-256",
            "x": B64.encode(&sec1[1..33]),
            "y": B64.encode(&sec1[33..65]),
        },
    });
    let mut payload = serde_json::json!({
        "htm": htm,
        "htu": htu.split('?').next().unwrap(),
        "jti": uuid::Uuid::new_v4().to_string(),
        "iat": time::OffsetDateTime::now_utc().unix_timestamp(),
    });
    if let Some(token) = access_token {
        payload["ath"] = B64.encode(Sha256::digest(token.as_bytes())).into();
    }
    let input = format!(
        "{}.{}",
        B64.encode(serde_json::to_vec(&header).unwrap()),
        B64.encode(serde_json::to_vec(&payload).unwrap())
    );
    let signature: p256::ecdsa::Signature = key.sign(input.as_bytes());
    format!("{input}.{}", B64.encode(signature.to_bytes()))
}

/// `postToken` (src/oidc.js:93-131), first request only. The client retries
/// once on `400 use_dpop_nonce` (src/oidc.js:114-119); brolly's token endpoint
/// issues no nonces, so the first request, with no nonce, must succeed — and
/// every caller asserts that it did.
async fn post_token(
    h: &Harness,
    token_endpoint: &str,
    key: &SigningKey,
    params: &[(&str, &str)],
) -> Reply {
    let path = token_endpoint
        .strip_prefix(&format!("https://{BASE}"))
        .unwrap();
    let request = on(BASE, "POST", path)
        .header(header::ORIGIN, SITE)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header("dpop", proof(key, "POST", token_endpoint, None))
        .body(Body::from(form(params)))
        .unwrap();
    send(h, request).await
}

/// `dpopFetch` (src/tokens.js:71-90), first request only: the client retries
/// once on a `401` naming `use_dpop_nonce` (src/tokens.js:83), and brolly's pod
/// names none, so the first request must be the answer.
async fn dpop_get(h: &Harness, host: &str, path: &str, access: &str, key: &SigningKey) -> Reply {
    let url = format!("https://{host}{path}");
    let request = on(host, "GET", path)
        .header(header::ORIGIN, SITE)
        .header(header::AUTHORIZATION, format!("DPoP {access}"))
        .header("dpop", proof(key, "GET", &url, Some(access)))
        .body(Body::empty())
        .unwrap();
    send(h, request).await
}

fn claims(jwt: &str) -> serde_json::Value {
    let payload = jwt.split('.').nth(1).expect("a JWT");
    serde_json::from_slice(&B64.decode(payload).expect("base64url")).expect("JSON claims")
}

fn lower_list(value: Option<&str>) -> Vec<String> {
    value
        .unwrap_or("")
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

// --- the client's steps -------------------------------------------------------

/// What discovery said, as the client keeps it.
struct Provider {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    registration_endpoint: String,
}

fn path_of(url: &str) -> String {
    url.strip_prefix(&format!("https://{BASE}"))
        .unwrap()
        .to_string()
}

/// Discovery (src/oidc.js:35-50): the four endpoints, `issuer` naming the
/// issuer asked, and `iss` on the callback promised.
async fn discover(h: &Harness) -> Provider {
    let config = send(h, fetch("/.well-known/openid-configuration", None))
        .await
        .json();
    for key in [
        "issuer",
        "authorization_endpoint",
        "token_endpoint",
        "registration_endpoint",
    ] {
        assert!(config[key].is_string(), "discovery has no {key}");
    }
    assert_eq!(
        config["authorization_response_iss_parameter_supported"],
        true
    );
    let field = |key: &str| config[key].as_str().unwrap().to_string();
    let provider = Provider {
        issuer: field("issuer"),
        authorization_endpoint: field("authorization_endpoint"),
        token_endpoint: field("token_endpoint"),
        registration_endpoint: field("registration_endpoint"),
    };
    assert_eq!(
        provider.issuer.trim_end_matches('/'),
        format!("https://{BASE}")
    );
    provider
}

/// How the visitor proves the address.
enum Confirm {
    /// The code from the email, typed into the waiting tab.
    TypedCode,
    /// The link opened in another browser (no cookie), the waiting tab's
    /// number typed there, then the waiting tab's own finish.
    LinkElsewhere,
}

/// A finished login: the client's id, its DPoP key, and the token response.
struct Login {
    client_id: String,
    key: SigningKey,
    tokens: serde_json::Value,
}

/// Registration through the code exchange, as the client does it.
async fn log_in(h: &Harness, provider: &Provider, email: &str, how: Confirm) -> Login {
    // Registration (src/oidc.js:52-74), with exactly its body.
    let registration = serde_json::json!({
        "client_name": SITE_ROOT,
        "redirect_uris": [REDIRECT],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
        "scope": SCOPE,
        "application_type": "web",
    });
    let request = on(BASE, "POST", &path_of(&provider.registration_endpoint))
        .header(header::ORIGIN, SITE)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(registration.to_string()))
        .unwrap();
    let registered = send(h, request).await;
    assert_eq!(
        registered.status,
        StatusCode::CREATED,
        "{}",
        registered.body
    );
    let client_id = registered.json()["client_id"].as_str().unwrap().to_string();

    // Authorize (src/oidc.js:76-85), a top-level navigation from the site.
    let verifier = "a-high-entropy-cryptographic-random-string-of-length-64ish";
    let challenge = B64.encode(Sha256::digest(verifier.as_bytes()));
    let mut authorize = url::Url::parse(&provider.authorization_endpoint).unwrap();
    for (k, v) in [
        ("response_type", "code"),
        ("client_id", client_id.as_str()),
        ("redirect_uri", REDIRECT),
        ("scope", SCOPE),
        ("code_challenge", challenge.as_str()),
        ("code_challenge_method", "S256"),
        ("state", "site-state"),
        ("nonce", "site-nonce"),
        ("prompt", "consent"),
        ("login_hint", email),
    ] {
        authorize.query_pairs_mut().append_pair(k, v);
    }
    let authorize_path = format!("{}?{}", authorize.path(), authorize.query().unwrap());
    let navigation = on(BASE, "GET", &authorize_path)
        .header("sec-fetch-dest", "document")
        .header("sec-fetch-mode", "navigate")
        .body(Body::empty())
        .unwrap();
    let started = send(h, navigation).await;
    assert_eq!(started.status, StatusCode::SEE_OTHER, "{}", started.body);
    assert_eq!(started.location(), "/login/email/wait");
    let waiting = started.cookie(EMAIL_LOGIN_COOKIE);

    // The email.
    let mail = h.outbox.wait_for(1).await;
    assert_eq!(mail.len(), 1, "one email");
    assert_eq!(mail[0].to, email);
    assert!(mail[0].text.contains(REDIRECT), "the email names the site");

    // The confirmation, and the waiting tab's way back to the authorize request.
    let finished = match how {
        Confirm::TypedCode => {
            let code = mail[0].subject.rsplit(' ').next().unwrap().to_string();
            assert!(
                code.len() == 6 && code.chars().all(|c| c.is_ascii_digit()),
                "{code}"
            );
            let body = form(&[("code", code.as_str())]);
            send(h, post("/login/email/code", body, Some(&waiting))).await
        }
        Confirm::LinkElsewhere => {
            let token = mail[0].text.split("?t=").nth(1).unwrap();
            let token = token.split_whitespace().next().unwrap().to_string();
            // The number the waiting tab shows.
            let page = send(h, fetch("/login/email/wait", Some(&waiting))).await;
            let shown = page.body.split("class=\"match-number\">").nth(1).unwrap();
            let number = shown[..3].to_string();
            // Another browser: no cookie, so the link page asks for it.
            let opened = send(h, fetch(&format!("/login/email/link?t={token}"), None)).await;
            assert_eq!(opened.status, StatusCode::OK, "{}", opened.body);
            assert!(
                opened.body.contains(r#"name="number""#),
                "the link page asks"
            );
            let body = form(&[("t", token.as_str()), ("number", number.as_str())]);
            let confirmed = send(h, post("/login/email/link", body, None)).await;
            assert_eq!(confirmed.status, StatusCode::OK, "{}", confirmed.body);
            assert!(
                confirmed
                    .body
                    .contains("Go back to the tab where you started.")
            );
            // The waiting tab's poll sees it, and submits the finish form.
            let status = send(h, fetch("/login/email/status", Some(&waiting))).await;
            assert_eq!(status.json()["state"], "confirmed");
            send(
                h,
                post("/login/email/finish", String::new(), Some(&waiting)),
            )
            .await
        }
    };
    assert_eq!(finished.status, StatusCode::SEE_OTHER, "{}", finished.body);
    // Back to the request the site sent, as `authorize_target` rebuilds it:
    // the hint kept, `prompt` dropped so the visitor isn't asked again.
    let back = finished.location().to_string();
    assert!(back.starts_with("/oauth/solid/authorize?"), "{back}");
    assert!(
        back.contains("state=site-state") && back.contains("login_hint="),
        "{back}"
    );
    assert!(!back.contains("prompt="), "{back}");
    let session = finished.cookie(SESSION_COOKIE);

    // Consent, then the callback with code, state and iss (RFC 9207; required
    // because discovery promised it — src/session.js).
    let consent = send(h, fetch(&back, Some(&session))).await;
    assert_eq!(consent.status, StatusCode::OK, "{}", consent.body);
    assert!(consent.body.contains(SITE_ROOT), "consent names the site");
    let marker = r#"name="request" value=""#;
    let start = consent.body.find(marker).expect("a consent request token") + marker.len();
    let request_token = consent.body[start..].split('"').next().unwrap().to_string();
    let body = form(&[("request", request_token.as_str()), ("decision", "allow")]);
    let decided = send(h, post("/oauth/solid/authorize", body, Some(&session))).await;
    assert_eq!(decided.status, StatusCode::SEE_OTHER, "{}", decided.body);
    assert!(
        decided.location().starts_with(REDIRECT),
        "{}",
        decided.location()
    );
    let callback = decided.redirect_params();
    assert_eq!(
        callback.get("state").map(String::as_str),
        Some("site-state")
    );
    assert_eq!(
        callback.get("iss"),
        Some(&provider.issuer),
        "iss on the callback"
    );

    // The code exchange (src/oidc.js:133-134), read the way the client reads
    // it (src/oidc.js:120-130). The first request carries no nonce and must
    // succeed: brolly's Solid endpoints issue none.
    let key = SigningKey::from_slice(&[9u8; 32]).unwrap();
    let exchanged = post_token(
        h,
        &provider.token_endpoint,
        &key,
        &[
            ("grant_type", "authorization_code"),
            ("code", callback["code"].as_str()),
            ("code_verifier", verifier),
            ("client_id", client_id.as_str()),
            ("redirect_uri", REDIRECT),
        ],
    )
    .await;
    assert_eq!(exchanged.status, StatusCode::OK, "{}", exchanged.body);
    // CORS on the actual answer: the site's script may read it, and the two
    // headers the client reads are exposed.
    assert_eq!(exchanged.header("access-control-allow-origin"), Some(SITE));
    let exposed = lower_list(exchanged.header("access-control-expose-headers"));
    for name in ["dpop-nonce", "www-authenticate"] {
        assert!(
            exposed.contains(&name.to_string()),
            "{name} not exposed: {exposed:?}"
        );
    }
    let tokens = exchanged.json();
    assert!(
        tokens["token_type"]
            .as_str()
            .unwrap()
            .eq_ignore_ascii_case("dpop")
    );
    assert!(
        tokens["access_token"]
            .as_str()
            .is_some_and(|t| !t.is_empty())
    );
    assert!(
        tokens["refresh_token"].is_string(),
        "offline_access → a refresh token"
    );
    assert!(tokens["expires_in"].as_u64().is_some_and(|s| s > 0));
    Login {
        client_id,
        key,
        tokens,
    }
}

/// The ID token, checked as `webIdFromIdToken` checks it (src/oidc.js:150-165).
fn assert_id_token(login: &Login, provider: &Provider, webid: &str) {
    let id = claims(login.tokens["id_token"].as_str().expect("an id_token"));
    assert_eq!(
        id["iss"].as_str(),
        Some(provider.issuer.as_str()),
        "iss is discovery's issuer"
    );
    let aud: Vec<&str> = match &id["aud"] {
        serde_json::Value::Array(a) => a.iter().filter_map(|v| v.as_str()).collect(),
        other => other.as_str().into_iter().collect(),
    };
    assert!(aud.contains(&login.client_id.as_str()), "aud {aud:?}");
    assert_eq!(id["nonce"], "site-nonce");
    let claimed = id["webid"].as_str().expect("a webid claim");
    assert!(
        url::Url::parse(claimed).is_ok_and(|u| u.scheme() == "https"),
        "{claimed}"
    );
    assert_eq!(claimed, webid, "the username is the local part");
}

/// The owner reads the new pod with the token; nobody else reads it at all.
async fn assert_pod_is_theirs(h: &Harness, login: &Login, host: &str) {
    let anonymous = send(h, on(host, "GET", "/~/").body(Body::empty()).unwrap()).await;
    assert_eq!(
        anonymous.status,
        StatusCode::UNAUTHORIZED,
        "nothing in a new pod is public"
    );
    let access = login.tokens["access_token"].as_str().unwrap();
    let owner = dpop_get(h, host, "/~/", access, &login.key).await;
    assert_eq!(owner.status, StatusCode::OK, "{}", owner.body);
}

#[tokio::test]
async fn solid_site_session_logs_in_with_the_typed_code_and_keeps_its_session() {
    let h = harness().await;
    let provider = discover(&h).await;
    let pod_host = format!("visitor.{BASE}");

    // CORS from the site's origin: the preflights its fetches cause. `dpop`
    // and `authorization` are not safelisted, so they must be allowed.
    for (host, path, method, asked) in [
        (
            BASE,
            path_of(&provider.registration_endpoint),
            "POST",
            "content-type",
        ),
        (
            BASE,
            path_of(&provider.token_endpoint),
            "POST",
            "content-type,dpop",
        ),
        (
            pod_host.as_str(),
            "/~/".to_string(),
            "GET",
            "authorization,dpop",
        ),
    ] {
        let request = on(host, "OPTIONS", &path)
            .header(header::ORIGIN, SITE)
            .header(header::ACCESS_CONTROL_REQUEST_METHOD, method)
            .header(header::ACCESS_CONTROL_REQUEST_HEADERS, asked)
            .body(Body::empty())
            .unwrap();
        let preflight = send(&h, request).await;
        assert!(
            preflight.status.is_success(),
            "preflight {host}{path}: {}",
            preflight.status
        );
        assert_eq!(preflight.header("access-control-allow-origin"), Some(SITE));
        let allowed = lower_list(preflight.header("access-control-allow-headers"));
        for name in asked.split(',') {
            assert!(
                allowed.contains(&name.to_string()),
                "{name} not allowed: {allowed:?}"
            );
        }
    }

    let login = log_in(&h, &provider, "visitor@example.org", Confirm::TypedCode).await;
    let webid = format!("https://{pod_host}/profile#me");
    assert_id_token(&login, &provider, &webid);

    // The WebID profile names this issuer and the pod (spec H4).
    let profile_request = on(&pod_host, "GET", "/profile")
        .header(header::ACCEPT, "text/turtle")
        .body(Body::empty())
        .unwrap();
    let profile = send(&h, profile_request).await;
    assert_eq!(profile.status, StatusCode::OK, "the profile is public");
    let quads: Vec<oxigraph::model::Quad> =
        oxigraph::io::RdfParser::from_format(oxigraph::io::RdfFormat::Turtle)
            .with_base_iri(&format!("https://{pod_host}/profile"))
            .unwrap()
            .for_slice(profile.body.as_bytes())
            .collect::<Result<_, _>>()
            .unwrap();
    let says = |predicate: &str, object: &str| {
        quads.iter().any(|q| {
            q.subject.to_string() == format!("<{webid}>")
                && q.predicate.as_str() == predicate
                && q.object.to_string() == format!("<{object}>")
        })
    };
    let issuer = provider.issuer.trim_end_matches('/');
    assert!(
        says(brolly_domain::vocab::SOLID_OIDC_ISSUER, issuer),
        "solid:oidcIssuer"
    );
    let storage = format!("https://{pod_host}/~/");
    assert!(
        says(brolly_domain::vocab::SPACE_STORAGE, &storage),
        "pim:storage"
    );

    assert_pod_is_theirs(&h, &login, &pod_host).await;

    // Refresh rotation (src/tokens.js:25-65): a new refresh token every time,
    // and the spent one refused with exactly `invalid_grant` — the one answer
    // that logs the visitor out (src/oidc.js:89).
    let first_refresh = login.tokens["refresh_token"].as_str().unwrap().to_string();
    let refresh = |token: &str| {
        let params = [
            ("grant_type", "refresh_token"),
            ("refresh_token", token),
            ("client_id", login.client_id.as_str()),
        ];
        let body = form(&params);
        let path = path_of(&provider.token_endpoint);
        on(BASE, "POST", &path)
            .header(header::ORIGIN, SITE)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(
                "dpop",
                proof(&login.key, "POST", &provider.token_endpoint, None),
            )
            .body(Body::from(body))
            .unwrap()
    };
    let rotated = send(&h, refresh(&first_refresh)).await;
    assert_eq!(rotated.status, StatusCode::OK, "{}", rotated.body);
    let rotated = rotated.json();
    let second_refresh = rotated["refresh_token"]
        .as_str()
        .expect("a rotated refresh token");
    assert_ne!(second_refresh, first_refresh, "rotation");
    let refreshed = Login {
        client_id: login.client_id.clone(),
        key: login.key.clone(),
        tokens: rotated.clone(),
    };
    assert_pod_is_theirs(&h, &refreshed, &pod_host).await;

    let replayed = send(&h, refresh(&first_refresh)).await;
    assert_eq!(replayed.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        replayed.json()["error"],
        "invalid_grant",
        "reuse is invalid_grant, nothing else"
    );
}

#[tokio::test]
async fn solid_site_session_logs_in_with_the_link_from_another_browser() {
    let h = harness().await;
    let provider = discover(&h).await;
    let login = log_in(&h, &provider, "phone@example.org", Confirm::LinkElsewhere).await;
    let pod_host = format!("phone.{BASE}");
    assert_id_token(&login, &provider, &format!("https://{pod_host}/profile#me"));
    assert_pod_is_theirs(&h, &login, &pod_host).await;
}
```

`brolly_domain`, `oxigraph`, `p256`, `sha2`, `base64`, `uuid`, `url`, `time`,
`form_urlencoded` and `serde_json` are already dependencies or dev-dependencies
of `brolly-server`; nothing is added to `Cargo.toml`.

- [ ] **Step 2: Run it**

Run: `cargo test -p brolly-server --test email_login_contract > /tmp/t81.log 2>&1; tail -30 /tmp/t81.log`
Expected: `test result: ok. 2 passed` (the typed code, and the link from another browser). Chunks 1–7 built every piece; this is
the first test that walks them all as the client does, so a failure here is a
real contract break — read the assertion message, fix the server (never the
test's expectation of the client), and rerun. Two places to look first:
- the profile check fails only on the object form: print `profile.body` and
  check whether the issuer is serialised with a trailing slash; the
  assertion strips one from discovery's issuer, and the profile uses
  `https://{base_domain}` (`server/src/profile.rs`, `profile_document`);
- the anonymous pod read answers 404 rather than 401: then the storage root
  path differs from `/~/` (`identity/src/routing.rs`, `USER_STORAGE_ROOT`).

### Task 8.2: A local brolly for the browser tests

**Files:** none. Chunk 1 (Task 1.4) already runs Mailpit in `docker-compose.yml`
— SMTP on `mailpit:1025` inside the network, its UI and API published on
`http://localhost:8025` — and turns email login on for the `brolly` service
(`BROLLY_SMTP_URL=smtp://mailpit:1025`, `BROLLY_MAIL_FROM`,
`BROLLY_EMAIL_SIGNUP=1`). The browser suite runs against that stack as it is.

- [ ] **Step 1: Prove the path once by hand**

```bash
docker compose up -d --build
curl -s -o /dev/null -w "%{http_code} %{redirect_url}\n" \
  -X POST -d "email=hand-check@example.com" https://brolly.local/login/email
curl -s "http://localhost:8025/api/v1/search?query=to:%22hand-check@example.com%22" | head -c 400
```

Expected: `303 https://brolly.local/login/email/wait`, then a JSON object whose
`messages` has one entry with a `Subject` of the form
`Your login code for brolly.local: 123456` (chunk 3's `subject_prefix`, the
instance name, the code).

### Task 8.3: solid-site-session's email specs against a real brolly

**Files (in `/Users/nk/Stucco/BV/apps/solid-site-session`):**
- Modify: `playwright.config.js`
- Modify: `e2e/servers.js` (two exports)
- Create: `e2e/email-brolly.spec.js`
- Modify: `e2e/session.spec.js` (one line: skipped under `PROVIDER=brolly`)
- Modify: `README.md` (`## Develop`: how to run against brolly)

That repository has no remote and its own commit style (a plain summary
subject, the `Co-Authored-By` trailer, no conventional prefix). Run
`git status --short` there first: stage only these files, and if one of them
already carries unrelated edits, stage only your hunks with the patch method
in the house rules.

- [ ] **Step 1: The switch in the config**

`playwright.config.js`:

```js
// playwright.config.js
import { defineConfig, devices } from '@playwright/test'

// PROVIDER=brolly runs e2e/email-brolly.spec.js against a local brolly
// (https://brolly.local, OrbStack's certificates) instead of the fake
// provider; every other spec skips itself then.
const brolly = process.env.PROVIDER === 'brolly'

export default defineConfig({
  testDir: 'e2e',
  workers: 1, // the fake servers' state is shared; tests reset it in beforeEach
  fullyParallel: false,
  timeout: brolly ? 60_000 : 30_000,
  use: brolly ? { ignoreHTTPSErrors: true } : {},
  projects: [
    { name: 'chromium', use: { ...devices['Desktop Chrome'] } },
    { name: 'webkit', use: { ...devices['Desktop Safari'] } },
    { name: 'firefox', use: { ...devices['Desktop Firefox'] } },
  ],
})
```

- [ ] **Step 2: A provider and a mailbox in `e2e/servers.js`**

Add to the header comment's list:

```js
//   brollyProvider()  a real brolly as the provider (PROVIDER=brolly): only
//                 what the fixture site and the pod read off one — its
//                 issuer, and how its WebIDs look.
//   mailpit()     the inbox a local brolly sends to: the latest email to an
//                 address, with its link and code.
```

and append:

```js
export function brollyProvider(issuer = process.env.BROLLY_ISSUER ?? 'https://brolly.local') {
  const { host } = new URL(issuer)
  return {
    issuer,
    origin: issuer,
    users: new Map(),
    tokens: new Map(), // the fake pod checks tokens here; brolly's never are
    webId: (name) => `https://${name}.${host}/profile#me`,
    close: async () => {},
  }
}

// Mailpit's API (https://mailpit.axllent.org/docs/api-v1/): search is newest first.
export function mailpit(base = process.env.MAILPIT_URL ?? 'http://localhost:8025') {
  return {
    async latestTo(address, { timeout = 15_000 } = {}) {
      const deadline = Date.now() + timeout
      while (Date.now() < deadline) {
        const found = await (await fetch(`${base}/api/v1/search?query=${encodeURIComponent(`to:"${address}"`)}`)).json()
        if (found.messages?.length) {
          const message = await (await fetch(`${base}/api/v1/message/${found.messages[0].ID}`)).json()
          return {
            subject: message.Subject,
            link: /https:\/\/\S+\/login\/email\/link\?t=[A-Za-z0-9_-]+/.exec(message.Text)?.[0],
            code: /(\d{6})\s*$/.exec(message.Subject)?.[1],
          }
        }
        await new Promise((r) => setTimeout(r, 250))
      }
      throw new Error(`no email to ${address} within ${timeout} ms`)
    },
  }
}
```

- [ ] **Step 3: Skip the fake-provider suite under `PROVIDER=brolly`**

At the top of `e2e/session.spec.js`, after the imports:

```js
test.skip(process.env.PROVIDER === 'brolly', 'runs against the fake provider; PROVIDER=brolly runs email-brolly.spec.js')
```

- [ ] **Step 4: The specs**

Create `e2e/email-brolly.spec.js`:

```js
// e2e/email-brolly.spec.js — email login against a real brolly
// (PROVIDER=brolly; see the README). Each test types a fresh address, so each
// one creates an account and a pod on that brolly: run it against a local
// instance only. The site is the fixture site on the fake pod, at
// http://localhost:<port>/site/; brolly allows http://localhost redirects.
import { test, expect } from '@playwright/test'
import { brollyProvider, mailpit, startPod } from './servers.js'

test.skip(process.env.PROVIDER !== 'brolly', 'needs a local brolly and Mailpit: PROVIDER=brolly')

let idp, pod
const inbox = mailpit()
test.beforeAll(async () => {
  idp = brollyProvider()
  pod = await startPod({ idp })
})
test.afterAll(async () => {
  await pod?.close()
})

const SITE = () => `${pod.origin}/site/`
const login = (page) => page.locator('solid-login')
const freshAddress = () => `e2e-${Date.now()}-${Math.random().toString(36).slice(2, 6)}@example.com`
const webIdOf = (email) => idp.webId(email.split('@')[0])

// From the site's form to brolly's waiting page; returns the number it shows.
async function startAt(page, email) {
  await page.goto(`${SITE()}index.html`)
  await login(page).locator('input').fill(email)
  await login(page).getByRole('button', { name: 'Continue' }).click()
  await expect(page).toHaveURL(new RegExp(`^${idp.issuer}/login/email/wait`))
  return (await page.locator('.match-number').textContent()).trim()
}

// brolly's consent screen, then back on the site, logged in.
async function authoriseAndLand(page, email) {
  await page.getByRole('button', { name: 'Authorise' }).click()
  await expect(page).toHaveURL(`${SITE()}index.html`)
  await expect(login(page)).toContainText(webIdOf(email))
}

test.describe('email login against brolly', () => {
  test('the code, typed into the waiting tab', async ({ page }) => {
    const email = freshAddress()
    await startAt(page, email)
    const { code } = await inbox.latestTo(email)
    await page.locator('input[name="code"]').fill(code)
    await page.getByRole('button', { name: 'Log in', exact: true }).click()
    await authoriseAndLand(page, email)
  })

  test('the link, opened in another tab of the same browser', async ({ page, context }) => {
    const email = freshAddress()
    await startAt(page, email)
    const { link } = await inbox.latestTo(email)
    const tab = await context.newPage()
    await tab.goto(link)
    // The same browser: a plain Confirm, and the login finishes in this tab.
    await expect(tab.locator('input[name="number"]')).toHaveCount(0)
    await tab.getByRole('button', { name: 'Confirm', exact: true }).click()
    await authoriseAndLand(tab, email)
    // The link tab claimed and finished the row (chunk 3's
    // `confirm_and_claim`), so the waiting tab's next poll reads `finished`
    // and email-login.js writes `finished_body` into #status.
    await expect(page.locator('#status')).toHaveText('You can close this one.')
  })

  test('the link, confirmed in another browser with the number', async ({ page, browser }) => {
    const email = freshAddress()
    const number = await startAt(page, email)
    const { link } = await inbox.latestTo(email)
    const phone = await browser.newContext({ ignoreHTTPSErrors: true })
    const other = await phone.newPage()
    await other.goto(link)
    await other.locator('input[name="number"]').fill(number)
    await other.getByRole('button', { name: 'Confirm', exact: true }).click()
    await expect(other.locator('main')).toContainText('Go back to the tab where you started.')
    // The waiting tab notices on its next poll and carries on to consent.
    await authoriseAndLand(page, email)
    await phone.close()
  })
})
```

- [ ] **Step 5: Document how to run it**

At the end of `README.md`'s `## Develop` section, after its command list, add:

```markdown
### Against a real brolly

The email-login specs (`e2e/email-brolly.spec.js`) also run against a local
brolly, whose compose stack sends its email to Mailpit. In brolly-server:

    docker compose up -d --build

Then here:

    PROVIDER=brolly npm run test:e2e

`BROLLY_ISSUER` (default `https://brolly.local`) and `MAILPIT_URL` (default
`http://localhost:8025`) point elsewhere. Every run creates accounts on that
brolly, and its email rate limits are per address *and* per caller: one full
run (three specs, three browsers) is nine sends from your machine, inside the
per-address-of-caller burst of ten. Before a second run within a few minutes,
`docker compose restart brolly` resets the in-memory limits.
```

- [ ] **Step 6: Run it**

With the compose stack up (Task 8.2), reset brolly's in-memory rate limits
first — Task 8.2's hand check and any earlier run spent sends from this
machine's address:

```bash
cd /Users/nk/Stucco/Software/apps/brolly-server && docker compose restart brolly
```

Run: `cd /Users/nk/Stucco/BV/apps/solid-site-session && PROVIDER=brolly npm run test:e2e > /tmp/e2e-brolly.log 2>&1; tail -15 /tmp/e2e-brolly.log`
Expected: `9 passed` (three specs × three browsers) and every `session.spec.js`
test skipped.

Then the fake-provider suite, unchanged:

Run: `npm run test:e2e > /tmp/e2e-fake.log 2>&1; tail -5 /tmp/e2e-fake.log`
Expected: the same pass count as before this task, and 9 skipped (the three
brolly specs × three browsers).

In the same-browser spec the waiting tab must end on "You can close this
one." (the `finished` state): chunk 3 keeps the shared
`__Host-brolly_email_login` cookie after the link tab's finish precisely so
the waiting tab's poll reads `finished` (pinned by chunk 3's
`a_finish_while_another_holds_the_claim_starts_nothing`). If it shows "Go back
to the site and try again." instead, that is a brolly regression to fix in the
flow, not an assertion to loosen.

The selectors and copy are chunk 3's: `.match-number` and `#status` on the
waiting page (`server/templates/email_login/wait.html`), `name="code"` with the
"Log in" button, `name="number"` with the "Confirm" button on the link page,
and the `en` catalogue's `finished_body` and `done_body`. If a later chunk
changes one, change the spec here to match — the markup is brolly's to choose.

- [ ] **Step 7: Commit (no push: the repository has no remote)**

```bash
cd /Users/nk/Stucco/BV/apps/solid-site-session
git add playwright.config.js e2e/servers.js e2e/email-brolly.spec.js e2e/session.spec.js README.md
git commit -m "e2e: email login against a real brolly (PROVIDER=brolly): the typed code, the link in another tab, the link in another browser with the number; Mailpit for the inbox

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

### Task 8.4: The docs

**Files:**
- Modify: `docs/deploying.md`
- Modify: `docs/running-locally.md`
- Modify: `docs/signup-api.md`
- Modify: `docs/specs/2026-09-17-interop-roadmap.md`
- Modify: `docs/specs/2026-11-30-email-login.md` (Status)

- [ ] **Step 1: `docs/deploying.md`**

In the Configuration table, after the `BROLLY_SERVICE_TOKEN` row:

```markdown
| `BROLLY_SMTP_URL` | no | — | Turns email login on: `smtps://user:pass@host:465`, or `smtp://user:pass@host:587?tls=required` for STARTTLS. `log:` writes the link and code to the log instead (local runs only; the server warns at boot). Unset, email login is off and nothing below applies. |
| `BROLLY_MAIL_FROM` | with `BROLLY_SMTP_URL` | — | The login email's sender, e.g. `id.example.org <login@id.example.org>`. Unparseable stops the start. |
| `BROLLY_EMAIL_SIGNUP` | no | off | `1`: an email login from an address with no account creates one — account, WebID, pod — once the address is proven. Independent of `BROLLY_PUBLIC_REGISTRATION` and `BROLLY_SIGNUP_URL`. Off, an unknown address gets no email. |
| `BROLLY_EMAIL_HOURLY_LIMIT` | no | `200` | The most login emails the instance sends in an hour, all addresses together. |
```

After the `BROLLY_APPVIEW_URL` section, a new one:

```markdown
### Email login: `BROLLY_SMTP_URL`, `BROLLY_MAIL_FROM`, `BROLLY_EMAIL_SIGNUP`

A Solid app that sends `login_hint=<email>` to `/oauth/solid/authorize` — as
solid-site-session does — gets "check your email" instead of the password
page, and `/login` offers "Log in with email" beside the password form. The
email carries a link and a six-digit code, valid fifteen minutes, single use.
The login finishes in the browser that started it, wherever the link is
opened; a link opened in that same browser continues in the tab it opened in.
The design is `docs/specs/2026-11-30-email-login.md`.

- **Any SMTP provider works** (Postmark, SES, Fastmail…). brolly sends from a
  background task, so a slow or failing provider shows up in the log, not as
  a slow page; the visitor's recovery is "send again".
- **Branding is the from-address and `BROLLY_INSTANCE_NAME`.** The email and
  its pages name the instance and the site's redirect URL, nothing else.
- **With `BROLLY_EMAIL_SIGNUP` on,** a proven new address gets everything
  `/register` gives, with no password. Its username is the address's local
  part, cut to fit and suffixed with three digits when taken — so for many
  addresses the public WebID shows most of the address. Say so in the
  instance's privacy text.
- **Nothing about an attempt is kept** beyond its fifteen minutes: the pending
  login holds the address only until it finishes, and a sweep deletes expired
  rows every five minutes.
- **Password-reset links are unchanged:** the service API mints them and your
  app sends them (`docs/signup-api.md`).
```

In "Rate limits, and whose address they key on", add rows to the table:

```markdown
| A login email (start, send again) | the address | 3, then 5 min |
| A login email (start, send again) | the caller's address | 10, then 3 min |
| A login email (start, send again) | the instance | `BROLLY_EMAIL_HOURLY_LIMIT`, then one hour's share |
| A wrong login code | the address | 10, then 2.4 h |
```

and one sentence after it: "A limited login email shows 'Too many login
emails' on the waiting page rather than a `429`: the page is a browser's, and
the limits count every address alike, so the message says nothing about
whether one has an account."

- [ ] **Step 2: `docs/running-locally.md`**

Chunk 1 (Task 1.4) wrote its `## Email login` section (Mailpit at
<http://localhost:8025>, `log:` outside compose). Append one paragraph to the
end of that section:

```markdown
`https://brolly.local/login` shows "Log in with email" beside the password
form, and a Solid app that sends `login_hint=<email>` gets the email step.
solid-site-session's browser tests run against this stack with
`PROVIDER=brolly npm run test:e2e` (see that repository's README).
```

- [ ] **Step 3: `docs/signup-api.md`**

In "Password resets", replace the line `brolly sends no email. Your app asks for a link and sends it:` with:

```markdown
brolly sends login emails itself when email login is on (`BROLLY_SMTP_URL`,
see deploying.md), but not reset links: your app asks for a link and sends it:
```

- [ ] **Step 4: The roadmap**

`docs/specs/2026-09-17-interop-roadmap.md` carries unrelated uncommitted
edits at plan time — check `git diff -- docs/specs/2026-09-17-interop-roadmap.md`
and stage only your hunk (the patch method in the house rules). After the
"Order of work" paragraph, add the entry below, with `YYYY-MM-DD` replaced by
the day you make this commit (`date +%F`):

```markdown
**Email login (added 2026-11-30) — implemented, YYYY-MM-DD**
(`docs/specs/2026-11-30-email-login.md`). Not a stage: a door, for
solid-site-session's "log in with your email". A Solid app's `login_hint`
becomes a magic link and a typed code, finished in the browser that started it;
a new address gets an account and a pod once proven. Every OAuth step is the
existing one.
```

- [ ] **Step 5: The spec's Status**

In `docs/specs/2026-11-30-email-login.md`, replace the first sentence of
**Status** (`Draft, 2026-11-30.`) with:

```markdown
**Status:** Implemented, YYYY-MM-DD, in ten commits: chunk 1 `<c1>`, chunk 2
`<c2>`, chunk 3a `<c3a>`, chunk 3b `<c3b>`, chunk 3c `<c3c>`, chunk 4 `<c4>`,
chunk 5 `<c5>`, chunk 6 `<c6>`, chunk 7 `<c7>`, and this one; the browser suite
is solid-site-session `<e2e>`. Drafted 2026-11-30.
```

Fill it in before committing:
- `YYYY-MM-DD`: the day you make this commit (`date +%F`), the same date as
  the roadmap entry above.
- `<c1>` … `<c7>`: the short hashes of the nine earlier commits, matched by
  subject in `git log --oneline -15`.
- `<e2e>`: `git -C /Users/nk/Stucco/BV/apps/solid-site-session log --oneline -1`
  after Task 8.3's commit.
- "this one" stays as written: a commit cannot name its own hash, and amending
  is not allowed.

- [ ] **Step 6: Lints, commit, push**

Run: `cargo fmt --all && cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings > /tmp/c8c.log 2>&1 && ./tools/check-doc-paths.sh && echo LINT-OK`
Expected: `LINT-OK`.

Run: `export DOCKER_HOST=unix://$HOME/.orbstack/run/docker.sock; cargo test --workspace --no-fail-fast > /tmp/c8.log 2>&1; grep -E "test result|FAILED|panicked" /tmp/c8.log | grep -v "ok\." | head`
Expected: nothing but known flakes.

```bash
git add server/tests/email_login_contract.rs \
        docs/deploying.md docs/running-locally.md docs/signup-api.md \
        docs/specs/2026-11-30-email-login.md
# the roadmap: only your hunk, via git apply --cached (house rules)
git status --short
git commit -m "test(email-login): the client's contract, end to end; docs

A scripted solid-site-session walks the whole email login — discovery,
registration with its exact body, authorize with login_hint, the code from
the email (by the typed code, and by the link from another browser), consent,
the DPoP code exchange with no nonce asked for, the ID
token's iss/aud/nonce/webid, the profile's oidcIssuer and storage, an owner
pod read, refresh rotation and invalid_grant on reuse, and CORS from the
site's origin. deploying.md documents the four variables and the limits;
running-locally.md points at the browser suite.

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
git push
```

# Email login: a magic link, a typed code, and a pod on first confirmation

<!-- doc-paths: skip -->
<!-- The spec names a migration, a test file and modules this work creates,
     and a path in another repository, so not every path it cites resolves
     until it's implemented. -->

**Status:** Draft, 2026-11-30. Brainstormed with the operator the same day
from an outline written beside solid-site-session; the decisions taken are
recorded under Decisions. Revised the same day after one review against the
tree, which found the waiting-tab cookie plantable from a member subdomain
(H3), the link page's confirmation passive where it needed to be active (H3,
H7), the code's brute-force bound too loose (H6), an account pre-hijacking
path through unverified emails (H4), mail sent on a GET any page can trigger
(H1), the rollback underspecified (H4), and a NULL password failing to decode
rather than failing to match (H4). Revised again after a second review,
which found the take-over branch of the unverified-account step left the
attacker's app passwords and pod grants in place (H4, now a new account
instead), the advisory lock leaky on a pooled connection (H4, dropped), the
cleanup unable to tell whether a tombstone was owed (H4), the match number
too guessable across resends (H3, now three digits for the row's life), and
speculation-rules prefetches passing the `Sec-Fetch-Dest` check (H1).
**Driven by:** solid-site-session (`/Users/nk/Stucco/BV/apps/solid-site-session`),
the browser library Thoughtloom-built static sites use to log visitors in
with Solid-OIDC. Its "email login" sends the visitor to the site's home
provider (`https://id.stucco.software` by default, also
`https://id.bigtable.online` and `https://brolly.id`) with
`login_hint=<email>`. All three are brolly instances, so this is one feature
here. brolly.id does not run brolly-server yet; it gets this with the
migration.
**Depends on:** stage 6, Solid identity (`docs/specs/2026-09-29-solid-identity.md`:
remembered consents, `prompt`), the security fixes
(`docs/specs/2026-09-17-security-fixes.md`: the same-origin form check, the
apex-only door group), the refresh families
(`20261026000001_solid_refresh_families.sql`), DPoP nonces (`8f9bd9e`) and
RFC 9207 `iss` (`bd1b951`).

## Problem

Anyone should be able to log in to a Thoughtloom site with just an email: a
known email logs in to its account, a new one gets an account, a WebID and a
pod, then logs in. No passwords.

brolly can do none of that today:

1. **`authorize` ignores `login_hint`.** A request without a session goes to
   `/login`, which asks for a username and password
   (`server/src/solid_oidc.rs`, `authorize`).
2. **brolly sends no email.** Password-reset links are minted through the
   service API and the app in front sends them (`docs/signup-api.md`,
   "Password resets").
3. **Every account has a password.** `users.password_hash` is `NOT NULL`
   (`20260820000000_identity_users.sql`), `provision::account` takes one, and
   every query that reads the hash decodes it as `String`.
4. **Provisioning isn't undone on failure.** `provision::account` creates the
   user row first and returns an error if the pod or the ATProto step fails
   after it, leaving the row. A retry then finds an account with a broken pod.
5. **An account's email is never proven.** `/register` takes an optional email
   and stores it unverified (`server/src/auth.rs`, `register_page`). Logging in
   by email to such an account must not hand someone else's pre-made account
   to the address's owner.

Most of the client's contract is already met and must stay met, and the
contract test (Testing) holds it there: RFC 7591 registration (extra fields
like `grant_types` and `application_type` are accepted and ignored), PKCE
S256, `iss` on the redirect and `authorization_response_iss_parameter_supported`
and `registration_endpoint` in discovery
(`adapters/solid/src/oidc/tokens.rs`, `discovery_document`), DPoP with nonces,
refresh rotation with reuse refused (`invalid_grant`), and CORS that allows
`authorization` and `dpop` and exposes `dpop-nonce` and `www-authenticate`
(`server/src/lib.rs`).

### The contract (fixed by the client)

- A public client registered dynamically:
  `redirect_uris: ["<site root>index.html"]`, `token_endpoint_auth_method:
  none`, `grant_types: authorization_code refresh_token`, `scope: openid
  webid offline_access`, `application_type: web`, `client_name` = the site
  root URL.
- Authorize: `response_type=code`, PKCE `S256`, `state`, `nonce`,
  `prompt=consent`, and `login_hint=<email>`. The hint is the only signal
  that this is an email login.
- Redirect back with `code`, `state` and `iss`.
- Token endpoint: DPoP (ES256), `token_type: "DPoP"`, `access_token`,
  `refresh_token`, `id_token`, `expires_in`; refresh rotation, reuse refused
  with `invalid_grant`; nonces either way the profile allows.
- ID token: `iss` equals the discovery `issuer`, `aud` is the client_id, the
  `nonce`, and an http(s) `webid`.
- Discovery has `issuer`, `authorization_endpoint`, `token_endpoint` and
  `registration_endpoint`.
- Only `invalid_grant`, `invalid_client` and `unauthorized_client` log a
  visitor out. Use them only when a session really is dead.
- The client keeps its pending login (PKCE verifier, DPoP key) in IndexedDB,
  so any tab of the browser that started it can complete it.

## Goals

- An email `login_hint` on `authorize` replaces the password page with "check
  your email".
- The email carries a link and a 6-digit code, valid 15 minutes, single use,
  bound to that pending login.
- The login finishes in the browser that started it, wherever the link is
  opened: a mail app's in-app browser confirms, the waiting tab continues.
  Typing the code into the waiting tab confirms directly. A link opened in
  the same browser continues in the tab it opened in.
- A new email gets an account, WebID profile and pod after the email is
  proven, never before, and exactly once.
- `/login` offers "Log in with email" beside username and password, so a
  member with no password can reach their own dashboard.
- The waiting page, its replies and its timing are the same whether the email
  has an account or not.

## Non-goals

- **Membership.** A new account is an identity, not a member of any site.
  Granting site access is a Thoughtloom feature.
- **Account recovery and changing the email address.** Later.
- **Linking accounts across instances.** One email, one account per instance.
- **Translating the rest of brolly.** Only the email and the new pages get
  `en` and `nl`.
- **Skipping consent.** The client sends `prompt=consent`, and brolly already
  shows the consent screen on every interactive authorize. Remembered
  consents stay what they are: `prompt=none`'s lookup, keyed by `client_id`.
- **More than one email login at a time per browser.** A new start replaces
  the browser's pending one.
- **Any change to the client library or its contract.**

## Design

### H1. The trigger

`authorize` runs every check it runs today (client, redirect URI, PKCE)
first. Then a `login_hint` that parses as an email address (one `@`, a
non-empty local part, a domain with a dot; lowercased) changes what a missing
or mismatched session does:

| Situation | Today | With an email `login_hint` |
|---|---|---|
| The session's account has that email, verified | consent | consent (no email is sent) |
| No session, or a session for another account | `/login?next=…` | start a pending login (H3), redirect to `/login/email/wait` |
| `prompt=login` | `/login` | the email step, whatever the session |
| `prompt=none` | `login_required` without a session | also `login_required` when the session's email doesn't match |

A `login_hint` that isn't an email is ignored, as today. So is an email one
when email login is off (H5: no `BROLLY_SMTP_URL`); the request takes today's
path.

**Only a top-level navigation starts one.** `authorize` is a GET, and any page
can load a GET in an iframe or an image to make brolly send mail from its
visitors' addresses, around the per-address-of-sender gate. A start needs
`Sec-Fetch-Dest: document` when the browser sends `Sec-Fetch-Dest` at all
(every current engine does), and refuses a request whose `Sec-Purpose` or
`Purpose` header says `prefetch`, since speculation-rules prefetches also
send `Sec-Fetch-Dest: document`. Anything else gets today's `/login` redirect
and nothing is sent. A hostile site can still force top-level navigations; that
residue is bounded by the gates in H6 and named there.

`authorize_target` gains `login_hint` and `ui_locales`, so the `return_to` a
pending login stores reproduces the request exactly. It still drops `prompt`,
for the reason it gives today.

### H2. `/login` offers email

The login page gets a second form beside username and password: "Log in with
email", one field. It posts to `POST /login/email`, which starts a pending
login with `return_to` = the page's `next` through the existing `safe_next`
(or the account home), and no site. From there it is the same flow. Hidden
when email login is off.

### H3. The pending login

A new table, operational state only:

```sql
CREATE TABLE email_logins (
    id            UUID PRIMARY KEY,
    browser_hash  TEXT NOT NULL,          -- SHA-256 of the waiting browser's cookie secret
    link_hash     TEXT NOT NULL UNIQUE,   -- SHA-256 of the link token
    code_hash     TEXT NOT NULL,          -- the 6-digit code, hashed with the row id
    code_attempts SMALLINT NOT NULL DEFAULT 0,
    match_number  SMALLINT NOT NULL,      -- 100–999, shown on the waiting tab, typed on the link page
    match_attempts SMALLINT NOT NULL DEFAULT 0, -- over the row's whole life; resend keeps it
    email         TEXT,                   -- lowercased; NULLed at finish
    return_to     TEXT NOT NULL,          -- the authorize URL, or /login's next
    site          TEXT,                   -- the redirect_uri; NULL from /login
    locale        TEXT NOT NULL,          -- 'en' | 'nl'
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at    TIMESTAMPTZ NOT NULL,   -- 15 minutes after the last send
    confirmed_at  TIMESTAMPTZ,
    finished_at   TIMESTAMPTZ
);
CREATE INDEX email_logins_expires_idx ON email_logins (expires_at);
```

The email sits in plain text only until finish: it is needed to send the mail
and to find or create the account. Finish sets `finished_at` and NULLs the
email; the row stays only so a second tab can say "finished elsewhere", and
the sweep deletes every row past `expires_at` every 5 minutes. Nothing about
an unconfirmed or failed attempt outlives its 15 minutes.

**The cookie.** `__Host-brolly_email_login` = the browser secret: HttpOnly,
Secure, SameSite=Lax, `Path=/`, Max-Age 15 minutes. The `__Host-` prefix is
the reason for `Path=/`: as with the session cookie, a member subdomain
running script must not be able to plant its own secret and walk a victim's
tab into the attacker's confirmed row. Read by literal name, as
`extract::session_token` reads the session cookie. A new start replaces it.

**Starting** (from `authorize` or `POST /login/email`): check the send gates
(H6). Limited: render the waiting page with the limited message, write no
row, set no cookie. Otherwise insert the row, set the cookie, hand the email
to the mailer in the background (H5), and redirect to the waiting page.
Whether the address has an account, and whether it is disabled, decides only
what the background task sends; the response is the same.

**Endpoints**, all in the apex-only group. `SAME_ORIGIN_FORMS` lists
every POST below by its exact path (`/login/email`, `/login/email/code`,
`…/resend`, `…/link`, `…/finish`, `…/claim`), so each is behind the
same-origin check; exact rather than a prefix because `ui_invariants` matches
a literal form action against exact entries only.

| Endpoint | Caller | Behaviour |
|---|---|---|
| `GET /login/email/wait` | waiting tab | "Check your email". Names the address and the site; shows the match number large ("if you open the link on another device, it will ask for this number"); a code box; "send again"; and, without JS, an "I've clicked the link" button that submits finish. With JS, polls `status` every 2 s and submits finish on `confirmed`. No cookie, or no live row: "This login has expired. Go back to the site and try again." |
| `GET /login/email/status` | waiting tab | Needs the cookie. `{"state": "pending" \| "confirmed" \| "finished" \| "expired"}`. A missing or unknown cookie is `expired`. On `finished` the page shows "You're logged in in another tab. You can close this one." |
| `POST /login/email/code` | waiting tab | Needs the cookie. A correct code confirms and finishes in one step. A wrong one counts against the row (five, then it expires) and against the address (H6). On an already-confirmed row it just finishes. |
| `POST /login/email/resend` | waiting tab | Needs the cookie and an unconfirmed row. New link token and code, old ones dead, `code_attempts` and `expires_at` reset; the match number, `match_attempts` and the browser secret stay, so guesses at the number add up across resends. A send under the H6 gates. On a confirmed row it redirects to the waiting page, which finishes. |
| `GET /login/email/link?t=…` | any browser | Changes nothing, so a scanner fetching every link confirms nothing. Unknown, finished or expired token: "This link has expired or was already used." **With the cookie, matching this row's `browser_hash`** (the browser that started): "Log in to `<site>`?" and a **Confirm** button. **Without it**: "Log in to `<site>` on another device?" and a box for the three-digit number the waiting tab shows. A confirmed row without the cookie: "Already confirmed. Go back to the tab where you started." |
| `POST /login/email/link` | any browser | Carries the token. With the matching cookie: confirms and finishes here, in this tab (the client completes from IndexedDB); the waiting tab's next poll reads `finished`. Without it: the typed number must equal `match_number`. Right: confirm, "Done. Go back to the tab where you started." Wrong: counts; the third wrong one expires the row. |
| `POST /login/email/finish` | waiting tab | Needs the cookie and a confirmed, unfinished row. H4, then a fresh session token through `session_cookie` (made `pub(crate)`), set `finished_at`, NULL the email, redirect to `return_to`. Consent and `issue_and_redirect` follow, unchanged. A finished row: the "finished elsewhere" page. |

A confirmed row cannot be confirmed again, and a finished one is never
finished again, so a reused link always lands on the expired page.

**Finishing claims the row first.** Provisioning a new account takes
seconds, and during them the waiting tab's poll would otherwise see
`confirmed` and start a second finish. So every path that logs in or creates
claims the row in one statement before doing the work (`finished_at` set
where the row is confirmed and unfinished); a same-browser link confirm and a
right code take a pending row straight to claimed in one statement. A claimed
row reads `finished`, and any other finish gets the "finished elsewhere"
page. If the work after a claim fails, the claim is released so the row can
be retried until it expires; the email is NULLed only after the login
succeeds. The unverified-account step (H4) renders without claiming; its
answer claims.

### H4. Finishing: an account for the email

Finish runs only on a confirmed row with the waiting browser's cookie: the
email is proven, and the browser is the one that asked.

There is no lock. `users.email` is `UNIQUE`, so a finish that loses a race
to create the account (another finish for the same email, `/register`, the
service API) gets `EmailTaken` from `provision::account`, looks the account
up, and goes on as for a known email. Accepted: in the rare case the winner's
provisioning then fails and cleans up, the loser has logged into an account
that no longer exists; its session and tokens die with the row (they
cascade), the client's next refresh gets `invalid_grant`, and the visitor
logs in again. A lock was considered and dropped: a session-level advisory
lock leaks on a pooled connection when the handler is dropped, and a
transaction-level one would hold a connection through provisioning, which
takes others from the same pool.

**A known email, verified.** `find_by_email`. A `disabled` account gets "This
account is disabled" (the visitor has proven they own the address, so this
reveals nothing to anyone else). Otherwise log in.

A `disabled` account gets the "disabled" page whether its email is verified
or not, before any step below, and the address stays with it: an admin's
disable is not something an email can step around.

**A known email, unverified, with a password.** Someone registered with this
address and nobody has proven it. It may be the visitor's own account, or one
an attacker pre-made with the visitor's address and a password the attacker
knows, and has since furnished: app passwords, linked WebIDs, ACLs in the pod
granting outside agents. No revocation list reaches all of that, so the
visitor is never handed such an account without its password. Finish renders
a one-time page instead of redirecting: "This address is on an account that
has a password. Enter it to continue, or start a new account without it. The
old account keeps its data but will no longer be linked to this address."

- **The password**, posted to `POST /login/email/claim` and checked through
  `authenticate` under the `Login` gate: right, the email is marked verified
  and finish completes into that account; wrong, the page again with "That
  password is wrong."
- **A new account**, posted to the same endpoint: first the `Signup` token
  (refused: the page again, with the limited message, and nothing changed);
  then the old account's `email` is set to `NULL` (it keeps its data and its
  password) and finish continues as for a new email. If provisioning then
  fails, the address is unlinked with no new account yet; the row stays
  confirmed until it expires, so posting again provisions as a plain new
  email. With signup
  off, the option is not offered and the page says "Enter the account's
  password to continue."

`POST /login/email/claim` needs the cookie and a confirmed, unfinished row,
like finish. Whichever tab of the browser is finishing shows the step; the
waiting tab's poll keeps reading `confirmed` meanwhile, and if both tabs end
up on the step, the first to post finishes and the other gets the "finished
elsewhere" page.

**A known email, unverified, without a password.** Can arise only through a
future recovery flow; treated as verified, since there is no secret on the
account for anyone else to hold.

**A new email, `BROLLY_EMAIL_SIGNUP` on.** Take a `Signup` token for the
client address; refused, "Too many new accounts from this network. Try again
in N minutes." with the row left to retry until it expires. Then
`provision::account` with no password, the default role, a derived username
and `email_verified = true`. Everything every other signup gets: the pod with
its owner-only root ACL, the public profile with `solid:oidcIssuer` and
`pim:storage`, the type indexes, the ActivityPub actor, the ATProto identity.

**A new email, `BROLLY_EMAIL_SIGNUP` off.** Unreachable, since no email was
sent (H5). Treated as expired.

**The username.** Usernames are subdomains, so the email must not appear and
the result must pass `validate_username`:

1. take the local part, lowercased; drop anything from the first `+`;
2. replace every run of characters outside `[a-z0-9]` with one `-`; cut to 28
   characters (room for the suffix); trim `-` from both ends;
3. if that fails `validate_username` or `is_reserved_username`, or
   `provision::account` answers `UsernameTaken`, append `-NNN` (three random
   digits) and try again, up to five times;
4. then fall back to eight random lowercase letters and digits.

`Jane.Doe+news@x.org` → `jane-doe`, or `jane-doe-417` if that's taken;
`admin@x.org` → `admin-208`.

**No half-made accounts.** `provision::account` cleans up after itself: if the
pod or ATProto step fails after `create_user`, it deletes the pod store (if
opened) and the user row (repository rows cascade), and returns the original
error. To know whether a tombstone is owed, `atproto_identity` returns a
structured error instead of a bare `DbError`, saying how far it got: nothing
logged; the `#identity` event logged; the PLC operation submitted to the
directory. Cleanup logs the `#account` tombstone the way `delete_account` does
when the event was logged. When the operation had reached the directory, the
DID stays registered there with no account behind it; cleanup logs that at
`error` with the DID, for the operator, and goes on. `provision::account`
takes the `commits` sender for the tombstone; its four callers (`/register`,
the service API, the admin console's agent accounts and the CLI's
`agent-account`) pass theirs, and the CLI, which has no listener, passes a
throwaway channel since the event is in the log either way.

**No password.** A migration makes `users.password_hash` nullable.
`create_user` and `provision::account` take `Option<&str>`. The three queries
that read the hash (`authenticate`, which `/login` and the service API's
`verify-password` share; `verify_primary_password`, which ATProto
`createSession` uses; `change_password`) decode `Option<String>`, and on
`NULL` run a dummy argon2 verify and answer as for a wrong password, so timing
doesn't show which accounts have none. A service-API reset link
(`redeem_password_reset`) works on these accounts and gives them a password.

### H5. The email

**Delivery** is `lettre` over SMTP with rustls:

| Variable | Example | Meaning |
|---|---|---|
| `BROLLY_SMTP_URL` | `smtps://user:pass@smtp.postmarkapp.com:465` | Turns email login on. `smtp://…?tls=required` for STARTTLS. `log:` logs the link and code instead of sending, for local runs; the server warns at boot that live codes are going to the log. Unset: email login is off. |
| `BROLLY_MAIL_FROM` | `id.stucco.software <login@id.stucco.software>` | Required when `BROLLY_SMTP_URL` is set. |
| `BROLLY_EMAIL_SIGNUP` | `1` | New emails get accounts. Off by default, independent of `BROLLY_PUBLIC_REGISTRATION` and `BROLLY_SIGNUP_URL`. Off, an unknown address gets no email at all. |
| `BROLLY_EMAIL_HOURLY_LIMIT` | `200` | The instance-wide send gate (H6). |

A set but unparseable `BROLLY_SMTP_URL` or `BROLLY_MAIL_FROM` stops the
server at boot with the reason logged, as the other URL variables do.

A `Mailer` trait has three implementations: SMTP, log, and a capturing one
for tests. The send runs in a spawned task, never in the request: a request
that waited on SMTP would be slow exactly when the address gets mail, which
would reveal whether it has an account. A failure is logged; "send again" is
the recovery.

**What is sent:**

| Address | Email |
|---|---|
| verified account, or unverified | the login email |
| disabled account | the login email (finish shows "disabled") |
| none, signup on | the login email, with the new-account line |
| none, signup off | nothing |

**Content.** Plain text plus a simple HTML part, no images, no tracking. Both
are askama templates.

- Subject: "Your login code for `<instance>`: 482913".
- Body, in order: "A login to `<site>` was requested with this address."
  (`<site>` is the full `redirect_uri`, e.g.
  `https://thoughtloom.example/index.html`; from `/login`, the instance); the
  code; the link; "Valid for 15 minutes."; for a new address only, "This will
  create an account on `<instance>`."; "If you didn't ask for this, ignore
  this email. Nobody can log in without the code or the link. Never give the
  code or the number to anyone; `<instance>` will never ask for them."

The site is named by its `redirect_uri`, never by `client_name`: a dynamically
registered client writes its own name, and the redirect URI is where the code
goes.

**Branding** is configuration only: `BROLLY_INSTANCE_NAME` and
`BROLLY_MAIL_FROM`. Nothing per instance is in the code.

**Language.** A small `en`/`nl` catalogue for the email and the new pages
(waiting, link, done, finished elsewhere, expired, the unverified-account
step). The locale is the first supported tag in `ui_locales` on the authorize
request, else the starting request's `Accept-Language`, else `en`. It is
stored on the row, so the link page in another browser speaks the email's
language.

### H6. Limits

New gates on the existing in-memory `Limiter` (`server/src/ratelimit.rs`):

| Gate | Key | Burst, then refill | Checked |
|---|---|---|---|
| `EmailSendAddress` | the lowercased email | 3, then 1 per 5 minutes | every start and resend |
| `EmailSendIp` | the client address | 10, then 1 per 3 minutes | every start and resend |
| `EmailSendInstance` | the instance | `BROLLY_EMAIL_HOURLY_LIMIT` per hour | every start and resend |
| `EmailCodeAddress` | the lowercased email | 10, then 1 per 2.4 hours | every wrong code |
| `Signup` (existing) | the client address | 5, then 1 per 10 minutes | a finish that creates an account |

A limited start or resend shows "Too many login emails. Try again in N
minutes." on the waiting page. The send gates count every address, with or
without an account, so the message reveals nothing. When `EmailCodeAddress`
is empty, the code box refuses every code without checking it, with "Too
many wrong codes for this address. Use the link in the email.", and the
refusal does not count against the row's `code_attempts`; the link still
works. The gate counts every address, so this reveals nothing either.

**The code's bound.** Without `EmailCodeAddress`, rows alone allow about 1,440
guesses a day at one address (twelve sends an hour at the steady rate, five
tries each), around four chances in ten a year against a million codes. With
it, ten wrong codes a day: about one chance in 270 a year.

**What remains, accepted.**
- Someone who knows an address can keep its send gate empty, so its owner
  gets at most one email per five minutes while it lasts.
- Someone who knows an address can spend its `EmailCodeAddress` gate with two
  sends and ten wrong codes, switching off code login for that address for
  about a day. Its owner still has the link.
- A hostile site forcing top-level navigations from many visitors can spend
  the instance gate and switch email login off for everyone until it refills.
  Raising `BROLLY_EMAIL_HOURLY_LIMIT` is the lever; the log names the gate.
- The forced-start attack (H7) gets one chance in 300 per row, and its rows
  are bounded by the victim's `EmailSendIp`: at most about 30 in the first
  hour, each one a visible navigation of the victim's browser.

### H7. Security notes

- **The cross-device attack.** An attacker starts a login with the victim's
  address in their own browser, hoping the victim clicks the email. Confirming
  in a browser without the cookie needs the three-digit number on the
  attacker's own waiting tab, which the victim cannot see; a guess, or a
  scanner that submits forms, has three tries in the row's whole life: one
  chance in 300. The code has to be typed into the waiting tab. Otherwise the
  victim has to hand over a secret the email tells them never to give.
- **The forced start (login CSRF).** An attacker navigates the victim's
  browser to `authorize` with an address the attacker reads, then confirms in
  their own browser so the victim's tab finishes into the attacker's account.
  Confirming there needs the victim's waiting-tab number: one chance in 300
  per row, rows bounded as H6 says. The code needs typing into the victim's
  tab.
- **Pre-hijacked accounts.** H4's unverified-account step: whoever proves the
  address either knows the account's password or gets a new account, and the
  old one loses the address.
- **A planted cookie.** `__Host-` (H3).
- **Secrets.** Link token and browser secret: 32 random bytes each, stored as
  SHA-256. Code: 6 digits, hashed with the row id as salt, compared in
  constant time. A database read during a row's 15 minutes could brute-force
  the code (10⁶ tries); the window makes that acceptable, and the link token
  and browser secret are not exposed the same way.
- **Session fixation.** Finish mints a fresh session token; an existing
  cookie is replaced, never reused.
- **Nothing in OAuth changes.** Codes, tokens, DPoP, refresh families, `iss`
  and CORS run on the existing path.

## What this changes in the code

- `migrations/`: `email_logins`; `users.password_hash` nullable.
- `identity/src/db.rs`: `create_user` takes `Option<&str>`; `Option<String>`
  and the dummy verify in `authenticate`, `verify_primary_password`,
  `change_password`; `email_logins` queries; clearing a password and marking
  an email verified.
- `identity/src/extract.rs`: the email-login cookie's name and literal reader.
- `server/src/email_login.rs` (new): the endpoints in H3, finish, `claim` and the
  unverified-account step (H4), the sweep, username
  derivation.
- `server/src/mailer.rs` (new): the `Mailer` trait, SMTP/log/capture, config
  parsing.
- `server/templates/email_login/`: the pages and the email's text and HTML.
- `server/src/solid_oidc.rs`: `login_hint` and `ui_locales` on
  `AuthorizeParams` and in `authorize_target`; the trigger and the
  `Sec-Fetch-Dest` check (H1).
- `server/src/auth.rs`: the email form on `/login` (H2); `session_cookie`
  `pub(crate)`.
- `server/src/provision.rs`: optional password; cleanup on partial failure;
  a structured error from `atproto_identity`; the `commits` sender; its callers in `auth.rs`, `internal_api.rs`,
  `admin.rs`, `bin/admin.rs`.
- `server/src/ratelimit.rs`: the four new gates.
- `server/src/lib.rs`: routes; `SAME_ORIGIN_FORMS`.
- `server/src/main.rs`: config, the mailer on `AppState`, the sweep task.
- `docker-compose.yml`: Mailpit for local runs.
- `docs/deploying.md`, `docs/running-locally.md`, the interop roadmap.

## Chunks

1. **The mailer.** `Mailer`, SMTP/log/capture, `BROLLY_SMTP_URL` and
   `BROLLY_MAIL_FROM` with boot-time validation and the `log:` warning,
   Mailpit in compose.
2. **Passwordless accounts.** The nullable migration, `Option<&str>` through
   `create_user` and `provision::account`, `Option<String>` and the dummy
   verify in the three password checks, cleanup on partial provisioning.
3. **The pending login, for known emails.** `email_logins`, the cookie, start,
   the waiting page and status, link GET/POST with the number, code, resend,
   finish (known verified accounts), the sweep, the templates and the `en`/`nl`
   catalogue, `SAME_ORIGIN_FORMS`.
4. **The triggers.** `login_hint` on `authorize` with `Sec-Fetch-Dest` (H1),
   "Log in with email" on `/login` (H2).
5. **Unverified accounts.** The password-or-new-account step and
   `POST /login/email/claim` (H4).
6. **New emails.** `BROLLY_EMAIL_SIGNUP`, the `EmailTaken` fallback, username
   derivation, provisioning at finish, the `Signup` gate.
7. **Limits.** The four gates and the limited page.
8. **The contract and end to end.** The scripted-client contract test; the
   solid-site-session Playwright run against a local brolly; docs.

## Decisions

Taken with the operator, 2026-11-30:

1. **The different-browser flow is v1.** Without it, phone logins break.
2. **Username from the local part,** with a random three-digit suffix when
   it's unusable or taken. The email itself never appears in a URL; the local
   part does, and for many addresses that is most of it.
3. **A new pod is public exactly where any other signup's is:** the same
   `provision::account`.
4. **One email, one account per instance.** No cross-instance linking.
5. **Recovery and email changes are later.**
6. **Password login stays.** `/login` gets an email option beside it.
7. **Retain nothing** about unconfirmed or failed attempts.
8. **brolly sends the email itself,** over SMTP, configured per instance. The
   service-API password resets keep their current shape.
9. **Email signup is its own switch,** `BROLLY_EMAIL_SIGNUP`, off by default.
   Off, an unknown address gets no email.
10. **The email names the full redirect URL,** not `client_name`.

Taken in review, for the operator to confirm:

11. **A link opened in another browser asks for the waiting tab's number**
    rather than showing it for comparison. Passive comparison stops neither a
    scanner that submits forms nor the forced-start attack.
12. **The first email login to an account with an unverified email and a
    password asks for the password, or starts a new account and unlinks the
    address from the old one** (H4).

## Testing

In `server/tests/email_login.rs` on the existing testcontainers harness,
with the capturing mailer on `AppState`; the contract test has its own file,
`server/tests/email_login_contract.rs`, so it scripts the client without
leaning on the flow tests' helpers.

- **The contract.** A scripted client doing exactly what solid-site-session
  does: registration with its body; authorize with `login_hint`,
  `prompt=consent`, PKCE, `state`, `nonce`, `Sec-Fetch-Dest: document`; the
  link and code from the captured email; confirm (once by the typed code,
  once by the link from another browser with the number, then the waiting
  tab's finish), allow; the redirect
  with `code`, `state`, `iss`; the code exchanged with a DPoP proof. It checks
  the ID token (`iss` equal to discovery's `issuer`, `aud`, `nonce`, an https
  `webid` whose profile has `solid:oidcIssuer` and `pim:storage`),
  `token_type: DPoP`, refresh rotation and `invalid_grant` on reuse, that
  the token endpoint accepts a proof without a nonce (brolly's Solid endpoints
  issue no DPoP nonces; the client handles them either way), CORS on the token endpoint (preflight, allowed
  and exposed headers), and discovery (`registration_endpoint`,
  `authorization_response_iss_parameter_supported`).
- **The flow.**
  - Link without the cookie: the number box; the right number gives "go
    back", `status` turns `confirmed`, finish works; three wrong numbers
    expire the row.
  - Link with the cookie: Confirm, finished in that tab; the waiting tab's
    `status` reads `finished`.
  - The code; five wrong codes expire the row; a code on a confirmed row
    finishes.
  - Expired link, expired code. A reused link. A GET on the link confirms
    nothing.
  - Resend kills the old link and code, keeps the number and
    `match_attempts`, resets `code_attempts`; resend on a confirmed row
    doesn't send.
  - A planted non-`__Host-` cookie of the same base name is ignored.
  - `authorize` with an email hint and `Sec-Fetch-Dest: iframe`, or with
    `Sec-Purpose: prefetch`, sends nothing.
- **The same answer.** Known, unverified, disabled, new, and
  unknown-with-signup-off produce byte-identical waiting pages and status
  replies; only the captured mail differs (and none for the last).
- **Unverified accounts.** The right password verifies the email and logs in;
  a wrong one shows the step again; "new account" unlinks the address from
  the old account (which keeps its password and data) and provisions a fresh
  one; with signup off, that option is absent. Either way the next email
  login goes straight through. `claim` without the cookie, or on an
  unconfirmed or finished row, is refused.
- **Provisioning.** Two concurrent finishes for one new email: one account,
  one pod, both log in (the loser through `EmailTaken`). Usernames: `Jane.Doe+x@` → `jane-doe`, a collision
  suffixed, `admin@` suffixed, a 40-character local part cut without a
  trailing `-`. No account exists before finish. A forced failure
  mid-provisioning leaves no user row and no pod.
- **Limits.** Each send gate trips; the limited page reads the same for every
  address and writes no row; `EmailCodeAddress` refuses even a right code
  once empty; the `Signup` gate at finish leaves the row retryable.
- **Passwords.** Password login unchanged; a `NULL` password refuses password
  login, `verify-password` and `createSession` as a wrong password; a reset
  link sets one; the `/login` email option returns to `next`.
- **The sweep.** Rows past `expires_at` are gone after it runs; a finished row
  holds no email.

**End to end.** solid-site-session's Playwright suite
(`/Users/nk/Stucco/BV/apps/solid-site-session/e2e`) runs its email-login specs
against a local brolly instead of its fake provider, behind a harness switch
(e.g. `PROVIDER=brolly`), with brolly sending to Mailpit and the specs reading
the link or code from Mailpit's API. Same-browser link, typed code, and a
second browser context confirming with the number while the first tab
completes. The library and its contract are untouched; brolly gets no
test-only endpoints.

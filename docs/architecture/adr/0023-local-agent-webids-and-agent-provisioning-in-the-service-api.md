# 0023 — A development flag for local agent WebIDs, and agent provisioning in the service API

**Status:** Accepted (2026-12-01). Extends
[0020](0020-client-credentials-for-linked-webids.md) and
[0021](0021-agent-provisioning-lives-in-the-admin-console.md); nothing in
either is reversed.

## Context

A Solid app's backend — an agent with its own WebID, reading and writing
people's pods with `client_credentials` (ADR 0020) — needs to run its pod
tests against a local brolly. Two things stopped it.

1. **An agent's WebID document is only fetched over public HTTPS.** Linking
   dereferences it, and so does every pod request its tokens make
   (`linked_subject` in `server/src/pod.rs`). Locally brolly runs in
   OrbStack and the agent serves its WebID from the host, at
   `http://host.orb.internal:PORT/…#it`: plain HTTP, resolving to
   `0.250.250.254` and a ULA (`fd07:…`). The hardened transport refuses
   both, and production has no override; only Rust tests get one
   (`Fetcher::for_tests`).
2. **There is no scripted way to provision an agent on a running server.**
   The console (ADR 0021) needs an admin session and HTML forms. The CLI's
   `agent-account` needs the server stopped. A test harness wants one HTTP
   call.

## Decision

**`BROLLY_DEV_LOCAL_WEBIDS=1` widens the WebID fetcher, and nothing else.**
Set, the fetcher behind `state.webid_documents`, and the one the CLI's
`link-webid` builds, may fetch plain `http://` and connect to loopback,
RFC 1918, RFC 4193 unique-local, and OrbStack's `0.250.250.0/24` and
`198.18.0.0/15`, as well as public addresses. The constructor exists only on
`Fetcher<WebIdDocument>` (`Fetcher::for_local_webids`), so client metadata,
key sets, issuer discovery and the AppView proxy cannot be built with it.
`is_public` and the production `PublicOnly` are unchanged. No redirects, no
proxies, the timeout, the body cap and the cache stay as they are. The server
logs a warning at every start while it is on, and the CLI prints one.

Linking follows the fetcher. `verify_webid` accepts an `http://` WebID only
when its lookup reports `fetches_plain_http()`, which only the widened
fetcher (and test fetchers) do. With the variable unset, every fetcher and
every check is what it was.

**`POST /internal/v1/agents` provisions an agent in one call**, gated like
the rest of the service API (the token, the apex). It calls the console's
own functions, not copies of them:

- the account comes from `admin::create_agent_account`, which the console's
  `POST /admin/agents/account` now calls too;
- the link from `solid_oidc::verify_webid` and the same store write
  `link_webid` makes, through `state.webid_documents`;
- the pair from `issue_client_credentials`.

The WebID is verified *before* the account is created, so a WebID that does
not vouch for this issuer leaves nothing behind. A failure after the
account exists deletes it again. The secret is on the `201` once, never in a
log, and every answer is `no-store`.

## Consequences

- A local agent can be linked, mint tokens, and use them against a local
  pod, with no change to how it presents itself. Its WebID document is
  re-read on every request through the same cached fetch, so the agent's
  server must stay up while the agent uses its tokens.
- The widened fetcher also reads `http://` WebIDs named by foreign issuers'
  tokens on the remote path. The issuer must still be an HTTPS origin, so
  this changes only where a WebID document may live, and only on an instance
  that set the variable.
- An instance anyone else can reach must never set it: a caller who can make
  brolly dereference a WebID could aim it at the instance's own network. The
  name says `DEV`, the log says so on every start, and the docs list it under
  development.
- The service token can now create agent accounts, as well as members, with
  linked WebIDs that mint tokens. That is no more than it could do before: it
  already creates and deletes accounts. The WebID must still vouch for this
  issuer, and a WebID this instance hosts cannot be linked.
- Agent usernames go through the instance's own rules, not a front end's
  reserved list, as in the console. A front end that reserves names must
  check its list before calling.

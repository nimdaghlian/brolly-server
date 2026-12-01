# Stage 4b — Records Are Solid Resources: Implementation Plan

<!-- doc-paths: skip -->
<!-- The plan names files it creates (the member-lock module, the resync
     module, the negotiation module, the JSON-form test), so not every path
     it cites resolves until it lands. -->

> **For agentic workers:** REQUIRED: Use superpowers:subagent-driven-development (if subagents available) or superpowers:executing-plans to implement this plan. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every record the repo holds is the Solid resource `https://{member}.{base}/~/{collection}/{rkey}`: written in the same pod write as the commit's copy, deleted when the record is, listed by a public-by-default collection container, served as faithful Turtle or as the record's own JSON, and rebuildable from the repo by `brolly-admin atproto resync`.

**Architecture:** Four guards land first and change nothing stored: `parse_rkey` refuses rkeys ending `.acl`/`.meta` (H5); `nsid::predicate` percent-escapes field names so every faithful predicate is an IRI (H0); `commit_write` holds a per-member async mutex from the commit through the pod write (H6); record writes check the quota (H8). Then `ingest` moves the faithful copy from the `at://` graph to a resource put through `PodWrite::put`, creates `{collection}/.acl` once when the container is new, and `ingest_written` removes the resource on a delete (H1–H3). `brolly_atproto::resync` rebuilds a member's record resources from their MST for the admin CLI (H7). Last, the LDP read path learns one generic rule: a resource whose graph decodes faithfully answers `application/json` with that decode (H4).

**Tech Stack:** Rust 2024, oxigraph 0.5 / oxrdf 0.3 (`NamedNode::new` is the IRI check), atrium-api's `Nsid`/`RecordKey`, `tokio::sync::Mutex` (`lock_owned`), axum 0.8, proptest 1.11. No new dependencies.

**Spec:** `docs/specs/2026-12-01-atproto-records-as-resources.md` — H0–H8, Testing, Rollout and Decisions A–I are settled; this plan follows them. ADR 0022 is the principle (`docs/architecture/adr/0022-the-pod-is-the-core.md`). Stage 4a (`docs/plans/2026-11-27-atproto-lexicons-and-gate.md`) is done; its gate is what makes "every record reaching the pod is the committed value" true.

---

## SPEC CONFLICT notes (read before starting)

None of these changes the design. Each is a place where the code makes the spec's literal instruction either have a side effect the spec says it must not have, or impossible in the order the spec gives. The resolution chosen is stated; raise any of them with the operator if it is not acceptable.

1. **H5 vs. "reads are unchanged".** `parse_rkey` (`adapters/atproto/src/repo.rs:393`) is also how `list_records` validates its `cursor` (`parse_rkey(after)?`, ~line 821). Putting H5's refusal inside `parse_rkey`, as the spec says, would make `listRecords?cursor=foo.acl` a 400 where today it is a page. **Resolution:** `parse_rkey` refuses (every `PlannedWrite` constructor and the mint go through it, as the spec requires); the grammar half moves to a new `parse_key_grammar`, which `list_records` calls instead, so the cursor read is unchanged. Task 1.1.
2. **H6's test cannot pass at H6's rollout position for create/delete.** Rollout puts H6 (step 3) before H1–H3 (step 5); until H2 a delete does not touch the pod at all, so "a create and a delete of the same rkey … the resource matches `getRecord`" cannot hold at step 3 regardless of the mutex. **Resolution:** Task 1.3 lands the deterministic unit test of the lock and the put-vs-put race (which reads the `at://` copy then); Task 2.1 moves the put-vs-put race onto the resource and adds the create-vs-delete race.
3. **H6's lock type in `AppState`.** `AppState` is `#[derive(Clone)]`, so `std::sync::Mutex<HashMap<…>>` cannot sit in it bare. **Resolution:** exactly the spec's type, inside a newtype `member_locks::MemberLocks`, held as `Arc<MemberLocks>`. Task 1.3.
4. **"The member docs" do not exist in this repository.** Member-facing prose lives in the front end (brolly.id), outside this tree; here the only member-facing surface that explains the account is `/account/developers` (`server/src/account.rs`). **Resolution:** Task 3.3 adds a "Records" row to that page's ATProto group whose hint says the three things the spec requires, and the plan's report names the front-end docs as a follow-up for the operator.
5. **The roadmap and ADR 0022 still promise a migration.** The roadmap's part-b row says "existing `at://` graphs migrated on pod open"; ADR 0022's Consequences say "A one-time upgrade on pod open". Decision C (no migration) supersedes both. **Resolution:** Task 3.3 rewrites the roadmap row; ADR 0022 is an accepted record and is not edited — Task 3.3 adds one line to the spec's Status naming Decision C as the superseding decision.

## Choices this plan pins (the spec left them to the implementer)

| Question | Answer |
|---|---|
| Where the per-member mutex lives, its type | `server/src/member_locks.rs`: `pub struct MemberLocks(std::sync::Mutex<HashMap<Uuid, Arc<tokio::sync::Mutex<()>>>>)`, `Default`; `AppState.member_locks: Arc<MemberLocks>`; `MemberLocks::lock(&self, Uuid) -> tokio::sync::OwnedMutexGuard<()>`. Entries are created on demand and never evicted (one per member who has written). |
| Where H8's check runs | At the top of `commit_write`, before the lock, when any planned write is not a delete (`PlannedWrite::is_delete`, new). `commit_write` gains `incoming: usize` (the request body's length). |
| H0's escape and its decoder | `nsid::escape_field(&str) -> String` and `nsid::unescape_field(&str) -> Option<String>`; `split` returns `Option<(&str, String)>`. `faithful::decode` fails on an `at://…#…` predicate whose field does not unescape (new `nsid::is_field_predicate`). |
| H1's shared write for H7 | `ingest::write_resource(w, record, resource, webid)` does H1's put and H3's ACL rule; `ingest::ingest` is `write_resource` plus the canonical insert. |
| Atomicity of an ingest | `ingest::in_one_write(pod, f)`: `Pod::write` commits on any `Ok`, so every ingest/resync write runs through this, which turns an `IngestError` into an aborting `StoreError` and hands the original error back. Never `pod.write(\|w\| Ok(ingest(…)))`. |
| H3's ACL builder | `ingest::collection_acl(container, webid) -> Vec<Quad>`, absolute IRIs, graph `{container}.acl`. |
| H7's home | `adapters/atproto/src/resync.rs` (brolly-atproto may depend on store, identity and sqlx; architecture rule holds): `records` (MST walk via `repo::collections` + `repo::list_records`), `reconcile` (sync, the pod half), `resync` (async, one member). `server/src/bin/admin.rs` gains `atproto resync <member>|--all`. |
| H4's negotiation | `adapters/solid/src/negotiate.rs`: `pub enum Representation { Rdf(WriteFormat), Json }`, `pub fn representation(accept: Option<&str>) -> Representation`. `domain::syntax::quality` becomes `pub` (`negotiate` itself unchanged). |
| H4's detection, no double load | `ldp::read_in` already holds the resource's graph in `quads`; when the representation is `Json` and the kind is `RdfSource`, `faithful::decode(&quads, &node)` — which itself requires `<resource> brolly:lexicon ?l` — is tried on those same quads before the container branch. |
| H4's ETag token | `conditional::JSON = "json"`, added to `TOKENS`. |

## House rules that bite here

- Library crates deny `unwrap`/`expect`/`panic`/`println!` by workspace clippy lints. Integration test files carry `#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]` at the top; a library crate's in-file `mod tests` is covered by the crate-level `#![cfg_attr(test, allow(…))]` already in `domain/src/lib.rs`, `adapters/atproto/src/lib.rs`, `adapters/solid/src/lib.rs` and `server/src/lib.rs` — do not add a second attribute. `server/src/bin/admin.rs` alone allows `print_stdout`/`print_stderr`.
- Trunk-based: commit straight to `main`, **push after every commit** (`git push`), every commit green and deployable. No branches, no PRs.
- Pre-commit (lefthook) runs `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `./tools/check-doc-paths.sh`. Run them yourself before `git commit`:
  `cargo fmt --all && cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings > /tmp/clippy.log 2>&1; echo clippy=$?; ./tools/check-doc-paths.sh; echo docpaths=$?`
- **Database tests need OrbStack's socket.** Prefix every `cargo test` that touches Postgres (anything in `server/tests/`) with `DOCKER_HOST=unix:///Users/nk/.orbstack/run/docker.sock`. Run the full suite with `--no-fail-fast`. Known flakes, not regressions: `connect to test postgres: PoolTimedOut` in a random test, and `store/tests/blobs.rs::blob_bytes_count_towards_the_pod_quota`. Re-run the single test before treating either as real.
- Gate shell chains on cargo's own exit status: `cargo test … > /tmp/x.log 2>&1; echo exit=$?`, never `cargo test … | grep …` as a pass/fail signal.
- The full suite, used at the end of every task: `DOCKER_HOST=unix:///Users/nk/.orbstack/run/docker.sock cargo test --workspace --no-fail-fast > /tmp/full.log 2>&1; echo exit=$?; grep -E "^test .* FAILED" /tmp/full.log | sort -u` — expect `exit=0` and no `FAILED` lines (flakes aside, each re-run alone).
- Stage only the files each task names. Never `git add -A` / `git add .`.
- Commit messages: a conventional prefix, a body that says why, and the trailer `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

**Message shapes (used throughout):**

| Where | Status / error | Message |
|---|---|---|
| H5 refusal | 400 `InvalidRequest` | `record key {rkey} is not allowed: it would name a Solid auxiliary resource` |
| H8 refusal | 400 `InvalidRequest` | `the pod is at its quota` (the same words `putPreferences` answers) |
| H7 takedown | `ResyncError::Inactive` | `{username} is not active; a taken-down member is not resynced` |

---

## Chunk 1: Guards that move nothing (H5, H0, H6, H8)

Ends with: rkeys that would name an auxiliary refused on every write; every faithful predicate an IRI whatever the key; one member's writes serial end to end; record writes held to the quota. Records still land in the `at://` graphs; nothing stored changes shape (plain keys escape to themselves).

### Task 1.1: Refuse rkeys that would name an auxiliary (H5)

- [ ] **Step 0: Commit the plan itself**

Task 3.3 cites this file from the spec's Status, so it lands first:

```bash
git add docs/plans/2026-12-01-atproto-records-as-resources.md
git commit -m "docs: plan stage 4b — records are Solid resources

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
git push
```

**Files:**
- Modify: `adapters/atproto/src/repo.rs` (`parse_rkey`, new `parse_key_grammar` and `names_an_auxiliary`, `list_records`'s cursor check, tests)
- Test: `server/tests/xrpc.rs`

- [ ] **Step 1: Write the failing unit test**

Append to `mod tests` in `adapters/atproto/src/repo.rs`, after `a_create_with_no_rkey_into_a_self_keyed_collection_is_refused`:

```rust
    #[test]
    fn an_rkey_that_would_name_a_solid_auxiliary_is_refused_by_every_constructor() {
        // Stage 4b, H5: `/~/{collection}/{rkey}` is the record's resource,
        // and a path ending `.acl` or `.meta` is an auxiliary to the core.
        // Refused before any repo work, whichever verb carries it.
        let record = json!({"$type": "com.example.thing", "x": 1});
        for rkey in ["foo.acl", "foo.meta", ".acl", "a.b.meta"] {
            let attempts = [
                PlannedWrite::create("com.example.thing", Some(rkey), &record, Validate::Optimistic)
                    .map(|_| ()),
                PlannedWrite::put("com.example.thing", rkey, &record, RecordSwap::Any, Validate::Optimistic)
                    .map(|_| ()),
                PlannedWrite::put(
                    "com.example.thing",
                    rkey,
                    &record,
                    RecordSwap::MustNotExist,
                    Validate::Optimistic,
                )
                .map(|_| ()),
                PlannedWrite::update("com.example.thing", rkey, &record, Validate::Optimistic)
                    .map(|_| ()),
                PlannedWrite::delete("com.example.thing", rkey).map(|_| ()),
            ];
            for attempt in attempts {
                let err = attempt.unwrap_err();
                assert!(matches!(err, RepoError::InvalidRecord(_)), "{rkey}: {err}");
                assert_eq!(
                    err.to_string(),
                    format!(
                        "record key {rkey} is not allowed: it would name a Solid auxiliary resource"
                    )
                );
            }
        }
    }

    #[test]
    fn rkeys_near_an_auxiliary_suffix_and_reads_are_unaffected() {
        let record = json!({"$type": "com.example.thing", "x": 1});
        for rkey in ["foo.aclx", "acl", "meta", "a:b~c", "foo.ac"] {
            assert!(
                PlannedWrite::create("com.example.thing", Some(rkey), &record, Validate::Optimistic)
                    .is_ok(),
                "{rkey}"
            );
        }
        // getRecord's path is the grammar alone: `foo.acl` is simply a record
        // that cannot exist, so it reads as not found (H5).
        assert!(record_path("com.example.thing", "foo.acl").is_ok());
        assert!(parse_key_grammar(Some("foo.acl")).is_ok());
    }
```

- [ ] **Step 2: Write the failing endpoint test**

Append to `server/tests/xrpc.rs`, after `a_record_that_is_not_an_object_is_a_400_at_every_write_endpoint`:

```rust
#[tokio::test]
async fn an_rkey_naming_a_solid_auxiliary_is_refused_on_every_write() {
    // Stage 4b, H5. `swapCommit`'s commitCid is never read: the refusal is
    // the write plan's, before the head is opened.
    let h = harness().await;
    let (_, cookie) = a_member(&h, "alice").await;
    let thing = json!({"$type": "com.example.thing", "x": 1});
    let before = commits(&h.db.pool).await.len();
    for (verb, body, rkey) in [
        (
            "createRecord",
            json!({"collection": "com.example.thing", "rkey": "foo.acl", "record": thing}),
            "foo.acl",
        ),
        (
            "putRecord",
            json!({"collection": "com.example.thing", "rkey": "foo.meta", "record": thing}),
            "foo.meta",
        ),
        (
            "swapCommit",
            json!({"collection": "com.example.thing", "rkey": "foo.acl", "record": thing,
                   "commitCid": "bafyreihnotreadbeforetherefusal"}),
            "foo.acl",
        ),
        (
            "applyWrites",
            json!({"writes": [{"$type": "com.atproto.repo.applyWrites#delete",
                               "collection": "com.example.thing", "rkey": "foo.meta"}]}),
            "foo.meta",
        ),
    ] {
        let r = post_json(&h, &format!("/xrpc/com.atproto.repo.{verb}"), body, Some(&cookie)).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{verb}: {}", r.text());
        assert_eq!(r.json()["error"], "InvalidRequest", "{verb}");
        assert_eq!(
            r.json()["message"],
            format!("record key {rkey} is not allowed: it would name a Solid auxiliary resource"),
            "{verb}"
        );
    }
    assert_eq!(commits(&h.db.pool).await.len(), before, "nothing committed");
}
```

- [ ] **Step 3: Run them to verify they fail**

Run: `cargo test -p brolly-atproto --lib -- an_rkey_that_would rkeys_near > /tmp/t.log 2>&1; echo exit=$?; grep -E "^error|^test " /tmp/t.log | head`
Expected: `exit=101`, a compile error (`parse_key_grammar` not found).

Run: `DOCKER_HOST=unix:///Users/nk/.orbstack/run/docker.sock cargo test -p brolly-server --test xrpc an_rkey_naming > /tmp/t2.log 2>&1; echo exit=$?; grep -E "^test |panicked" /tmp/t2.log | head`
Expected: `exit=101`, `createRecord: …` assertion failing on status `200` (the write was accepted).

- [ ] **Step 4: Implement**

In `adapters/atproto/src/repo.rs`, replace `parse_rkey` (line ~393) with:

```rust
/// The rkey, under the lexicon's own grammar — `^[a-zA-Z0-9.\-_:~]{1,512}$`
/// minus `.` and `..` (1, B) — and never one that would name a Solid
/// auxiliary resource (stage 4b, H5): the record *is* the resource
/// `/~/{collection}/{rkey}` (ADR 0022), and a path ending `.acl` or `.meta`
/// is an ACL or a description to the core (`store/src/resources.rs`,
/// `check_kind`). Every `PlannedWrite` constructor and the mint go through
/// here, so no verb can commit one. Minted TIDs never end that way.
fn parse_rkey(rkey: Option<&str>) -> Result<Option<RecordKey>, RepoError> {
    let Some(rkey) = parse_key_grammar(rkey)? else {
        return Ok(None);
    };
    if names_an_auxiliary(rkey.as_str()) {
        return Err(RepoError::InvalidRecord(format!(
            "record key {} is not allowed: it would name a Solid auxiliary resource",
            rkey.as_str()
        )));
    }
    Ok(Some(rkey))
}

/// The rkey grammar alone — what a *read* is held to. A listing cursor that
/// names an auxiliary is still a well-formed position (H5: reads are
/// unchanged).
fn parse_key_grammar(rkey: Option<&str>) -> Result<Option<RecordKey>, RepoError> {
    rkey.map(|r| RecordKey::new(r.to_string()).map_err(|e| RepoError::BadPath(format!("{e}: {r}"))))
        .transpose()
}

/// Would `/~/{collection}/{rkey}` be an auxiliary resource's path?
fn names_an_auxiliary(rkey: &str) -> bool {
    rkey.ends_with(".acl") || rkey.ends_with(".meta")
}
```

In `list_records`, change the cursor check from `parse_rkey(after)?;` to `parse_key_grammar(after)?;` (leave its comment; append ` (the grammar only: H5's write rule is not a read's)` to its last line).

`write_refused` in `server/src/xrpc.rs` already maps `RepoError::InvalidRecord` to 400 `InvalidRequest` with the message verbatim (its `_ =>` arm) — no server change.

- [ ] **Step 5: Run them to verify they pass**

Run: `cargo test -p brolly-atproto --lib > /tmp/t.log 2>&1; echo exit=$?; grep -E "test result" /tmp/t.log`
Expected: `exit=0`.

Run: `DOCKER_HOST=unix:///Users/nk/.orbstack/run/docker.sock cargo test -p brolly-server --test xrpc > /tmp/t2.log 2>&1; echo exit=$?; grep -E "^test .* FAILED|test result" /tmp/t2.log`
Expected: `exit=0`.

- [ ] **Step 6: Checks, the full suite, commit**

Run the pre-commit checks and the full suite (House rules). Then:

```bash
git add adapters/atproto/src/repo.rs server/tests/xrpc.rs
git commit -m "feat(atproto): refuse rkeys that would name a Solid auxiliary (H5)

A record is about to become the resource /~/{collection}/{rkey}, and a
path ending .acl or .meta is an ACL or a description to the core.
parse_rkey refuses them, so createRecord, putRecord (with or without
swapRecord), swapCommit and every applyWrites op answer 400 before any
repo work. The listing cursor keeps the grammar-only check: reads are
unchanged, and getRecord foo.acl stays not-found.

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
git push
```

### Task 1.2: Escape field names into predicates (H0)

**Files:**
- Modify: `domain/src/nsid.rs` (escape, unescape, `split` decodes, tests)
- Modify: `domain/src/faithful.rs` (`decode_object` uses the decoded field; a broken escape fails the decode)
- Modify: `domain/tests/roundtrip.rs` (keys from arbitrary strings, through Turtle and N-Quads; the pinned characters; the injection)
- Modify: `adapters/atproto/src/ingest.rs` (only if the build says so — its one `nsid::predicate` use is unchanged)

Callers of `nsid::{predicate, split, namespace}` across the workspace (verified): `domain/src/faithful.rs:105` (`predicate`), `domain/src/faithful.rs:197` (`split`, the only caller), `store/src/collection.rs:157` (`predicate(AS2, "type")` — `type` is in the unescaped set, so unchanged), `adapters/atproto/src/ingest.rs:201-202` (test only). `namespace` has no caller outside its own test and is not changed.

- [ ] **Step 1: Write the failing unit tests**

Replace `mod tests` in `domain/src/nsid.rs` with:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn different_lexicons_do_not_collide() {
        let bsky = predicate("app.bsky.feed.post", "text");
        let other = predicate("site.standard.doc", "text");
        assert_ne!(
            bsky, other,
            "the predecessor's flat urn:atproto:field: namespace merged these"
        );
    }

    #[test]
    fn predicate_round_trips() {
        let p = predicate("app.bsky.feed.post", "createdAt");
        assert_eq!(split(&p), Some(("app.bsky.feed.post", "createdAt".to_string())));
    }

    #[test]
    fn namespace_is_the_predicate_prefix() {
        assert!(predicate("a.b.c", "d").starts_with(&namespace("a.b.c")));
    }

    #[test]
    fn keys_in_the_unescaped_set_are_unchanged() {
        // So every graph written before H0 keeps reading.
        for key in ["text", "$type", "createdAt", "@context", "a-b.c_d~e", "!$&'()*+,;=:@"] {
            assert_eq!(
                predicate("app.bsky.feed.post", key),
                format!("at://app.bsky.feed.post#{key}")
            );
        }
    }

    #[test]
    fn everything_else_is_percent_encoded_as_utf8() {
        for (key, escaped) in [
            ("a b", "a%20b"),
            ("%", "%25"),
            ("#", "%23"),
            (">", "%3E"),
            ("\n", "%0A"),
            ("é", "%C3%A9"),
            ("\u{85}", "%C2%85"),
            ("\u{E000}", "%EE%80%80"),
            ("\u{FDD0}", "%EF%B7%90"),
            ("\u{FFFE}", "%EF%BF%BE"),
        ] {
            assert_eq!(predicate("a.b.c", key), format!("at://a.b.c#{escaped}"), "{key:?}");
        }
    }

    #[test]
    fn every_predicate_is_an_iri_and_splits_back() {
        for key in [
            "a b", "<", ">", "\"", "{", "}", "|", "\\", "^", "`", "\n", "#", "a#b", "%", "%41",
            "\u{85}", "\u{E000}", "\u{FDD0}", "\u{FFFE}", "é", "日本", "",
        ] {
            let p = predicate("com.example.thing", key);
            assert!(oxrdf::NamedNode::new(p.clone()).is_ok(), "{key:?} gave {p}, not an IRI");
            assert_eq!(split(&p), Some(("com.example.thing", key.to_string())), "{key:?}");
        }
    }

    #[test]
    fn a_malformed_escape_does_not_split() {
        // Only a Solid edit can write one; H4 then falls back to RDF.
        for field in ["%", "%4", "%zz", "%FF", "%C3"] {
            assert_eq!(split(&format!("at://a.b.c#{field}")), None, "{field}");
        }
    }

    #[test]
    fn a_raw_field_written_before_the_escaping_still_splits() {
        assert_eq!(split("at://a.b.c#é"), Some(("a.b.c", "é".to_string())));
    }
}
```

- [ ] **Step 2: Write the failing round-trip tests**

In `domain/tests/roundtrip.rs`, extend the imports:

```rust
use brolly_domain::faithful::{FaithfulError, decode, encode};
use brolly_domain::iri::canonicalize_quad;
use brolly_domain::syntax::{self, ReadFormat, WriteFormat};
use oxrdf::{Literal, NamedNode, Quad};
```

After `round_trip`, add:

```rust
const SUBJECT: &str = "https://alice.brolly.id/records/1";

/// Encode, then serialize as a client GETting the resource receives it,
/// parse that as the client would, and decode (stage 4b, H0). The in-memory
/// round trip never meets a serializer, so it cannot catch a predicate that
/// is not an IRI.
fn round_trip_served(record: &Value, lexicon: &str, write: WriteFormat, read: ReadFormat) -> Value {
    let subject = node(SUBJECT);
    let quads: Vec<_> = encode(record, &subject, &subject, lexicon)
        .expect("encode")
        .iter()
        .map(canonicalize_quad)
        .collect();
    let bytes = syntax::serialize(&quads, write).expect("serialize");
    let parsed = syntax::parse(&bytes, read, SUBJECT)
        .unwrap_or_else(|e| panic!("{e}\n{}", String::from_utf8_lossy(&bytes)));
    decode(&parsed, &subject).expect("decode")
}

/// A field name built to close the predicate's IRI and write a triple of its
/// own, on the member's origin, if it were written verbatim.
const INJECTION: &str = "x> <https://evil.example/p> \"injected\" .\n\
                         <https://alice.brolly.id/records/1> <at://com.example.thing#y";

#[test]
fn keys_a_property_test_will_not_reliably_draw_survive_turtle_and_nquads() {
    let mut fields = Map::new();
    for (i, key) in [
        "\u{85}", "\u{E000}", "\u{FDD0}", "\u{FFFE}", "line\nbreak", "a#b#c", "100%", "x>y",
        "a b", "é", "", INJECTION,
    ]
    .iter()
    .enumerate()
    {
        fields.insert((*key).to_string(), Value::from(i as i64));
    }
    let record = Value::Object(fields);
    for (write, read) in [
        (WriteFormat::Turtle, ReadFormat::Turtle),
        (WriteFormat::NQuads, ReadFormat::NQuads),
    ] {
        assert_eq!(round_trip_served(&record, "com.example.thing", write, read), record, "{write:?}");
    }
}

#[test]
fn a_crafted_key_serves_as_exactly_its_own_triples() {
    let mut fields = Map::new();
    fields.insert(INJECTION.to_string(), json!("v"));
    let subject = node(SUBJECT);
    let quads = encode(&Value::Object(fields), &subject, &subject, "com.example.thing").unwrap();
    let bytes = syntax::serialize(&quads, WriteFormat::Turtle).unwrap();
    let parsed = syntax::parse(&bytes, ReadFormat::Turtle, SUBJECT).unwrap();
    assert_eq!(parsed.len(), quads.len(), "{}", String::from_utf8_lossy(&bytes));
    assert!(parsed.iter().all(|q| q.predicate.as_str() != "https://evil.example/p"));
}

#[test]
fn a_broken_escape_fails_the_decode_and_a_foreign_predicate_does_not() {
    let subject = node(SUBJECT);
    let mut quads = encode(&json!({"text": "hi"}), &subject, &subject, "com.example.thing").unwrap();
    // A Solid edit adding an unrelated triple is skipped, as before…
    quads.push(Quad::new(
        subject.clone(),
        node("https://example.org/p"),
        Literal::new_simple_literal("x"),
        subject.clone(),
    ));
    assert_eq!(decode(&quads, &subject).unwrap(), json!({"text": "hi"}));
    // …but a field predicate whose escape is broken is refused (H0).
    quads.push(Quad::new(
        subject.clone(),
        node("at://com.example.thing#%zz"),
        Literal::new_simple_literal("x"),
        subject.clone(),
    ));
    assert!(matches!(decode(&quads, &subject), Err(FaithfulError::Malformed(_))));
}
```

In `arb_json`, change the object strategy's key from `"[a-z][a-zA-Z0-9]{0,8}"` to `any::<String>()`, and replace the `proptest!` block with:

```rust
proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn any_json_object_round_trips(fields in prop::collection::hash_map(
        any::<String>(), arb_json(), 0..6
    )) {
        // Keys drawn from arbitrary strings (H0): the data model allows any
        // string key, so the faithful layer must carry every one — in memory,
        // and through each syntax a client can fetch the resource in.
        let record = Value::Object(fields.into_iter().collect::<Map<_, _>>());
        prop_assert_eq!(round_trip(&record, "test.property"), record.clone());
        prop_assert_eq!(
            round_trip_served(&record, "test.property", WriteFormat::Turtle, ReadFormat::Turtle),
            record.clone()
        );
        prop_assert_eq!(
            round_trip_served(&record, "test.property", WriteFormat::NQuads, ReadFormat::NQuads),
            record
        );
    }
}
```

`NamedNode` is already imported via `oxrdf::NamedNode`; merge it into the new `oxrdf::{Literal, NamedNode, Quad}` line.

- [ ] **Step 3: Run them to verify they fail**

Run: `cargo test -p brolly-domain > /tmp/t.log 2>&1; echo exit=$?; grep -E "^error|^test .*FAILED" /tmp/t.log | head`
Expected: `exit=101`; the unit tests fail to compile (`split` returns `&str` where a `String` is compared). Once Step 4's `split` signature lands but before the escaping, the round-trip tests fail with a parse error naming `evil.example` or an invalid IRI.

- [ ] **Step 4: Implement the escape and the decoder**

In `domain/src/nsid.rs`, replace `predicate` and `split` with:

```rust
/// Bytes a field name keeps as itself in a predicate: the ASCII `ipchar` set
/// (RFC 3987) without `%` — letters, digits, `-._~`, the sub-delims
/// `!$&'()*+,;=`, `:` and `@` (stage 4b, H0). Everything else is escaped,
/// non-ASCII included, so no `ucschar` range has to be got exactly right.
fn unescaped(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@".contains(&byte)
}

/// A field name as a predicate's fragment: every byte outside [`unescaped`]
/// percent-encoded, as its UTF-8, `%` included. A key made only of the
/// unescaped set — `text`, `$type`, `createdAt`, `@context` — is unchanged,
/// so graphs written before H0 keep reading.
pub fn escape_field(field: &str) -> String {
    let mut out = String::with_capacity(field.len());
    for &byte in field.as_bytes() {
        if unescaped(byte) {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.push(hex_digit(byte >> 4));
            out.push(hex_digit(byte & 0x0f));
        }
    }
    out
}

fn hex_digit(nibble: u8) -> char {
    char::from_digit(u32::from(nibble), 16).map_or('0', |c| c.to_ascii_uppercase())
}

/// Inverse of [`escape_field`]. `None` for a `%` not followed by two hex
/// digits, or for bytes that are not UTF-8 — neither of which a writer of
/// ours produces; only a Solid edit can. A raw character from a graph written
/// before H0 passes through as itself.
pub fn unescape_field(escaped: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(escaped.len());
    let mut rest = escaped.bytes();
    while let Some(byte) = rest.next() {
        if byte == b'%' {
            let high = char::from(rest.next()?).to_digit(16)?;
            let low = char::from(rest.next()?).to_digit(16)?;
            bytes.push(u8::try_from(high * 16 + low).ok()?);
        } else {
            bytes.push(byte);
        }
    }
    String::from_utf8(bytes).ok()
}

/// Predicate for one field of one lexicon: `at://{nsid}#{escaped field}`.
///
/// The NSID needs no escaping — its grammar is ASCII letters, digits, `-`
/// and `.` — but the field does: the data model puts no limit on key text,
/// and a key written verbatim could end the IRI and, with a crafted key,
/// write triples the member never wrote (H0).
pub fn predicate(nsid: &str, field: &str) -> String {
    format!("at://{nsid}#{}", escape_field(field))
}

/// Inverse of [`predicate`]: recover `(nsid, field)`, the field unescaped.
pub fn split(iri: &str) -> Option<(&str, String)> {
    let (nsid, field) = iri.strip_prefix("at://")?.split_once('#')?;
    Some((nsid, unescape_field(field)?))
}

/// Is `iri` shaped like a field predicate — `at://…#…` — whether or not its
/// escape is sound? [`crate::faithful::decode`] skips a predicate that is not
/// and refuses one that is but does not [`split`].
pub fn is_field_predicate(iri: &str) -> bool {
    iri.strip_prefix("at://").is_some_and(|rest| rest.contains('#'))
}
```

In `domain/src/faithful.rs`, `decode_object`, replace:

```rust
        let Some((_, field)) = nsid::split(quad.predicate.as_str()) else {
            continue;
        };
        map.insert(
            field.to_string(),
            decode_term(quads, &quad.object, lexicon)?,
        );
```

with:

```rust
        let Some((_, field)) = nsid::split(quad.predicate.as_str()) else {
            // A field predicate whose escape is broken (stage 4b, H0) is not
            // a record we can give back, so the decode fails — and the JSON
            // form falls back to RDF. Any other predicate (a triple a Solid
            // edit added) is not a field, and is skipped as always.
            if nsid::is_field_predicate(quad.predicate.as_str()) {
                return Err(FaithfulError::Malformed(format!(
                    "{} does not name a field",
                    quad.predicate.as_str()
                )));
            }
            continue;
        };
        map.insert(field, decode_term(quads, &quad.object, lexicon)?);
```

Update the module doc's encoding table with one row after `object`: `| object key | predicate `at://{lexicon}#{key}`, the key percent-escaped outside the ASCII `ipchar` set (H0) |`.

- [ ] **Step 5: Run to verify they pass**

Run: `cargo test -p brolly-domain > /tmp/t.log 2>&1; echo exit=$?; grep -E "test result|FAILED" /tmp/t.log`
Expected: `exit=0`.

Run: `cargo build --workspace --all-targets > /tmp/b.log 2>&1; echo exit=$?` — expect `exit=0` (the `ingest.rs` test compares `predicate` output with `contains`, unaffected).

- [ ] **Step 6: Checks, the full suite, commit**

```bash
git add domain/src/nsid.rs domain/src/faithful.rs domain/tests/roundtrip.rs
git commit -m "fix(domain): escape field names into faithful predicates (H0)

A key holding a space, a quote, a second # or any non-ASCII text made a
predicate that is not an IRI; the Turtle writer emits it verbatim, so the
served document fails to parse or, with a crafted key, parses into
triples the member never wrote. nsid::predicate now leaves only the ASCII
ipchar set unescaped and percent-encodes the rest as UTF-8; split decodes
and refuses a broken escape, which fails faithful::decode. Keys made only
of the unescaped set are unchanged, so nothing stored moves. The property
test draws keys from arbitrary strings and round-trips through Turtle and
N-Quads as well as in memory.

One stored shape does read differently: a raw key written before this
change that contains % (\"100%\", \"%41\") now decodes as an escape —
refused, or another key. Decision C covers it: development pods are reset
or resynced, not upgraded.

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
git push
```

### Task 1.3: One write at a time per member (H6)

**Files:**
- Create: `server/src/member_locks.rs`
- Modify: `server/src/lib.rs` (`pub mod member_locks;`, `AppState.member_locks`)
- Modify: `server/src/main.rs` and every `AppState { … }` literal under `server/tests/` (18 files, listed in Step 3)
- Modify: `server/src/xrpc.rs` (`commit_write` holds the lock)
- Test: `server/tests/xrpc.rs`

- [ ] **Step 1: Write the failing unit test**

Create `server/src/member_locks.rs` with only the test first:

```rust
//! One write at a time per member, pod included (stage 4b, H6).

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use uuid::Uuid;

    const BRIEFLY: Duration = Duration::from_millis(50);

    #[tokio::test]
    async fn one_members_writes_wait_on_each_other_and_nobody_elses_do() {
        let locks = MemberLocks::default();
        let (alice, bob) = (Uuid::new_v4(), Uuid::new_v4());

        let held = locks.lock(alice).await;
        assert!(
            tokio::time::timeout(BRIEFLY, locks.lock(alice)).await.is_err(),
            "a second write from alice must wait for the first"
        );
        assert!(
            tokio::time::timeout(BRIEFLY, locks.lock(bob)).await.is_ok(),
            "bob must not wait on alice"
        );
        drop(held);
        assert!(
            tokio::time::timeout(BRIEFLY, locks.lock(alice)).await.is_ok(),
            "released, alice writes again"
        );
    }
}
```

Add `pub mod member_locks;` to `server/src/lib.rs` in alphabetical order (after `pub mod mastodon_oauth;`).

- [ ] **Step 2: Run it to verify it fails**

Run: `cargo test -p brolly-server --lib member_locks > /tmp/t.log 2>&1; echo exit=$?; grep -E "^error" /tmp/t.log | head -3`
Expected: `exit=101`, `cannot find type MemberLocks`.

- [ ] **Step 3: Implement the lock and give `AppState` one**

Above `#[cfg(test)]` in `server/src/member_locks.rs`:

```rust
//!
//! The pod write follows the repo commit and runs outside the head's
//! compare-and-set, so two writes from one member could reach the pod out of
//! order: a create committed at rev 1 and a delete at rev 2 whose `remove`
//! runs before the `put` leave a deleted post public, with nothing to repair
//! it. `xrpc::commit_write` — the only caller of `perform_write` — holds this
//! member's lock from before the commit until the pod write is done. RocksDB
//! lets one process open a pod, so in-process is enough. Members never wait
//! on each other.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::OwnedMutexGuard;
use uuid::Uuid;

/// One async lock per member, created the first time they write. Never
/// evicted: an entry is one `Arc` per member who has written, bounded by the
/// member count.
#[derive(Default)]
pub struct MemberLocks(Mutex<HashMap<Uuid, Arc<tokio::sync::Mutex<()>>>>);

impl MemberLocks {
    /// Wait for `member`'s lock and hold it until the guard drops.
    ///
    /// The map's `std` mutex is held only to find or create the entry, and
    /// released before the `.await`, so no thread blocks on another member.
    pub async fn lock(&self, member: Uuid) -> OwnedMutexGuard<()> {
        let lock = {
            // A poisoned map is still a correct map: inserting an `Arc` cannot
            // be left half done.
            let mut locks = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(locks.entry(member).or_default())
        };
        lock.lock_owned().await
    }
}
```

In `server/src/lib.rs`, add to `AppState` directly after `pod_quota_bytes`:

```rust
    /// One write at a time per member, repo commit through pod write
    /// (stage 4b, H6). See [`member_locks`].
    pub member_locks: std::sync::Arc<member_locks::MemberLocks>,
```

Add the field to every literal. Each literal has exactly one line that is `pod_quota_bytes: …,` or `pod_quota_bytes,`; insert after it:

```bash
bash -c '
files="server/src/main.rs server/tests/admin.rs server/tests/activitypub_discovery.rs
  server/tests/dashboard.rs server/tests/atproto_oauth.rs server/tests/auth_flow.rs
  server/tests/front_end.rs server/tests/internal_api.rs server/tests/federation_flows.rs
  server/tests/harmonization.rs server/tests/mastodon_api.rs server/tests/mastodon_profile_flags.rs
  server/tests/mastodon_compose.rs server/tests/password_reset.rs server/tests/mastodon_oauth_flow.rs
  server/tests/solid_oidc_flow.rs server/tests/pod_http.rs server/tests/solid_token_access.rs
  server/tests/xrpc.rs"
perl -pi -e "s/^(\s*)pod_quota_bytes(: [^\n]*)?,\$/\$&\n\$1member_locks: Default::default(),/" $files
grep -c "member_locks: Default::default()" $files
'
```

(Run through `bash -c` because zsh does not word-split an unquoted `$files`.) Expected: `1` for every file except `server/tests/solid_oidc_flow.rs`, which has two literals (`2`). `server/src/main.rs:102`'s `let pod_quota_bytes = …` does not match the pattern (it is not a field line). Then `cargo build -p brolly-server --all-targets > /tmp/b.log 2>&1; echo exit=$?` — expect `exit=0`; a missed literal is a `missing field member_locks` error naming its file.

- [ ] **Step 4: Hold the lock in `commit_write`**

In `server/src/xrpc.rs`, replace `commit_write` (line ~1445) with:

```rust
/// The write endpoints' shared answer: auth, the target check, and then the
/// write itself — landed, announced, and ingested.
///
/// One write at a time per member, end to end (stage 4b, H6): the member's
/// lock is held from before the commit until the pod copy is written, so
/// the pod sees one member's writes in commit order. The compare-and-set
/// inside `perform_write` stays; with the lock it guards `swapCommit`'s and
/// `swapRecord`'s checks.
async fn commit_write(
    state: &AppState,
    user: &User,
    writes: Vec<brolly_atproto::repo::PlannedWrite>,
    head: HeadSwap,
) -> Result<Landed, Response> {
    let _serial = state.member_locks.lock(user.id).await;
    let landed = perform_write(state, user, writes, head).await?;
    announce(state, &did_of(user, state), &landed).await;
    ingest_written(state, user, &landed.applied.ops).await;
    Ok(landed)
}
```

- [ ] **Step 5: Write the race test**

Append to `server/tests/xrpc.rs`, after `two_concurrent_put_records_both_land`, with a helper above it:

```rust
/// `getRecord`'s `value` for one of alice's records.
async fn record_value(h: &Harness, collection: &str, rkey: &str) -> serde_json::Value {
    let fetched = get(
        h,
        &format!("/xrpc/com.atproto.repo.getRecord?repo=alice.{BASE}&collection={collection}&rkey={rkey}"),
    )
    .await;
    assert_eq!(fetched.status, StatusCode::OK, "{}", fetched.text());
    fetched.json()["value"].clone()
}

#[tokio::test]
async fn racing_puts_leave_the_pod_copy_equal_to_the_repo() {
    // H6: one member's writes reach the pod in commit order, so after two
    // puts to one rkey race, the pod holds the one the repo kept.
    let h = harness().await;
    let (user_id, cookie) = a_member(&h, "alice").await;
    for round in 0..10u64 {
        let rkey = tid(round);
        let put = |text: String| {
            post_json(
                &h,
                "/xrpc/com.atproto.repo.putRecord",
                json!({"collection": "app.bsky.feed.post", "rkey": &rkey, "record": post(&text)}),
                Some(&cookie),
            )
        };
        let (a, b) = tokio::join!(put(format!("a{round}")), put(format!("b{round}")));
        assert_eq!(a.status, StatusCode::OK, "{}", a.text());
        assert_eq!(b.status, StatusCode::OK, "{}", b.text());

        let value = record_value(&h, "app.bsky.feed.post", &rkey).await;
        let uri = a.json()["uri"].as_str().unwrap().to_string();
        let pod = h.stores.pod(user_id).unwrap();
        assert_eq!(
            brolly_atproto::ingest::read(&pod.read_store(), &uri),
            Some(value),
            "round {round}: the pod copy is not the record the repo kept"
        );
    }
}
```

This reads the `at://` copy, where records still land until Task 2.1, which moves it onto the resource. Without the lock it fails intermittently, not every run — Step 1's unit test is the deterministic proof of the lock.

- [ ] **Step 6: Run the tests**

Run: `cargo test -p brolly-server --lib member_locks > /tmp/t.log 2>&1; echo exit=$?` — expect `exit=0`.

Run: `DOCKER_HOST=unix:///Users/nk/.orbstack/run/docker.sock cargo test -p brolly-server --test xrpc > /tmp/t2.log 2>&1; echo exit=$?; grep -E "^test .* FAILED|test result" /tmp/t2.log`
Expected: `exit=0` — including `two_concurrent_put_records_both_land`, whose linear-chain assertions hold whether the second write retried or simply waited.

- [ ] **Step 7: Checks, the full suite, commit**

```bash
git add server/src/member_locks.rs server/src/lib.rs server/src/main.rs server/src/xrpc.rs \
  server/tests/admin.rs server/tests/activitypub_discovery.rs server/tests/dashboard.rs \
  server/tests/atproto_oauth.rs server/tests/auth_flow.rs server/tests/front_end.rs \
  server/tests/internal_api.rs server/tests/federation_flows.rs server/tests/harmonization.rs \
  server/tests/mastodon_api.rs server/tests/mastodon_profile_flags.rs server/tests/mastodon_compose.rs \
  server/tests/password_reset.rs server/tests/mastodon_oauth_flow.rs server/tests/solid_oidc_flow.rs \
  server/tests/pod_http.rs server/tests/solid_token_access.rs server/tests/xrpc.rs
git commit -m "feat(xrpc): one write at a time per member, commit through pod write (H6)

The pod copy is written after the commit, outside the head's
compare-and-set, so two writes from one member could reach the pod out
of order — a delete's remove before a create's put leaves a deleted post
public with nothing to repair it. commit_write now holds a per-member
async lock (AppState.member_locks) from before the commit until the pod
write is done. One process opens a pod, so in-process is enough; members
never wait on each other. No behaviour change but ordering.

The proof is the lock's unit test: a second lock for one member waits,
another member's does not, and release lets the first through. The
put-vs-put race test is kept as a smoke test only — tokio::join! drives
both requests on one task, so it can pass without the lock.

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
git push
```

### Task 1.4: Record writes count against the quota (H8)

**Files:**
- Modify: `adapters/atproto/src/repo.rs` (`PlannedWrite::is_delete`)
- Modify: `server/src/xrpc.rs` (`commit_write` checks the quota; its six callers pass the body length)
- Test: `server/tests/xrpc.rs`

- [ ] **Step 1: Write the failing test**

Append to `server/tests/xrpc.rs`:

```rust
#[tokio::test]
async fn a_member_at_quota_cannot_write_a_record_but_can_delete_one() {
    // H8: records are pod data, so they count as putPreferences already
    // does — and a delete is never refused, or a full pod could not shrink.
    let h = harness().await;
    let (user_id, cookie) = a_member(&h, "alice").await;
    let created = post_json(
        &h,
        "/xrpc/com.atproto.repo.createRecord",
        json!({"collection": "app.bsky.feed.post", "rkey": tid(1), "record": post("kept")}),
        Some(&cookie),
    )
    .await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text());

    db::set_quota(&h.db.pool, user_id, Some(1), None).await.unwrap();
    let before = commits(&h.db.pool).await.len();
    for (verb, body) in [
        ("createRecord", json!({"collection": "app.bsky.feed.post", "rkey": tid(2), "record": post("no room")})),
        ("putRecord", json!({"collection": "app.bsky.feed.post", "rkey": tid(1), "record": post("no room")})),
        ("swapCommit", json!({"collection": "app.bsky.feed.post", "rkey": tid(3), "record": post("no room"),
                              "commitCid": "bafyreihquotaischeckedfirst"})),
        ("applyWrites", json!({"writes": [
            {"$type": "com.atproto.repo.applyWrites#delete", "collection": "app.bsky.feed.post", "rkey": tid(1)},
            {"$type": "com.atproto.repo.applyWrites#create", "collection": "app.bsky.feed.post", "value": post("no room")},
        ]})),
    ] {
        let r = post_json(&h, &format!("/xrpc/com.atproto.repo.{verb}"), body, Some(&cookie)).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{verb}: {}", r.text());
        assert_eq!(r.json()["error"], "InvalidRequest", "{verb}");
        assert_eq!(r.json()["message"], "the pod is at its quota", "{verb}");
    }
    assert_eq!(commits(&h.db.pool).await.len(), before, "nothing committed");

    let deleted = post_json(
        &h,
        "/xrpc/com.atproto.repo.deleteRecord",
        json!({"collection": "app.bsky.feed.post", "rkey": tid(1)}),
        Some(&cookie),
    )
    .await;
    assert_eq!(deleted.status, StatusCode::OK, "a delete is never refused for quota: {}", deleted.text());
}
```

- [ ] **Step 2: Run it to verify it fails**

Run: `DOCKER_HOST=unix:///Users/nk/.orbstack/run/docker.sock cargo test -p brolly-server --test xrpc a_member_at_quota > /tmp/t.log 2>&1; echo exit=$?; grep -E "panicked|left:|right:" /tmp/t.log | head -4`
Expected: `exit=101`, `createRecord` answered `200`.

- [ ] **Step 3: Implement**

In `adapters/atproto/src/repo.rs`, inside `impl PlannedWrite`, after `delete`:

```rust
    /// Whether this write only removes a record. A delete is never refused
    /// for quota (stage 4b, H8): a full pod must be able to shrink.
    pub fn is_delete(&self) -> bool {
        self.action == WriteAction::Delete
    }
```

In `server/src/xrpc.rs`, `commit_write` gains a parameter and the check, before the lock:

```rust
async fn commit_write(
    state: &AppState,
    user: &User,
    writes: Vec<brolly_atproto::repo::PlannedWrite>,
    head: HeadSwap,
    incoming: usize,
) -> Result<Landed, Response> {
    // Records are pod data, so a write that adds one counts against the
    // member's quota, measured with the request body's size, as
    // putPreferences is (stage 4b, H8). Deletes are never refused. Before
    // the lock: a refusal waits on nobody.
    if writes.iter().any(|write| !write.is_delete())
        && !crate::pod::within_quota(state, user, incoming)
    {
        return Err(xrpc_error(
            StatusCode::BAD_REQUEST,
            "InvalidRequest",
            "the pod is at its quota",
        ));
    }
    let _serial = state.member_locks.lock(user.id).await;
    let landed = perform_write(state, user, writes, head).await?;
    announce(state, &did_of(user, state), &landed).await;
    ingest_written(state, user, &landed.applied.ops).await;
    Ok(landed)
}
```

Add `body.len()` as the last argument at each of the six call sites (`create_record`, `put_record`, `swap_record`, `swap_commit`, `apply_writes`, `delete_record`). `body` is the handler's `Bytes` and is still in scope at each call (`serde_json::from_slice` borrowed it). Add to `commit_write`'s doc comment: `Quota first (H8), then the member's lock (H6).`

- [ ] **Step 4: Run the server tests**

Run: `DOCKER_HOST=unix:///Users/nk/.orbstack/run/docker.sock cargo test -p brolly-server --test xrpc > /tmp/t.log 2>&1; echo exit=$?; grep -E "^test .* FAILED|test result" /tmp/t.log`
Expected: `exit=0`.

- [ ] **Step 5: Checks, the full suite, commit**

```bash
git add adapters/atproto/src/repo.rs server/src/xrpc.rs server/tests/xrpc.rs
git commit -m "feat(xrpc): record writes count against the pod quota (H8)

Records are pod data. createRecord, putRecord, swapRecord, swapCommit and
an applyWrites holding any non-delete op check within_quota with the
request body's size before the commit, and answer putPreferences' 400
\"the pod is at its quota\". Deletes are never refused. within_quota
walks the pod directory; that cost now lands on every like, which is
accepted and named beside listing bounds as a follow-up.

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
git push
```

---

## Chunk 2: The record is the resource (H1–H3)

Ends with: every XRPC create/update put as `/~/{collection}/{rkey}`, every delete removing it, a new collection container public-read with an owner grant, and nothing named `at://…` written any more. H1–H3 land in **one** task and one commit, so the pod is never half-moved.

### Task 2.1: Records become resources; deletes delete; the collection's ACL (H1, H2, H3)

**Files:**
- Modify: `adapters/atproto/src/ingest.rs` (rewritten below, tests included)
- Modify: `server/src/xrpc.rs` (`ingest_written`)
- Modify: `server/tests/harmonization.rs` (the two `ingest` call sites and the `read`)
- Test: `server/tests/xrpc.rs` (the four moved tests, the H6 race moved onto the resource, new tests)

- [ ] **Step 1: Write the failing adapter tests**

In `adapters/atproto/src/ingest.rs`, the seven tests that read graphs move onto a pod with a storage root (`put` writes nothing under none); `the_predicates_carry_their_own_lexicon` and `an_at_uri_names_the_did_not_the_handle` stay as they are; six are new. Replace the head of `mod tests` — everything from `#[cfg(test)]` down to the first `#[test]` — with:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use brolly_store::resources::Kind;
    use oxigraph::model::{GraphNameRef, NamedNodeRef, NamedOrBlankNodeRef, TermRef};
    use serde_json::json;

    const DID: &str = "did:plc:aaaaaaaaaaaaaaaaaaaaaaaa";
    const ROOT: &str = "https://alice.brolly.test/~/";
    const WEBID: &str = "https://alice.brolly.test/profile#me";
    const PROFILE: &str = "https://alice.brolly.test/profile";

    /// A pod with a storage root: `put` writes nothing under none.
    fn store() -> (tempfile::TempDir, std::sync::Arc<Pod>) {
        let dir = tempfile::tempdir().unwrap();
        let manager = brolly_store::StoreManager::open(dir.path(), 4, 60).unwrap();
        let store = manager.pod(uuid::Uuid::new_v4()).unwrap();
        store.write(|w| w.create_root(ROOT)).unwrap();
        (dir, store)
    }

    fn resource(collection: &str, rkey: &str) -> String {
        resource_iri(ROOT, collection, rkey)
    }

    /// Ingest in one write, as `xrpc.rs` does.
    fn put(store: &Pod, record: &Value, resource: &str) -> Result<usize, IngestError> {
        in_one_write(store, |w| ingest(w, record, resource, WEBID, PROFILE))
    }

    /// Is this exact IRI-valued triple in `graph`?
    fn holds(store: &Pod, s: &str, p: &str, o: &str, graph: &str) -> bool {
        store
            .read_store()
            .quads_for_pattern(
                Some(NamedOrBlankNodeRef::NamedNode(NamedNodeRef::new_unchecked(s))),
                Some(NamedNodeRef::new_unchecked(p)),
                Some(TermRef::NamedNode(NamedNodeRef::new_unchecked(o))),
                Some(GraphNameRef::NamedNode(NamedNodeRef::new_unchecked(graph))),
            )
            .next()
            .is_some()
    }

    fn acl(term: &str) -> String {
        format!("{}{term}", vocab::ACL)
    }

```

Then, in the seven moved tests, mechanically:
- every `at_uri(DID, c, r)` that names where a record is written or read becomes `resource(c, r)` (`an_unmapped_lexicon_ingests_without_a_mapping`, `two_lexicons_sharing_a_field_name_do_not_collide` — rename its `bsky_uri`/`doc_uri` to `bsky`/`doc` —, `nested_structure_survives_verbatim`, `a_record_without_a_type_is_refused`, `a_mapped_type_also_asserts_onto_the_webid`, `an_unmapped_type_asserts_nothing_canonical_and_that_is_fine`, `each_record_lands_in_its_own_graph`);
- `a_record_without_a_type_is_refused` gains, after its `assert!`: `assert_eq!(store.read_store().meta(&uri).unwrap(), None);` (refused before anything is written);
- `each_record_lands_in_its_own_graph` gains, after its two reads (its comment becomes "So a delete clears exactly one record — and each is a member of its collection container, which lists both (H1)."):
  ```rust
        assert_eq!(
            store.read_store().members(&format!("{ROOT}app.bsky.feed.post/")).unwrap(),
            vec![first, second]
        );
  ```

Append the six new tests at the end of `mod tests`:

```rust
    #[test]
    fn a_record_is_a_resource_and_no_at_graph() {
        let (_dir, store) = store();
        let record = json!({"$type": "app.bsky.feed.post", "text": "hi"});
        let uri = resource("app.bsky.feed.post", "3kaaa");
        put(&store, &record, &uri).unwrap();

        let meta = store.read_store().meta(&uri).unwrap().expect("recorded as a resource");
        assert_eq!(meta.kind, Kind::RdfSource);
        assert_eq!(read(&store.read_store(), &at_uri(DID, "app.bsky.feed.post", "3kaaa")), None);
    }

    #[test]
    fn an_update_replaces_the_resource_under_a_new_version() {
        let (_dir, store) = store();
        let uri = resource("app.bsky.feed.post", "3kaaa");
        put(&store, &json!({"$type": "app.bsky.feed.post", "text": "old", "gone": true}), &uri).unwrap();
        let before = store.read_store().meta(&uri).unwrap().unwrap().version;

        let replacement = json!({"$type": "app.bsky.feed.post", "text": "new"});
        put(&store, &replacement, &uri).unwrap();
        assert_eq!(read(&store.read_store(), &uri), Some(replacement), "replaced, not merged");
        assert_ne!(store.read_store().meta(&uri).unwrap().unwrap().version, before);
    }

    #[test]
    fn a_new_collection_gets_an_owner_grant_and_a_public_read_once() {
        let (_dir, store) = store();
        let container = format!("{ROOT}app.bsky.feed.post/");
        let acl_iri = format!("{container}.acl");
        put(&store, &json!({"$type": "app.bsky.feed.post", "text": "one"}), &resource("app.bsky.feed.post", "3kaaa")).unwrap();

        let meta = store.read_store().meta(&acl_iri).unwrap().expect("the collection's ACL");
        assert_eq!(meta.kind, Kind::Auxiliary);
        let owner = format!("{acl_iri}#owner");
        let public = format!("{acl_iri}#public");
        assert!(holds(&store, &owner, &acl("agent"), WEBID, &acl_iri));
        for mode in ["Read", "Write", "Control"] {
            assert!(holds(&store, &owner, &acl("mode"), &acl(mode), &acl_iri), "{mode}");
        }
        assert!(holds(&store, &public, &acl("agentClass"), vocab::FOAF_AGENT, &acl_iri));
        assert!(holds(&store, &public, &acl("mode"), &acl("Read"), &acl_iri));
        assert!(!holds(&store, &public, &acl("mode"), &acl("Write"), &acl_iri));
        for auth in [&owner, &public] {
            assert!(holds(&store, auth, &acl("accessTo"), &container, &acl_iri));
            assert!(holds(&store, auth, &acl("default"), &container, &acl_iri));
        }

        // A second record leaves the ACL alone: created once (Decision E).
        put(&store, &json!({"$type": "app.bsky.feed.post", "text": "two"}), &resource("app.bsky.feed.post", "3kbbb")).unwrap();
        assert_eq!(store.read_store().meta(&acl_iri).unwrap().unwrap().version, meta.version);
    }

    #[test]
    fn a_container_that_already_existed_keeps_its_own_acl_or_none() {
        // The member made the folder first: brolly adds no ACL to it.
        let (_dir, store) = store();
        store
            .write(|w| w.put(&format!("{ROOT}com.example.notes/mine"), Content::Rdf(&[])))
            .unwrap();
        put(&store, &json!({"$type": "com.example.notes", "x": 1}), &resource("com.example.notes", "3kaaa")).unwrap();
        assert_eq!(store.read_store().meta(&format!("{ROOT}com.example.notes/.acl")).unwrap(), None);

        // The member rewrote the ACL brolly made: the next write keeps theirs.
        put(&store, &json!({"$type": "app.bsky.feed.post", "text": "one"}), &resource("app.bsky.feed.post", "3kaaa")).unwrap();
        let acl_iri = format!("{ROOT}app.bsky.feed.post/.acl");
        let theirs: Vec<Quad> = collection_acl(&format!("{ROOT}app.bsky.feed.post/"), WEBID)
            .into_iter()
            .filter(|q| q.subject.to_string().contains("#owner"))
            .collect();
        store.write(|w| w.put(&acl_iri, Content::Auxiliary(&theirs))).unwrap();
        put(&store, &json!({"$type": "app.bsky.feed.post", "text": "two"}), &resource("app.bsky.feed.post", "3kbbb")).unwrap();
        assert!(!holds(&store, &format!("{acl_iri}#public"), &acl("agentClass"), vocab::FOAF_AGENT, &acl_iri));
    }

    #[test]
    fn write_resource_asserts_nothing_canonical() {
        // H7's entry point: the resource and the ACL rule, never the WebID.
        let (_dir, store) = store();
        let record = json!({"$type": "app.bsky.actor.profile", "displayName": "From the repo"});
        let uri = resource("app.bsky.actor.profile", "self");
        in_one_write(&store, |w| write_resource(w, &record, &uri, WEBID)).unwrap();
        assert_eq!(read(&store.read_store(), &uri), Some(record));
        assert_eq!(
            brolly_store::collection::literal_in(&store.read_store(), WEBID, vocab::FOAF_NAME, PROFILE),
            None
        );
    }

    #[test]
    fn a_failed_ingest_commits_nothing_it_did_before_failing() {
        // H3 depends on it: a record put whose ACL put then failed must not
        // commit, or the container exists without its ACL for good. The ACL
        // put cannot be made to fail through the public API (its IRI, kind
        // and graph are all derived, and valid, by construction), so this
        // pins the mechanism every ingest goes through: a put, then an error.
        let (_dir, store) = store();
        let uri = resource("app.bsky.feed.post", "3kaaa");
        let refused = in_one_write(&store, |w| {
            w.put(&uri, Content::Rdf(&[]))?;
            Err::<(), _>(IngestError::NoType)
        });
        assert!(matches!(refused, Err(IngestError::NoType)), "the caller sees its own error");
        assert_eq!(store.read_store().meta(&uri).unwrap(), None, "the put was rolled back");
        assert_eq!(store.read_store().meta(&format!("{ROOT}app.bsky.feed.post/")).unwrap(), None);
    }
}
```

- [ ] **Step 2: Run them to verify they fail**

Run: `cargo test -p brolly-atproto --lib ingest > /tmp/t.log 2>&1; echo exit=$?; grep -E "^error" /tmp/t.log | head -5`
Expected: `exit=101`, compile errors: `resource_iri`, `write_resource`, `collection_acl` and `in_one_write` not found.

- [ ] **Step 3: Implement `ingest.rs`**

Replace everything above `#[cfg(test)]` in `adapters/atproto/src/ingest.rs` with:

```rust
//! Records into the pod: each record **is** a resource, faithful always,
//! canonical where the type is mapped.
//!
//! This is D7's two layers at the ATProtocol edge, and the reason **any**
//! lexicon can be ingested without anyone writing a mapping first.
//!
//! * **Faithful** quads use predicates derived from the record's own `$type`
//!   (`at://app.bsky.feed.post#text`), so every lexicon gets its own term
//!   space. The predecessor flattened all of them into
//!   `urn:atproto:field:text`, which silently merged `app.bsky.feed.post#text`
//!   with `site.standard.doc#text` — two unrelated lexicons writing over each
//!   other in one pod. They are the content of the resource
//!   `{root}{collection}/{rkey}` (ADR 0022; stage 4b, H1): `at://{did}/{c}/{r}`
//!   maps to it by the identity function on `{c}/{r}`, so a Solid app reads,
//!   lists and governs records like any other document.
//! * **Canonical** triples are asserted onto the member's WebID for the handful
//!   of types in the mapping table (D8), so a profile written through
//!   ATProtocol lands on the same node the Solid and ActivityPub writers use.
//!
//! Unmapped is the normal case, not an error. Most of the network is lexicons
//! we have never seen, and the point of the faithful layer is that they cost
//! nothing to accept.

use brolly_domain::{canonical, faithful, vocab};
use brolly_store::StoreError;
use brolly_store::resources::{Content, Pod, PodRead, PodWrite};
use oxigraph::model::{NamedNode, Quad};
use serde_json::Value;

#[derive(Debug)]
pub enum IngestError {
    /// A record with no `$type` cannot name its own term space, so its fields
    /// have nowhere to land that would not collide with another lexicon's.
    NoType,
    /// The IRI is not `{root}{collection}/{rkey}`: nothing above it to be its
    /// collection container.
    NotARecordResource(String),
    Encode(faithful::FaithfulError),
    Store(StoreError),
}

impl std::fmt::Display for IngestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IngestError::NoType => write!(f, "record has no $type"),
            IngestError::NotARecordResource(r) => write!(f, "{r} is not a record's resource"),
            IngestError::Encode(e) => write!(f, "encode: {e}"),
            IngestError::Store(e) => write!(f, "store: {e}"),
        }
    }
}

impl std::error::Error for IngestError {}

impl From<faithful::FaithfulError> for IngestError {
    fn from(e: faithful::FaithfulError) -> Self {
        IngestError::Encode(e)
    }
}

impl From<StoreError> for IngestError {
    fn from(e: StoreError) -> Self {
        IngestError::Store(e)
    }
}

/// Run `f` in one pod write that commits **only if `f` succeeds**, and give
/// back `f`'s own error.
///
/// `Pod::write` commits whenever its closure returns `Ok`, so a closure that
/// returned `Ok(ingest(…))` committed whatever `ingest` had done before it
/// failed — a record put without its new container's ACL, after which the ACL
/// is never created (the container exists). Every ingest goes through here:
/// the error aborts the transaction, and the caller still sees which
/// `IngestError` it was.
pub fn in_one_write<T>(
    pod: &Pod,
    f: impl FnOnce(&mut PodWrite<'_>) -> Result<T, IngestError>,
) -> Result<T, IngestError> {
    let mut refused = None;
    let written = pod.write(|w| {
        f(w).map_err(|e| {
            let abort = StoreError::Invalid(e.to_string());
            refused = Some(e);
            abort
        })
    });
    match (written, refused) {
        (Ok(value), _) => Ok(value),
        (Err(_), Some(e)) => Err(e),
        (Err(e), None) => Err(IngestError::Store(e)),
    }
}

/// The AT-URI naming a record on the wire: `at://<did>/<collection>/<rkey>`.
///
/// **The DID, not the handle** (D11): handles are rented and change, and an
/// AT-URI built on one stops resolving the moment its owner renames. Every wire
/// format gets `did:plc:` from the first commit so there is no migration later.
/// Nothing in the pod is named by it any more (stage 4b, H1).
pub fn at_uri(did: &str, collection: &str, rkey: &str) -> String {
    format!("at://{did}/{collection}/{rkey}")
}

/// The resource a record is: `{root}{collection}/{rkey}` (ADR 0022; stage 4b,
/// H1). `root` is the member's storage root, ending in `/`.
pub fn resource_iri(root: &str, collection: &str, rkey: &str) -> String {
    format!("{root}{collection}/{rkey}")
}

/// The record type, which is also its term space.
pub fn record_type(record: &Value) -> Option<&str> {
    record.get("$type")?.as_str()
}

/// The collection container holding `resource`: everything up to its last `/`.
fn container_of(resource: &str) -> Result<&str, IngestError> {
    resource
        .rfind('/')
        .map(|cut| resource.split_at(cut + 1).0)
        .filter(|container| container.len() < resource.len())
        .ok_or_else(|| IngestError::NotARecordResource(resource.to_string()))
}

/// Write a record into the pod as its resource, with the canonical triples.
///
/// Returns the number of quads stored.
///
/// The two layers land in **different graphs**, and that separation is the
/// whole of D8 working:
///
/// * Faithful quads are the resource `resource`'s content ([`write_resource`]),
///   so a delete removes exactly one record and a Solid app can GET it.
/// * Canonical quads go in the member's **profile document** graph, asserted
///   onto their WebID — because that is where `profile::read` looks, and
///   `profile::read` is what the ActivityPub actor builder and the Mastodon
///   account projection both call.
pub fn ingest(
    w: &mut PodWrite<'_>,
    record: &Value,
    resource: &str,
    webid: &str,
    profile_document: &str,
) -> Result<usize, IngestError> {
    let stored = write_resource(w, record, resource, webid)?;
    let lexicon = record_type(record).ok_or(IngestError::NoType)?;
    // Canonical: only for mapped types, onto the WebID, in the profile
    // document — a *shared* node in the graph every protocol already reads,
    // outside the storage root.
    let canonical = canonical::assert_onto(
        record,
        lexicon,
        &NamedNode::new_unchecked(webid),
        &NamedNode::new_unchecked(profile_document),
    );
    w.insert(&canonical)?;
    Ok(stored + canonical.len())
}

/// Put a record's faithful encoding as the resource `resource` — and, when
/// its collection container is new, the container's ACL (stage 4b, H1, H3).
/// No canonical triples: what `brolly-admin atproto resync` writes (H7),
/// which must not re-assert a profile onto a WebID the member has since
/// changed.
///
/// `put` replaces the content, records the kind, a new modified time and
/// version, and creates `{root}{collection}/` and its containment if missing.
/// A `.acl`/`.meta` the member made for the record is untouched.
///
/// The ACL rule: if the container did not exist before this write, put
/// [`collection_acl`] beside it. An existing container keeps whatever ACL it
/// has, or none; brolly never rewrites an ACL (Decision E).
pub fn write_resource(
    w: &mut PodWrite<'_>,
    record: &Value,
    resource: &str,
    webid: &str,
) -> Result<usize, IngestError> {
    let lexicon = record_type(record).ok_or(IngestError::NoType)?;
    let container = container_of(resource)?;
    let new_collection = w.meta(container)?.is_none();
    let (subject, graph) = faithful::resource_nodes(resource);
    let quads = faithful::encode(record, &subject, &graph, lexicon)?;
    w.put(resource, Content::Rdf(&quads))?;
    if new_collection {
        let acl = format!("{container}.acl");
        w.put(&acl, Content::Auxiliary(&collection_acl(container, webid)))?;
    }
    Ok(quads.len())
}

/// A new collection container's ACL (stage 4b, H3): the owner may read, write
/// and control; anyone may read. Both grants carry `acl:accessTo` and
/// `acl:default`, so they reach every record. The owner grant must be here:
/// WAC's closest ACL governs alone (`authz/src/wac.rs`). Absolute IRIs, in
/// the graph `{container}.acl`.
pub fn collection_acl(container: &str, webid: &str) -> Vec<Quad> {
    let acl = format!("{container}.acl");
    let graph = NamedNode::new_unchecked(acl.as_str());
    let term = |local: &str| NamedNode::new_unchecked(format!("{}{local}", vocab::ACL));
    let mut quads = Vec::new();
    for (name, who, agent, modes) in [
        ("owner", "agent", webid, &["Read", "Write", "Control"][..]),
        ("public", "agentClass", vocab::FOAF_AGENT, &["Read"][..]),
    ] {
        let auth = NamedNode::new_unchecked(format!("{acl}#{name}"));
        let mut add = |predicate: NamedNode, object: NamedNode| {
            quads.push(Quad::new(auth.clone(), predicate, object, graph.clone()));
        };
        add(NamedNode::new_unchecked(vocab::RDF_TYPE), term("Authorization"));
        add(term(who), NamedNode::new_unchecked(agent));
        add(term("accessTo"), NamedNode::new_unchecked(container));
        add(term("default"), NamedNode::new_unchecked(container));
        for &mode in modes {
            add(term("mode"), term(mode));
        }
    }
    quads
}

/// Read a record back out of the pod, as the wire format it arrived in.
pub fn read(store: &impl PodRead, resource: &str) -> Option<Value> {
    brolly_store::collection::read_record(store, resource)
}
```

- [ ] **Step 4: Run the adapter tests — the server does not build yet**

Run: `cargo test -p brolly-atproto --lib ingest > /tmp/t.log 2>&1; echo exit=$?; grep -E "test result|FAILED|^error" /tmp/t.log | head`
Expected: `exit=0`, 15 passed. `cargo build -p brolly-server > /tmp/b.log 2>&1; echo exit=$?` still succeeds (the signature's types did not change), but `ingest_written` now writes under the AT-URI as if it were a resource, which `put` refuses (`NotUnderRoot`) — logged, so the server tests' pod assertions fail until Step 6.

- [ ] **Step 5: Write the failing server tests**

In `server/tests/xrpc.rs`, extend the imports:

```rust
use brolly_domain::syntax::{self, ReadFormat};
use brolly_store::resources::PodRead;
use oxigraph::model::{GraphName, GraphNameRef, NamedNodeRef};
```

Add these helpers beside `record_value` (Task 1.3):

```rust
/// The resource a record is, in alice's pod (stage 4b, H1).
fn resource(collection: &str, rkey: &str) -> String {
    brolly_atproto::ingest::resource_iri(
        &brolly_identity::routing::storage_root("alice", BASE),
        collection,
        rkey,
    )
}

/// That resource's path on alice's host.
fn path_of(collection: &str, rkey: &str) -> String {
    format!("/~/{collection}/{rkey}")
}

/// `createRecord` as alice, asserting it landed.
async fn create(h: &Harness, cookie: &str, collection: &str, rkey: &str, record: serde_json::Value) -> Reply {
    let r = post_json(
        h,
        "/xrpc/com.atproto.repo.createRecord",
        json!({"collection": collection, "rkey": rkey, "record": record}),
        Some(cookie),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    r
}

/// A request to alice's pod — as `cookie`, or anonymously — with extra
/// headers and an optional typed body.
async fn pod_request(
    h: &Harness,
    method: &str,
    path: &str,
    cookie: Option<&str>,
    headers: &[(&str, &str)],
    body: Option<(&str, &str)>,
) -> Reply {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, format!("alice.{BASE}"));
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    if let Some((content_type, _)) = body {
        request = request.header(header::CONTENT_TYPE, content_type);
    }
    let body = body.map_or(Body::empty(), |(_, text)| Body::from(text.to_string()));
    send(h, request.body(body).unwrap()).await
}

/// What a Solid client with no credentials reads at `path` as Turtle,
/// parsed and decoded back to the record's JSON.
async fn served_record(h: &Harness, path: &str) -> serde_json::Value {
    let r = pod_request(h, "GET", path, None, &[("accept", "text/turtle")], None).await;
    assert_eq!(r.status, StatusCode::OK, "{path}: {}", r.text());
    let iri = format!("https://alice.{BASE}{path}");
    let quads = syntax::parse(&r.body, ReadFormat::Turtle, &iri).unwrap();
    brolly_domain::faithful::decode(&quads, &brolly_domain::faithful::resource_nodes(&iri).0).unwrap()
}

/// An ACL granting alice everything on a container and nobody anything else.
const OWNER_ONLY_ACL: &str = "@prefix acl: <http://www.w3.org/ns/auth/acl#> .
<#owner> a acl:Authorization ;
    acl:agent <https://alice.brolly.test/profile#me> ;
    acl:accessTo <./> ; acl:default <./> ;
    acl:mode acl:Read, acl:Write, acl:Control .";

/// A record exercising every corner of the data model the faithful layer
/// must carry (stage 4b, H4's fidelity requirement).
fn a_hard_record() -> serde_json::Value {
    const CID: &str = "bafkreig7fderwgqduywg2x3jlygcgszsozt4xcctjkykzkdxvxdvhxrdvy";
    json!({
        "$type": "com.example.thing",
        "link": {"$link": CID},
        "bytes": {"$bytes": "aGVsbG8gd29ybGQ"},
        "image": {"$type": "blob", "ref": {"$link": CID}, "mimeType": "image/png", "size": 1234},
        "nested": [[1, [2, []]], {"a": {"b": [{}]}}],
        "ключ": "значение ☂",
        "with space": "and #hash",
        "max": i64::MAX,
        "min": i64::MIN,
        "flag": false,
        "nothing": null,
    })
}
```

Move the four tests onto the resource (spec, Testing; none weakened):

- `a_write_lands_in_both_the_repo_and_the_pod`: replace its last block with
  ```rust
    // And in the pod, as the resource the record is (stage 4b, H1) — and
    // nowhere under its AT-URI.
    let pod = h.stores.pod(user_id).unwrap();
    let stored = brolly_atproto::ingest::read(&pod.read_store(), &resource("app.bsky.feed.post", "3kaaaaaaaaaaa"))
        .expect("the pod copy");
    assert_eq!(stored["text"], "in both places");
    let uri = created.json()["uri"].as_str().unwrap().to_string();
    assert_eq!(brolly_atproto::ingest::read(&pod.read_store(), &uri), None);
  ```
- `an_unmapped_lexicon_writes_through_xrpc_too`: `&uri` → `&resource("site.standard.doc", "3kbbbbbbbbbbb")`; drop the `uri` binding.
- `a_record_without_a_type_is_given_its_collection`: `&uri` → `&resource("app.bsky.feed.post", "3kccccccccccc")`; drop the `uri` binding.
- `the_pod_copy_is_what_was_committed_not_the_request`: `&uri` → `&resource("com.example.thing", "3kaaaaaaaaaab")`; drop the `uri` binding.

Move Task 1.3's race onto the resource: in `racing_puts_leave_the_pod_copy_equal_to_the_repo`, change `let (user_id, cookie)` to `let (_, cookie)` and replace the `uri`/`pod`/`assert_eq!` block with
`assert_eq!(served_record(&h, &path_of("app.bsky.feed.post", &rkey)).await, value, "round {round}: the resource is not the record the repo kept");`

Then append the new tests:

```rust
#[tokio::test]
async fn racing_creates_and_deletes_leave_the_resource_equal_to_the_repo() {
    // H6 with H2: whichever order a create and a delete of one rkey commit
    // in, the resource ends as getRecord says — present and equal, or gone.
    let h = harness().await;
    let (_, cookie) = a_member(&h, "alice").await;
    for round in 0..10u64 {
        let rkey = tid(round);
        let _ = tokio::join!(
            post_json(
                &h,
                "/xrpc/com.atproto.repo.createRecord",
                json!({"collection": "app.bsky.feed.post", "rkey": &rkey, "record": post("racing")}),
                Some(&cookie),
            ),
            post_json(
                &h,
                "/xrpc/com.atproto.repo.deleteRecord",
                json!({"collection": "app.bsky.feed.post", "rkey": &rkey}),
                Some(&cookie),
            ),
        );
        let path = path_of("app.bsky.feed.post", &rkey);
        let in_repo = get(
            &h,
            &format!("/xrpc/com.atproto.repo.getRecord?repo=alice.{BASE}&collection=app.bsky.feed.post&rkey={rkey}"),
        )
        .await;
        if in_repo.status == StatusCode::OK {
            assert_eq!(served_record(&h, &path).await, in_repo.json()["value"], "round {round}");
        } else {
            let served = pod_request(&h, "GET", &path, None, &[], None).await;
            assert_eq!(served.status, StatusCode::NOT_FOUND, "round {round}: a deleted post is still served");
        }
    }
}

#[tokio::test]
async fn a_post_is_a_public_resource_in_a_public_collection() {
    let h = harness().await;
    let (_, cookie) = a_member(&h, "alice").await;
    create(&h, &cookie, "app.bsky.feed.post", &tid(1), post("hello, Solid")).await;
    let path = path_of("app.bsky.feed.post", &tid(1));

    // GETtable with no credentials, as Turtle that decodes to getRecord's value.
    assert_eq!(served_record(&h, &path).await, record_value(&h, "app.bsky.feed.post", &tid(1)).await);

    // The collection container lists it, unauthenticated.
    let listing = pod_request(&h, "GET", "/~/app.bsky.feed.post/", None, &[("accept", "text/turtle")], None).await;
    assert_eq!(listing.status, StatusCode::OK, "{}", listing.text());
    assert!(listing.text().contains(&resource("app.bsky.feed.post", &tid(1))), "{}", listing.text());

    // Read is all the public gets.
    let doc = Some(("text/turtle", "<> <https://example.org/p> \"x\" ."));
    for (method, target, body) in [
        ("PUT", path.as_str(), doc),
        ("DELETE", path.as_str(), None),
        ("POST", "/~/app.bsky.feed.post/", doc),
        ("PUT", "/~/app.bsky.feed.post/.acl", doc),
    ] {
        let r = pod_request(&h, method, target, None, &[], body).await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "anonymous {method} {target}: {}", r.text());
    }
    // The storage root stays private.
    let root = pod_request(&h, "GET", "/~/", None, &[], None).await;
    assert_eq!(root.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn put_record_over_an_existing_rkey_replaces_the_resource() {
    let h = harness().await;
    let (_, cookie) = a_member(&h, "alice").await;
    create(&h, &cookie, "app.bsky.feed.post", &tid(1), post("first")).await;
    let path = path_of("app.bsky.feed.post", &tid(1));
    let first = pod_request(&h, "GET", &path, None, &[], None).await;

    let put = post_json(
        &h,
        "/xrpc/com.atproto.repo.putRecord",
        json!({"collection": "app.bsky.feed.post", "rkey": tid(1), "record": post("second")}),
        Some(&cookie),
    )
    .await;
    assert_eq!(put.status, StatusCode::OK, "{}", put.text());

    let second = pod_request(&h, "GET", &path, None, &[], None).await;
    assert_ne!(first.header("etag"), second.header("etag"), "a new version, a new ETag");
    assert_eq!(served_record(&h, &path).await["text"], "second");
}

#[tokio::test]
async fn deleting_a_record_deletes_its_resource() {
    let h = harness().await;
    let (_, cookie) = a_member(&h, "alice").await;
    for n in 1..=3 {
        create(&h, &cookie, "app.bsky.feed.post", &tid(n), post("doomed")).await;
    }

    let r = post_json(&h, "/xrpc/com.atproto.repo.deleteRecord",
        json!({"collection": "app.bsky.feed.post", "rkey": tid(1)}), Some(&cookie)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    let gone = pod_request(&h, "GET", &path_of("app.bsky.feed.post", &tid(1)), None, &[], None).await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);

    let r = post_json(&h, "/xrpc/com.atproto.repo.applyWrites", json!({"writes": [
        {"$type": "com.atproto.repo.applyWrites#delete", "collection": "app.bsky.feed.post", "rkey": tid(2)},
    ]}), Some(&cookie)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    let gone = pod_request(&h, "GET", &path_of("app.bsky.feed.post", &tid(2)), None, &[], None).await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);

    // Already deleted over Solid: the repo delete still succeeds (H2).
    let r = pod_request(&h, "DELETE", &path_of("app.bsky.feed.post", &tid(3)), Some(&cookie), &[], None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.text());
    let r = post_json(&h, "/xrpc/com.atproto.repo.deleteRecord",
        json!({"collection": "app.bsky.feed.post", "rkey": tid(3)}), Some(&cookie)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());

    // The emptied container stays.
    let container = pod_request(&h, "GET", "/~/app.bsky.feed.post/", Some(&cookie), &[], None).await;
    assert_eq!(container.status, StatusCode::OK);
}

#[tokio::test]
async fn a_container_the_member_made_first_keeps_their_acl() {
    let h = harness().await;
    let (_, cookie) = a_member(&h, "alice").await;
    let doc = Some(("text/turtle", "<> <https://example.org/p> \"mine\" ."));
    let r = pod_request(&h, "PUT", "/~/com.example.thing/mine", Some(&cookie), &[], doc).await;
    assert!(r.status.is_success(), "{}", r.text());
    let r = pod_request(&h, "PUT", "/~/com.example.thing/.acl", Some(&cookie), &[],
        Some(("text/turtle", OWNER_ONLY_ACL))).await;
    assert!(r.status.is_success(), "{}", r.text());

    create(&h, &cookie, "com.example.thing", &tid(1), json!({"$type": "com.example.thing", "x": 1})).await;
    let r = pod_request(&h, "GET", &path_of("com.example.thing", &tid(1)), None, &[], None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "the member's private ACL governs");
    let acl = pod_request(&h, "GET", "/~/com.example.thing/.acl", Some(&cookie), &[], None).await;
    assert!(!acl.text().contains("agentClass"), "{}", acl.text());
}

#[tokio::test]
async fn a_members_edit_to_brollys_acl_survives_the_next_write() {
    let h = harness().await;
    let (_, cookie) = a_member(&h, "alice").await;
    create(&h, &cookie, "app.bsky.feed.post", &tid(1), post("public at first")).await;
    let r = pod_request(&h, "GET", &path_of("app.bsky.feed.post", &tid(1)), None, &[], None).await;
    assert_eq!(r.status, StatusCode::OK);

    let r = pod_request(&h, "PUT", "/~/app.bsky.feed.post/.acl", Some(&cookie), &[],
        Some(("text/turtle", OWNER_ONLY_ACL))).await;
    assert!(r.status.is_success(), "{}", r.text());
    create(&h, &cookie, "app.bsky.feed.post", &tid(2), post("after the edit")).await;

    let r = pod_request(&h, "GET", &path_of("app.bsky.feed.post", &tid(2)), None, &[], None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "brolly never rewrites an ACL (Decision E)");
}

#[tokio::test]
async fn an_emptied_and_deleted_collection_comes_back_public() {
    let h = harness().await;
    let (_, cookie) = a_member(&h, "alice").await;
    create(&h, &cookie, "com.example.gone", &tid(1), json!({"$type": "com.example.gone", "x": 1})).await;
    let r = post_json(&h, "/xrpc/com.atproto.repo.deleteRecord",
        json!({"collection": "com.example.gone", "rkey": tid(1)}), Some(&cookie)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    let r = pod_request(&h, "DELETE", "/~/com.example.gone/", Some(&cookie), &[], None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.text());

    create(&h, &cookie, "com.example.gone", &tid(2), json!({"$type": "com.example.gone", "x": 2})).await;
    let r = pod_request(&h, "GET", &path_of("com.example.gone", &tid(2)), None, &[], None).await;
    assert_eq!(r.status, StatusCode::OK, "a fresh public ACL with the fresh container");
}

#[tokio::test]
async fn an_rkey_with_a_colon_and_a_tilde_is_one_resource_however_it_is_spelled() {
    // H5: the rkey grammar allows `:` and `~`; both are path characters.
    let h = harness().await;
    let (_, cookie) = a_member(&h, "alice").await;
    create(&h, &cookie, "com.example.thing", "a:b~c", json!({"$type": "com.example.thing", "x": 1})).await;
    let raw = pod_request(&h, "GET", "/~/com.example.thing/a:b~c", None, &[("accept", "text/turtle")], None).await;
    let encoded = pod_request(&h, "GET", "/~/com.example.thing/a%3Ab%7Ec", None, &[("accept", "text/turtle")], None).await;
    assert_eq!(raw.status, StatusCode::OK, "{}", raw.text());
    assert_eq!(encoded.status, StatusCode::OK, "{}", encoded.text());
    assert_eq!(raw.body, encoded.body);
    assert_eq!(served_record(&h, "/~/com.example.thing/a:b~c").await, record_value(&h, "com.example.thing", "a:b~c").await);
}

#[tokio::test]
async fn a_collection_named_like_an_auxiliary_suffix_is_an_ordinary_container() {
    // H5: `com.example.meta` is an NSID, and `/~/com.example.meta/` a container.
    let h = harness().await;
    let (_, cookie) = a_member(&h, "alice").await;
    create(&h, &cookie, "com.example.meta", &tid(1), json!({"$type": "com.example.meta", "x": 1})).await;
    let listing = pod_request(&h, "GET", "/~/com.example.meta/", None, &[("accept", "text/turtle")], None).await;
    assert_eq!(listing.status, StatusCode::OK, "{}", listing.text());
    assert!(listing.text().contains(&tid(1)));
    let path = path_of("com.example.meta", &tid(1));
    assert_eq!(served_record(&h, &path).await, record_value(&h, "com.example.meta", &tid(1)).await);

    let r = post_json(&h, "/xrpc/com.atproto.repo.deleteRecord",
        json!({"collection": "com.example.meta", "rkey": tid(1)}), Some(&cookie)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    assert_eq!(pod_request(&h, "GET", &path, None, &[], None).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_crafted_field_name_serves_as_exactly_its_own_triples() {
    // H0, over the wire: the served Turtle of a record with hostile keys
    // parses to the triples stored, and to nothing the member never wrote.
    let h = harness().await;
    let (user_id, cookie) = a_member(&h, "alice").await;
    let mut record = serde_json::Map::new();
    record.insert("$type".into(), json!("com.example.thing"));
    record.insert(
        "x> <https://evil.example/p> \"injected\" .\n<https://alice.brolly.test/~/x> <at://com.example.thing#y".into(),
        json!("v"),
    );
    for key in ["\u{85}", "\u{E000}", "\u{FDD0}", "\u{FFFE}", "a\nb", "#", "%", ">"] {
        record.insert(key.into(), json!(key));
    }
    create(&h, &cookie, "com.example.thing", &tid(1), serde_json::Value::Object(record)).await;

    let path = path_of("com.example.thing", &tid(1));
    let iri = resource("com.example.thing", &tid(1));
    let served = pod_request(&h, "GET", &path, None, &[("accept", "text/turtle")], None).await;
    assert_eq!(served.status, StatusCode::OK, "{}", served.text());
    let parsed = syntax::parse(&served.body, ReadFormat::Turtle, &iri).unwrap();
    let stored = h
        .stores
        .pod(user_id)
        .unwrap()
        .read_store()
        .quads_for_pattern(None, None, None, Some(GraphNameRef::NamedNode(NamedNodeRef::new_unchecked(&iri))))
        .count();
    assert_eq!(parsed.len(), stored);
    assert!(parsed.iter().all(|q| q.predicate.as_str() != "https://evil.example/p"));
    assert_eq!(served_record(&h, &path).await, record_value(&h, "com.example.thing", &tid(1)).await);
}

#[tokio::test]
async fn a_hard_record_reads_back_through_turtle_as_get_record_answers() {
    // H4's fidelity requirement, the Turtle half (the JSON half is Task 3.2).
    let h = harness().await;
    let (_, cookie) = a_member(&h, "alice").await;
    create(&h, &cookie, "com.example.thing", &tid(1), a_hard_record()).await;
    assert_eq!(
        served_record(&h, &path_of("com.example.thing", &tid(1))).await,
        record_value(&h, "com.example.thing", &tid(1)).await
    );
}

#[tokio::test]
async fn no_graph_is_named_at_after_xrpc_writes() {
    // Behavioural, not a grep: nothing writes an `at://` graph any more.
    let h = harness().await;
    let (user_id, cookie) = a_member(&h, "alice").await;
    create(&h, &cookie, "app.bsky.feed.post", &tid(1), post("one")).await;
    create(&h, &cookie, "app.bsky.actor.profile", "self",
        json!({"$type": "app.bsky.actor.profile", "displayName": "Alice"})).await;
    let r = post_json(&h, "/xrpc/com.atproto.repo.applyWrites", json!({"writes": [
        {"$type": "com.atproto.repo.applyWrites#create", "collection": "com.example.thing", "value": {"x": 1}},
        {"$type": "com.atproto.repo.applyWrites#update", "collection": "app.bsky.feed.post", "rkey": tid(1), "value": post("two")},
    ]}), Some(&cookie)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    let r = post_json(&h, "/xrpc/com.atproto.repo.deleteRecord",
        json!({"collection": "app.bsky.feed.post", "rkey": tid(1)}), Some(&cookie)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());

    let pod = h.stores.pod(user_id).unwrap();
    let at_graphs: std::collections::BTreeSet<String> = pod
        .read_store()
        .quads_for_pattern(None, None, None, None)
        .filter_map(Result::ok)
        .filter_map(|q| match q.graph_name {
            GraphName::NamedNode(g) if g.as_str().starts_with("at://") => Some(g.into_string()),
            _ => None,
        })
        .collect();
    assert!(at_graphs.is_empty(), "{at_graphs:?}");
}
```

- [ ] **Step 6: Implement `ingest_written` and the harmonization call sites**

In `server/src/xrpc.rs`, replace `ingest_written` (doc comment included) with:

```rust
/// And into the pod: each op is its resource, `/~/{collection}/{rkey}`
/// (stage 4b, H1–H3).
///
/// A create or update puts the committed record (stage 4a, H1) as the
/// resource — with the collection's ACL if its container is new, and the
/// canonical triples in the profile document; a delete removes the resource,
/// its own `.acl`/`.meta` and its containment, and a resource the member
/// already deleted over Solid is no error. One `pod.write` per op. Best
/// effort until part c: the repo is what the network syncs, so a failure is
/// logged, and `brolly-admin atproto resync` repairs it (H7).
async fn ingest_written(state: &AppState, user: &User, ops: &[brolly_atproto::repo::AppliedOp]) {
    let Ok(pod) = state.stores.pod(user.id) else {
        tracing::error!(user = %user.id, "the pod is unavailable after a repo write");
        return;
    };
    let root = brolly_identity::routing::storage_root(&user.username, &state.base_domain);
    let webid = webid::webid(&user.username, &state.base_domain);
    let document = webid::profile_document(&user.username, &state.base_domain);
    for op in ops {
        let Some((collection, rkey)) = op.path.split_once('/') else {
            continue;
        };
        let resource = ingest::resource_iri(&root, collection, rkey);
        let written = match (op.action, op.record.as_ref()) {
            (brolly_atproto::firehose::Action::Delete, _) => pod
                .write(|w| w.remove(&resource))
                .map(|_| ())
                .map_err(ingest::IngestError::from),
            (_, Some(committed)) => {
                let record = brolly_atproto::data_model::to_json(committed);
                // One transaction that commits only whole: the record and, for a
                // new collection, its ACL — or neither.
                ingest::in_one_write(&pod, |w| ingest::ingest(w, &record, &resource, &webid, &document))
                    .map(|_| ())
            }
            (_, None) => {
                tracing::error!(%resource, "a create or update landed without its record");
                continue;
            }
        };
        if let Err(e) = written {
            tracing::error!(error = %e, %resource, "the pod copy did not follow a repo write");
        }
    }
}
```

In `server/tests/harmonization.rs`, both `ingest` call sites change from `pod.write(|w| { Ok(brolly_atproto::ingest::ingest(w, …)) }).unwrap().expect(…)` to `brolly_atproto::ingest::in_one_write(&pod, |w| brolly_atproto::ingest::ingest(w, …)).expect(…)` (one transaction that commits only whole), and:
- `an_atproto_profile_write_is_visible_to_activitypub`: delete `let did = …;` and replace the `&brolly_atproto::ingest::at_uri(did, "app.bsky.actor.profile", "self"),` argument with
  `&brolly_atproto::ingest::resource_iri(&brolly_identity::routing::storage_root("alice", BASE), "app.bsky.actor.profile", "self"),`
- `an_unmapped_lexicon_does_not_touch_the_shared_profile`: delete `let did = …;`, add `let record_iri = brolly_atproto::ingest::resource_iri(&brolly_identity::routing::storage_root("alice", BASE), "site.standard.doc", "3kaaa");` before the `pod.write`, and pass `&record_iri` both to `ingest` and to the final `ingest::read` in place of the two `at_uri(…)` expressions.

- [ ] **Step 7: Run the server tests**

Run: `DOCKER_HOST=unix:///Users/nk/.orbstack/run/docker.sock cargo test -p brolly-server --test xrpc --test harmonization > /tmp/t.log 2>&1; echo exit=$?; grep -E "^test .* FAILED|test result" /tmp/t.log`
Expected: `exit=0`. Run between Step 5 and Step 6, the same command fails: the moved tests find no pod copy, and the public-read tests get 401 — `ingest_written` still hands `ingest` an AT-URI, which `put` refuses as not under the root (logged, not fatal).

If `a_hard_record_reads_back_through_turtle_as_get_record_answers` fails, the faithful layer cannot round-trip that record: the spec says fix it here (H4, "Fidelity is a requirement"). Narrow it field by field and fix it in `domain/src/faithful.rs` with a unit test in `domain/tests/roundtrip.rs`, in this commit.

- [ ] **Step 8: Checks, the full suite, commit**

```bash
git add adapters/atproto/src/ingest.rs server/src/xrpc.rs server/tests/xrpc.rs server/tests/harmonization.rs
git commit -m "feat(atproto): records are Solid resources; deletes delete; collections are public (H1–H3)

A record written over XRPC was a named graph at://{did}/{c}/{r}: outside
the storage root, so no Solid app could GET it, no container listed it,
no ACL governed it, and a delete left it behind. ingest now puts the
committed record as /~/{collection}/{rkey} — the identity mapping ADR
0022 names — and ingest_written removes the resource on a delete, a
missing one included. A collection container that did not exist before
the write gets an ACL granting the owner everything and anyone read,
once; an existing one keeps its own, and brolly never rewrites an ACL.
Nothing writes an at:// graph any more; existing ones are left where
they are (Decision C). One commit, so the pod is never half-moved.

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
git push
```

---

## Chunk 3: Repair, the JSON form, the docs (H7, H4)

Ends with: `brolly-admin atproto resync` able to rebuild a member's record resources from their repo; any faithful resource answering `application/json` (strictly preferred) with the JSON it was written from, under its own ETag; and the roadmap, the specs and the member-facing page saying what part b did.

### Task 3.1: Resync — the pod from the repo (H7)

**Files:**
- Create: `adapters/atproto/src/resync.rs`
- Modify: `adapters/atproto/src/lib.rs` (`pub mod resync;`)
- Modify: `server/src/bin/admin.rs` (`atproto resync <member>|--all`)
- Test: `server/tests/xrpc.rs`

How admin enumerates a member's records: `state::load` gives the head commit CID; `repo::collections(&mut blocks, root)` walks the MST's keys for the distinct collections; `repo::list_records(&mut blocks, root, collection, None, usize::MAX, false)` returns every record of one, as `data_model::to_json` of its block — the same JSON `ingest_written` writes. (`usize::MAX` is safe there: `page.get(limit)` is `None`, and `take(limit)` takes everything.) The blocks come from `StoreManager::repo_blocks`, as `xrpc::RepoHandle::blocks` does.

- [ ] **Step 1: Write the failing tests**

The server tests drive `brolly_atproto::resync::resync` exactly as the admin verb will, against a real repo and pod, so they are the failing-first tests for the module too. Append to `server/tests/xrpc.rs`:

```rust
/// Resync alice, as `brolly-admin atproto resync alice` does.
async fn resync_alice(h: &Harness) -> brolly_atproto::resync::Report {
    let user = db::find_by_username(&h.db.pool, "alice").await.unwrap().unwrap();
    brolly_atproto::resync::resync(&h.db.pool, &h.stores, &user, BASE).await.unwrap()
}

/// Delete a record from the repo alone — a commit, and no pod write — as a
/// pod write that failed after its commit leaves things.
async fn delete_from_the_repo_only(h: &Harness, user_id: uuid::Uuid, collection: &str, rkey: &str) {
    let head = brolly_atproto::state::load(&h.db.pool, user_id).await.unwrap().unwrap();
    let (private, _) = db::load_key(&h.db.pool, user_id, brolly_atproto::keys::ATPROTO_SIGNING)
        .await
        .unwrap()
        .unwrap();
    let key = brolly_atproto::keys::SigningKey::from_bytes(&private).unwrap();
    let blocks = brolly_atproto::blocks::PodBlocks::new(h.stores.repo_blocks(user_id).unwrap());
    let applied = brolly_atproto::repo::apply(
        blocks,
        head.root_cid.parse().unwrap(),
        &key,
        vec![brolly_atproto::repo::PlannedWrite::delete(collection, rkey).unwrap()],
        &head.rev,
    )
    .await
    .unwrap();
    brolly_atproto::state::advance(&h.db.pool, user_id, &head.root_cid, &applied.commit.to_string(), &applied.rev)
        .await
        .unwrap();
}

async fn post_etags(h: &Harness, n: u64) -> Vec<Option<String>> {
    let mut tags = Vec::new();
    for i in 1..=n {
        let r = pod_request(h, "GET", &path_of("app.bsky.feed.post", &tid(i)), None, &[], None).await;
        tags.push(r.header("etag").map(str::to_string));
    }
    tags
}

#[tokio::test]
async fn a_resync_restores_a_record_resource_deleted_over_solid_and_a_second_changes_nothing() {
    let h = harness().await;
    let (_, cookie) = a_member(&h, "alice").await;
    create(&h, &cookie, "app.bsky.feed.post", &tid(1), post("one")).await;
    create(&h, &cookie, "app.bsky.feed.post", &tid(2), post("two")).await;
    let path = path_of("app.bsky.feed.post", &tid(1));
    let r = pod_request(&h, "DELETE", &path, Some(&cookie), &[], None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);

    let first = resync_alice(&h).await;
    assert_eq!((first.written, first.unchanged, first.removed), (1, 1, 0), "{first:?}");
    assert_eq!(served_record(&h, &path).await, record_value(&h, "app.bsky.feed.post", &tid(1)).await);

    let before = post_etags(&h, 2).await;
    let second = resync_alice(&h).await;
    assert_eq!((second.written, second.removed), (0, 0), "{second:?}");
    assert_eq!(post_etags(&h, 2).await, before, "a second resync changes no ETag");
}

#[tokio::test]
async fn a_resync_removes_a_record_resource_the_repo_no_longer_holds() {
    let h = harness().await;
    let (user_id, cookie) = a_member(&h, "alice").await;
    create(&h, &cookie, "app.bsky.feed.post", &tid(1), post("left behind")).await;
    create(&h, &cookie, "app.bsky.feed.post", &tid(2), post("kept")).await;
    delete_from_the_repo_only(&h, user_id, "app.bsky.feed.post", &tid(1)).await;
    let left = pod_request(&h, "GET", &path_of("app.bsky.feed.post", &tid(1)), None, &[], None).await;
    assert_eq!(left.status, StatusCode::OK, "the setup left the resource behind");

    let report = resync_alice(&h).await;
    assert_eq!(report.removed, 1, "{report:?}");
    let gone = pod_request(&h, "GET", &path_of("app.bsky.feed.post", &tid(1)), None, &[], None).await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
    let kept = pod_request(&h, "GET", &path_of("app.bsky.feed.post", &tid(2)), None, &[], None).await;
    assert_eq!(kept.status, StatusCode::OK);
}

#[tokio::test]
async fn a_resync_never_touches_a_members_own_files_in_an_nsid_folder() {
    // Only a direct member carrying *this* collection's faithful marker is a
    // record resource; a plain file, a subfolder, and a faithful resource of
    // another lexicon are the member's.
    let h = harness().await;
    let (user_id, cookie) = a_member(&h, "alice").await;
    let doc = Some(("text/turtle", "<> <https://example.org/p> \"mine\" ."));
    for path in ["/~/com.example.notes/mine", "/~/com.example.notes/sub/deep"] {
        let r = pod_request(&h, "PUT", path, Some(&cookie), &[], doc).await;
        assert!(r.status.is_success(), "{path}: {}", r.text());
    }
    let foreign = resource("com.example.notes", "foreign");
    let webid = brolly_identity::webid::webid("alice", BASE);
    let other = json!({"$type": "com.example.other", "x": 1});
    let pod = h.stores.pod(user_id).unwrap();
    brolly_atproto::ingest::in_one_write(&pod, |w| {
        brolly_atproto::ingest::write_resource(w, &other, &foreign, &webid)
    })
    .unwrap();

    let report = resync_alice(&h).await;
    assert_eq!(report.removed, 0, "{report:?}");
    for path in ["/~/com.example.notes/mine", "/~/com.example.notes/sub/deep", "/~/com.example.notes/foreign"] {
        let r = pod_request(&h, "GET", path, Some(&cookie), &[], None).await;
        assert_eq!(r.status, StatusCode::OK, "{path}");
    }
}

#[tokio::test]
async fn a_resync_leaves_the_webid_name_as_the_member_last_set_it() {
    let h = harness().await;
    let (user_id, cookie) = a_member(&h, "alice").await;
    create(&h, &cookie, "app.bsky.actor.profile", "self",
        json!({"$type": "app.bsky.actor.profile", "displayName": "From Bluesky"})).await;
    let webid = brolly_identity::webid::webid("alice", BASE);
    let document = brolly_identity::webid::profile_document("alice", BASE);
    let pod = h.stores.pod(user_id).unwrap();
    pod.write(|w| {
        brolly_solid::profile::write(w, &webid, &document, &brolly_solid::profile::Profile {
            display_name: "Set Over Solid".into(),
            ..brolly_solid::profile::Profile::blank()
        })
    })
    .unwrap();
    let r = pod_request(&h, "DELETE", "/~/app.bsky.actor.profile/self", Some(&cookie), &[], None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);

    let report = resync_alice(&h).await;
    assert_eq!(report.written, 1, "{report:?}");
    let names: Vec<String> = pod
        .read_store()
        .quads_for_pattern(
            Some(NamedNodeRef::new_unchecked(&webid).into()),
            Some(NamedNodeRef::new_unchecked(brolly_domain::vocab::FOAF_NAME)),
            None,
            Some(GraphNameRef::NamedNode(NamedNodeRef::new_unchecked(&document))),
        )
        .filter_map(Result::ok)
        .map(|q| q.object.to_string())
        .collect();
    assert_eq!(names, vec!["\"Set Over Solid\"".to_string()], "one name, the member's");
}

#[tokio::test]
async fn a_taken_down_member_is_not_resynced() {
    let h = harness().await;
    let _ = a_member(&h, "alice").await;
    sqlx::query("UPDATE users SET status = 'disabled' WHERE username = 'alice'")
        .execute(&h.db.pool)
        .await
        .unwrap();
    let user = db::find_by_username(&h.db.pool, "alice").await.unwrap().unwrap();
    let refused = brolly_atproto::resync::resync(&h.db.pool, &h.stores, &user, BASE).await;
    assert!(matches!(refused, Err(brolly_atproto::resync::ResyncError::Inactive(_))), "{refused:?}");
}

/// Run the real `brolly-admin` against the harness's database and the stores
/// under `dir`, as `server/tests/solid_oidc_flow.rs`'s `run_admin` does:
/// (exit success, stdout, stderr).
async fn run_admin(h: &Harness, dir: &std::path::Path, args: &[&str]) -> (bool, String, String) {
    let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_brolly-admin"))
        .env("DATABASE_URL", &h.db.url).env("BROLLY_BASE_DOMAIN", BASE).env("BROLLY_DATA_DIR", dir)
        .args(args).output().await.expect("run brolly-admin");
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).to_string();
    (output.status.success(), text(&output.stdout), text(&output.stderr))
}

#[tokio::test]
async fn the_admin_cli_resyncs_a_member_and_all_of_them() {
    // The CLI opens the stores itself: set up, close, run it, reopen to look.
    let h = harness().await;
    let dir = tempfile::tempdir().unwrap();
    let rkey = tid(1);
    let user_id = {
        let stores = brolly_store::StoreManager::open(dir.path(), 4, 60).unwrap();
        let user = db::create_user(&h.db.pool, "alice", None, "correct-horse-battery", "member")
            .await
            .unwrap();
        brolly_server::provision::pod(&stores.pod(user.id).unwrap(), "alice", BASE).unwrap();
        let (private, public) = brolly_atproto::keys::generate_pair().unwrap();
        db::store_key(&h.db.pool, user.id, brolly_atproto::keys::ATPROTO_SIGNING, &private, &public)
            .await
            .unwrap();
        let key = brolly_atproto::keys::SigningKey::from_bytes(&private).unwrap();
        let blocks = || brolly_atproto::blocks::PodBlocks::new(stores.repo_blocks(user.id).unwrap());
        let (root, rev) = brolly_atproto::repo::create(blocks(), &format!("did:web:alice.{BASE}"), &key)
            .await
            .unwrap();
        // A record committed with no pod write: what a failed pod write leaves.
        let write = brolly_atproto::repo::PlannedWrite::create(
            "app.bsky.feed.post",
            Some(&rkey),
            &post("from the repo"),
            brolly_atproto::record::Validate::Optimistic,
        )
        .unwrap();
        let applied = brolly_atproto::repo::apply(blocks(), root, &key, vec![write], &rev).await.unwrap();
        brolly_atproto::state::create(&h.db.pool, user.id, &applied.commit.to_string(), &applied.rev)
            .await
            .unwrap();
        user.id
    }; // the stores close here: the CLI must be the only process holding them

    let (ok, stdout, stderr) = run_admin(&h, dir.path(), &["atproto", "resync", "alice"]).await;
    assert!(ok, "resync alice failed: {stderr}");
    assert_eq!(stdout.trim(), "alice\t1 written\t0 unchanged\t0 removed");

    let (ok, stdout, stderr) = run_admin(&h, dir.path(), &["atproto", "resync", "--all"]).await;
    assert!(ok, "resync --all failed: {stderr}");
    assert_eq!(stdout.trim(), "alice\t0 written\t1 unchanged\t0 removed", "idempotent");

    for (args, says) in [(&["atproto", "resync", "nobody"][..], "no such member: nobody"), (&["atproto"][..], "usage: brolly-admin atproto resync")] {
        let (ok, _, stderr) = run_admin(&h, dir.path(), args).await;
        assert!(!ok && stderr.contains(says), "{args:?}: {stderr}");
    }

    let stores = brolly_store::StoreManager::open(dir.path(), 4, 60).unwrap();
    let stored = brolly_atproto::ingest::read(
        &stores.pod(user_id).unwrap().read_store(),
        &resource("app.bsky.feed.post", &rkey),
    );
    assert_eq!(stored.unwrap()["text"], "from the repo");
}
```


- [ ] **Step 2: Run them to verify they fail**

Run: `DOCKER_HOST=unix:///Users/nk/.orbstack/run/docker.sock cargo test -p brolly-server --test xrpc resync > /tmp/t.log 2>&1; echo exit=$?; grep -E "^error" /tmp/t.log | head -3`
Expected: `exit=101`, `could not find resync in brolly_atproto`.

- [ ] **Step 3: Implement**

Add `pub mod resync;` to `adapters/atproto/src/lib.rs` after `pub mod repo;`, and create `adapters/atproto/src/resync.rs`:

```rust
//! Resync: the pod from the repo (stage 4b, H7).
//!
//! The pod copy of a record is written after its commit and, until part c,
//! a failure there is logged rather than fatal. This rebuilds a member's
//! record resources from their repo: what the repo holds is written where
//! the pod differs; a resource a record write made and the repo no longer
//! holds is removed. It runs from `brolly-admin atproto resync` against a
//! **stopped** server — the store refuses a second process — and never
//! touches anything a record write did not make (Decision I).
//!
//! Idempotent: a second run writes nothing.

use std::collections::HashSet;

use atrium_api::types::string::Nsid;
use atrium_repo::Cid;
use brolly_domain::vocab;
use brolly_identity::db::{DbError, User};
use brolly_identity::{routing, webid};
use brolly_store::resources::{Kind, Pod, PodRead};
use brolly_store::{StoreError, StoreManager};
use oxigraph::model::{GraphNameRef, Literal, NamedNodeRef, NamedOrBlankNodeRef, TermRef};
use serde_json::Value;
use sqlx::PgPool;

use crate::blocks::PodBlocks;
use crate::ingest;
use crate::repo::{self, RepoError};
use crate::state;

/// One record the repo holds, as the wire carries it.
#[derive(Debug, Clone, PartialEq)]
pub struct RepoRecord {
    pub collection: String,
    pub rkey: String,
    /// `data_model::to_json` of the committed block — the JSON
    /// `ingest_written` writes.
    pub value: Value,
}

/// What a resync did: resources written (missing or different), left alone
/// (already decoding to the record), removed (no record any more), and
/// `(resource, error)` for each that could not be written or removed.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Report {
    pub written: usize,
    pub unchanged: usize,
    pub removed: usize,
    pub failed: Vec<(String, String)>,
}

/// Why a member was not resynced: taken down, no repo, or a fault.
#[derive(Debug)]
pub enum ResyncError {
    Inactive(String),
    NoRepo(String),
    Db(DbError),
    Repo(RepoError),
    Store(StoreError),
}

impl std::fmt::Display for ResyncError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ResyncError::Inactive(u) => write!(f, "{u} is not active; a taken-down member is not resynced"),
            ResyncError::NoRepo(u) => write!(f, "{u} has no repo"),
            ResyncError::Db(e) => write!(f, "database: {e}"),
            ResyncError::Repo(e) => write!(f, "{e}"),
            ResyncError::Store(e) => write!(f, "store: {e}"),
        }
    }
}

impl std::error::Error for ResyncError {}

impl From<RepoError> for ResyncError {
    fn from(e: RepoError) -> Self { ResyncError::Repo(e) }
}

impl From<StoreError> for ResyncError {
    fn from(e: StoreError) -> Self { ResyncError::Store(e) }
}

/// Every record in the repo at `root` (the head commit), in key order.
pub async fn records(blocks: &mut PodBlocks, root: Cid) -> Result<Vec<RepoRecord>, RepoError> {
    let mut out = Vec::new();
    for collection in repo::collections(blocks, root).await? {
        let (listed, _) =
            repo::list_records(blocks, root, &collection, None, usize::MAX, false).await?;
        out.extend(listed.into_iter().map(|listed| RepoRecord {
            collection: collection.clone(),
            rkey: listed.rkey,
            value: listed.value,
        }));
    }
    Ok(out)
}

/// Bring the pod under `root` into line with `records` (H7).
///
/// 1. Each record's resource is written through [`ingest::write_resource`] —
///    H1's put and H3's ACL rule, **not** the canonical layer — unless its
///    graph already decodes to the record.
/// 2. A resource is removed only when all hold: it is a direct, non-container
///    member of `{root}{nsid}/` for a valid NSID; its graph carries
///    `<resource> brolly:lexicon "{nsid}"`, the marker only a record write
///    into that collection puts there; and no record is at it. Never descends
///    into a subcontainer.
pub fn reconcile(
    pod: &Pod,
    root: &str,
    webid: &str,
    records: &[RepoRecord],
) -> Result<Report, StoreError> {
    let mut report = Report::default();
    let mut wanted = HashSet::with_capacity(records.len());
    for record in records {
        let resource = ingest::resource_iri(root, &record.collection, &record.rkey);
        wanted.insert(resource.clone());
        if ingest::read(&pod.read_store(), &resource).as_ref() == Some(&record.value) {
            report.unchanged += 1;
            continue;
        }
        // Commits only whole: the resource and, for a new collection, its ACL.
        match ingest::in_one_write(pod, |w| {
            ingest::write_resource(w, &record.value, &resource, webid)
        }) {
            Ok(_) => report.written += 1,
            Err(e) => report.failed.push((resource, e.to_string())),
        }
    }

    let read = pod.read_store();
    for container in read.members(root)? {
        let Some(nsid) = container
            .strip_prefix(root)
            .and_then(|rest| rest.strip_suffix('/'))
        else {
            continue;
        };
        if Nsid::new(nsid.to_string()).is_err() {
            continue;
        }
        for member in read.members(&container)? {
            if wanted.contains(&member) || !is_record_resource(&read, &member, nsid)? {
                continue;
            }
            match pod.write(|w| w.remove(&member)) {
                Ok(true) => report.removed += 1,
                Ok(false) => {}
                Err(e) => report.failed.push((member, e.to_string())),
            }
        }
    }
    Ok(report)
}

/// Is `resource` an RDF document carrying the faithful marker for `nsid`?
fn is_record_resource(read: &impl PodRead, resource: &str, nsid: &str) -> Result<bool, StoreError> {
    if read.meta(resource)?.is_none_or(|meta| meta.kind != Kind::RdfSource) {
        return Ok(false);
    }
    let node = NamedNodeRef::new_unchecked(resource);
    let marker = Literal::new_simple_literal(nsid);
    Ok(read
        .quads_for_pattern(
            Some(NamedOrBlankNodeRef::NamedNode(node)),
            Some(NamedNodeRef::new_unchecked(vocab::LEXICON)),
            Some(TermRef::Literal(marker.as_ref())),
            Some(GraphNameRef::NamedNode(node)),
        )
        .next()
        .transpose()?
        .is_some())
}

/// Resync one member: their repo's records into their pod. Refuses a member
/// who is not active, whose pod already answers 404 (`server/src/pod.rs`).
pub async fn resync(
    pool: &PgPool,
    stores: &StoreManager,
    user: &User,
    base_domain: &str,
) -> Result<Report, ResyncError> {
    if !user.is_active() {
        return Err(ResyncError::Inactive(user.username.clone()));
    }
    let head = state::load(pool, user.id)
        .await
        .map_err(ResyncError::Db)?
        .ok_or_else(|| ResyncError::NoRepo(user.username.clone()))?;
    let root: Cid = head
        .root_cid
        .parse()
        .map_err(|e| RepoError::Repo(format!("the stored repo root is not a CID: {e}")))?;
    let mut blocks = PodBlocks::new(stores.repo_blocks(user.id)?);
    let records = records(&mut blocks, root).await?;
    let pod = stores.pod(user.id)?;
    Ok(reconcile(
        &pod,
        &routing::storage_root(&user.username, base_domain),
        &webid::webid(&user.username, base_domain),
        &records,
    )?)
}
```


- [ ] **Step 4: Run them to verify they pass**

Run: `DOCKER_HOST=unix:///Users/nk/.orbstack/run/docker.sock cargo test -p brolly-server --test xrpc resync > /tmp/t.log 2>&1; echo exit=$?; grep -E "^test |test result" /tmp/t.log`
Expected: the five library-driven resync tests pass; the CLI test still fails (`unknown command: atproto`) until Step 5. `cargo test -p brolly-atproto > /tmp/t2.log 2>&1; echo exit=$?` — expect `exit=0`.

- [ ] **Step 5: The admin verb**

In `server/src/bin/admin.rs`:

Add to `USAGE`'s list, after `blob-sweep`: `    brolly-admin atproto resync <username>|--all`. Add to COMMANDS after `blob-sweep`'s paragraph:

```text
    atproto resync
                 Rebuild a member's record resources (/~/{collection}/{rkey})
                 from their ATProto repo, repairing a logged pod-write
                 failure; touches nothing a record write did not make. --all
                 does every active member with a repo. Runs with the server
                 STOPPED. A taken-down member is refused.
```

and add `atproto resync` to the `BROLLY_DATA_DIR` line (`blob-sweep, atproto resync and agent-account`).

In `main`'s dispatch, after `"blob-sweep" => …`: `"atproto" => atproto(&pool, &base_domain, &args).await,`

After `blob_sweep`:

```rust
/// `atproto resync <username>|--all` (stage 4b, H7).
async fn atproto(pool: &sqlx::PgPool, base_domain: &str, args: &[String]) -> ExitCode {
    const USAGE: &str = "usage: brolly-admin atproto resync <username>|--all";
    let (Some("resync"), Some(target)) = (args.get(1).map(String::as_str), args.get(2)) else {
        eprintln!("{USAGE}");
        return ExitCode::FAILURE;
    };
    let all = target == "--all";
    let usernames: Vec<String> = if all {
        match brolly_identity::db::list_users(pool).await {
            Ok(rows) => rows
                .into_iter()
                .filter(|row| row.status == "active")
                .map(|row| row.username)
                .collect(),
            Err(e) => {
                eprintln!("could not list members: {e}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        vec![target.clone()]
    };

    let data_dir = std::env::var("BROLLY_DATA_DIR").unwrap_or_else(|_| "data".to_string());
    let stores = match brolly_store::StoreManager::open(&data_dir, 4, 60) {
        Ok(stores) => stores,
        Err(e) => {
            eprintln!("could not open the stores under {data_dir}: {e}");
            eprintln!("is the server running? it holds the stores' locks; stop it first");
            return ExitCode::FAILURE;
        }
    };

    let mut failed = 0usize;
    for username in usernames {
        let user = match member(pool, &username).await {
            Ok(user) => user,
            Err(_) => {
                failed += 1;
                continue;
            }
        };
        // --all skips a member with no pod rather than creating one.
        if all && !stores.pod_exists(user.id) {
            continue;
        }
        match brolly_atproto::resync::resync(pool, &stores, &user, base_domain).await {
            Ok(report) => {
                println!(
                    "{username}\t{} written\t{} unchanged\t{} removed",
                    report.written, report.unchanged, report.removed
                );
                for (resource, error) in &report.failed {
                    eprintln!("{username}: {resource}: {error}");
                    failed += 1;
                }
            }
            Err(brolly_atproto::resync::ResyncError::NoRepo(_)) if all => {}
            Err(e) => {
                eprintln!("{username}: {e}");
                failed += 1;
            }
        }
    }
    if failed > 0 {
        eprintln!("{failed} failure(s)");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
```

Run: `cargo build --bin brolly-admin > /tmp/b.log 2>&1; echo exit=$?; cargo run -q --bin brolly-admin -- --help 2>/dev/null | grep -c "atproto resync"`
Expected: `exit=0`, then `3` (the usage line, the command's paragraph, and the `BROLLY_DATA_DIR` line).

Run: `DOCKER_HOST=unix:///Users/nk/.orbstack/run/docker.sock cargo test -p brolly-server --test xrpc resync > /tmp/t.log 2>&1; echo exit=$?; grep -E "^test |test result" /tmp/t.log` — expect `exit=0`, all six pass, the CLI test included.

- [ ] **Step 6: Checks, the full suite, commit**

```bash
git add adapters/atproto/src/resync.rs adapters/atproto/src/lib.rs server/src/bin/admin.rs server/tests/xrpc.rs
git commit -m "feat(atproto): brolly-admin atproto resync rebuilds record resources from the repo (H7)

Until part c a failed pod write is logged, not fatal; this repairs it.
It writes each record whose resource is missing or different (never the
canonical layer) and removes only a marked record resource the repo no
longer holds, so a member's own files survive. Stopped server only;
refuses a taken-down member; a second run writes nothing.

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
git push
```

### Task 3.2: The JSON form — a core rule (H4)

**Files:**
- Modify: `domain/src/syntax.rs` (`quality` becomes `pub`; `negotiate` unchanged)
- Create: `adapters/solid/src/negotiate.rs`; Modify: `adapters/solid/src/lib.rs` (`pub mod negotiate;`)
- Modify: `adapters/solid/src/conditional.rs` (`JSON`, `TOKENS`, tests)
- Modify: `adapters/solid/src/ldp.rs` (`read_in`)
- Create: `adapters/solid/tests/json_form.rs`
- Test: `server/tests/xrpc.rs`

`server/src/pod.rs` needs no change: `get` already sends `outcome.media_type`, `ETag` from `conditional::etag(version, outcome.syntax)`, `Last-Modified`, and `Vary: Accept` for any syntax but `BINARY`, and compares `If-None-Match` against the whole tag; HEAD is the same handler.

- [ ] **Step 1: Write the failing unit tests**

Create `adapters/solid/src/negotiate.rs` with its test only, and add `pub mod negotiate;` to `adapters/solid/src/lib.rs` after `pub mod ldp;`:

```rust
//! Choosing a read's representation (stage 4b, H4).

#[cfg(test)]
mod tests {
    use super::*;
    use Representation::{Json, Rdf};

    #[test]
    fn json_only_when_strictly_preferred_over_every_rdf_match() {
        for (accept, expected) in [
            (None, Rdf(WriteFormat::Turtle)),
            (Some("*/*"), Rdf(WriteFormat::Turtle)),
            (Some("application/json"), Json),
            // axios's default: */* ties JSON, so Turtle, as it always was.
            (Some("application/json, text/plain, */*"), Rdf(WriteFormat::Turtle)),
            (Some("application/json;q=0.5, text/turtle"), Rdf(WriteFormat::Turtle)),
            (Some("application/json, text/turtle;q=0.9"), Json),
            (Some("application/json;q=0.9, application/ld+json"), Rdf(WriteFormat::JsonLd)),
            (Some("application/json;q=0"), Rdf(WriteFormat::Turtle)),
            (Some("text/plain"), Rdf(WriteFormat::Turtle)),
        ] {
            assert_eq!(representation(accept), expected, "{accept:?}");
        }
    }
}
```

In `adapters/solid/src/conditional.rs`'s `mod tests`, extend `every_syntax_has_a_distinct_token_we_recognise` after its `for` loop with:

```rust
        for issued in [BINARY, JSON] {
            assert!(TOKENS.contains(&issued), "{issued} is not issued");
            assert!(!issued.contains('.'), "{issued} has a dot");
        }
```

(the JSON tag's revalidation — 304 for its own tag, 200 for the Turtle one — is pinned over HTTP in Step 6).

- [ ] **Step 2: Write the failing read-path tests**

Create `adapters/solid/tests/json_form.rs`:

```rust
//! Stage 4b, H4: a faithful resource answers JSON — an AS2 note its AS2, as
//! a record its record; nothing else changes.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use brolly_domain::faithful;
use brolly_identity::{Scope, Subject, Via};
use brolly_solid::{conditional, ldp};
use brolly_store::StoreManager;
use brolly_store::resources::{Content, Pod};
use oxigraph::model::{Literal, NamedNode, Quad};
use serde_json::{Value, json};
use uuid::Uuid;

const BASE: &str = "https://alice.brolly.id";
const ROOT: &str = "https://alice.brolly.id/~/";
const WEBID: &str = "https://alice.brolly.id/profile#me";
const NOTE: &str = "https://alice.brolly.id/~/notes/01H";

fn n(s: &str) -> NamedNode {
    NamedNode::new_unchecked(s)
}

fn alice() -> Subject {
    Subject::local(Uuid::new_v4(), "did:plc:alice".into(), WEBID.into(), Scope::parse("webid"), Via::SolidDpop)
}

/// A pod whose root ACL gives alice everything.
fn pod() -> (StoreManager, tempfile::TempDir, std::sync::Arc<Pod>) {
    let dir = tempfile::tempdir().unwrap();
    let manager = StoreManager::open(dir.path(), 4, 60).unwrap();
    let pod = manager.pod(Uuid::new_v4()).unwrap();
    let acl = format!("{ROOT}.acl");
    let owner = n(&format!("{acl}#owner"));
    let a = |local: &str| format!("http://www.w3.org/ns/auth/acl#{local}");
    let grant: Vec<Quad> = [(a("accessTo"), ROOT.into()), (a("default"), ROOT.into()), (a("agent"), WEBID.into()),
        (a("mode"), a("Read")), (a("mode"), a("Write")), (a("mode"), a("Control"))]
    .iter()
    .map(|(p, o)| Quad::new(owner.clone(), n(p), n(o), n(&acl)))
    .collect();
    pod.write(|w| {
        w.create_root(ROOT)?;
        w.put(&acl, Content::Auxiliary(&grant))?;
        Ok(())
    })
    .unwrap();
    (manager, dir, pod)
}

fn a_note() -> Value {
    json!({"type": "Note", "content": "<p>hi</p>", "to": ["https://www.w3.org/ns/activitystreams#Public"]})
}

/// An AS2 note, stored as ActivityPub's `inbox::write_record` stores one.
fn put_note(pod: &Pod, extra: &[Quad]) {
    let (subject, graph) = faithful::resource_nodes(NOTE);
    let mut quads = faithful::encode(&a_note(), &subject, &graph, "as2").unwrap();
    quads.extend_from_slice(extra);
    pod.write(|w| w.put(NOTE, Content::Rdf(&quads)).map(|_| ())).unwrap();
}

fn read(pod: &Pod, path: &str, accept: &str) -> ldp::LdpOutcome {
    ldp::read(pod, None, BASE, path, &alice(), Some(accept)).unwrap()
}

#[test]
fn a_faithful_resource_answers_the_json_it_was_written_from() {
    let (_m, _d, pod) = pod();
    put_note(&pod, &[]);
    let out = read(&pod, "/~/notes/01H", "application/json");
    assert_eq!(out.media_type, "application/json");
    assert_eq!(out.syntax, conditional::JSON);
    assert_eq!(serde_json::from_slice::<Value>(&out.body).unwrap(), a_note());
    for accept in ["*/*", "application/json, text/plain, */*", "application/json;q=0.5, text/turtle"] {
        assert_eq!(read(&pod, "/~/notes/01H", accept).media_type, "text/turtle", "{accept}");
    }
}

#[test]
fn what_has_no_json_form_answers_as_before() {
    // Decision F: a document, a container, an auxiliary answer as before.
    let (_m, _d, pod) = pod();
    let doc = format!("{ROOT}doc");
    let quad = Quad::new(n(&doc), n("https://example.org/p"), Literal::new_simple_literal("v"), n(&doc));
    pod.write(|w| w.put(&doc, Content::Rdf(&[quad])).map(|_| ())).unwrap();
    for path in ["/~/doc", "/~/", "/~/.acl"] {
        assert_eq!(read(&pod, path, "application/json").media_type, "text/turtle", "{path}");
    }
}

#[test]
fn a_broken_field_escape_falls_back_to_rdf() {
    let (_m, _d, pod) = pod();
    let (subject, graph) = faithful::resource_nodes(NOTE);
    put_note(&pod, &[Quad::new(subject, n("at://as2#%zz"), Literal::new_simple_literal("x"), graph)]);
    assert_eq!(read(&pod, "/~/notes/01H", "application/json").media_type, "text/turtle");
}
```

- [ ] **Step 3: Run them to verify they fail**

Run: `cargo test -p brolly-solid --lib -- negotiate conditional > /tmp/t.log 2>&1; echo exit=$?; grep -E "^error" /tmp/t.log | head -3` — expect `exit=101` (`representation`, `JSON` not found).
Run: `cargo test -p brolly-solid --test json_form > /tmp/t2.log 2>&1; echo exit=$?` — expect `exit=101` (`conditional::JSON` not found; once it exists, the first test fails on `text/turtle` ≠ `application/json`).

- [ ] **Step 4: Implement**

`domain/src/syntax.rs`: make `quality` public, with a doc comment:

```rust
/// The `q` of one `Accept` element, `1.0` when absent or unparseable. Public
/// for the LDP read path's JSON rule (stage 4b, H4), which weighs JSON against
/// the best RDF match without changing [`negotiate`].
pub fn quality(part: &str) -> f32 {
```

`adapters/solid/src/negotiate.rs`, above the tests:

```rust
//!
//! Only the LDP read path asks this. `syntax::negotiate` and its other
//! callers — the profile, the storage description — are unchanged.

use brolly_domain::syntax::{self, WriteFormat};

/// What a read answers with. `Json` is a faithful resource's JSON; a resource
/// with none answers what `syntax::negotiate` picks instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Representation {
    Rdf(WriteFormat),
    Json,
}

/// JSON only when `application/json` is in `Accept` with a `q` strictly
/// greater than the best RDF match, `*/*` counting as an RDF match (for
/// Turtle). `application/json` alone is JSON; axios's default
/// `application/json, text/plain, */*` stays Turtle.
pub fn representation(accept: Option<&str>) -> Representation {
    let Some(header) = accept else {
        return Representation::Rdf(WriteFormat::Turtle);
    };
    let (mut json, mut rdf) = (0.0_f32, 0.0_f32);
    for part in header.split(',') {
        let q = syntax::quality(part);
        match syntax::media_type_of(part) {
            "application/json" => json = json.max(q),
            "text/turtle" | "application/x-turtle" | "application/n-triples"
            | "application/n-quads" | "application/trig" | "application/ld+json"
            | "application/rdf+xml" | "*/*" => rdf = rdf.max(q),
            _ => {}
        }
    }
    if json > rdf {
        Representation::Json
    } else {
        Representation::Rdf(syntax::negotiate(accept))
    }
}
```

`adapters/solid/src/conditional.rs`, after `BINARY`:

```rust
/// The syntax token of a faithful resource's JSON form (stage 4b, H4).
pub const JSON: &str = "json";
```

and `TOKENS` becomes `const TOKENS: [&str; 8] = ["ttl", "nt", "nq", "trig", "jsonld", "rdfxml", BINARY, JSON];`.

`adapters/solid/src/ldp.rs`: add `use brolly_domain::faithful;` and `use crate::negotiate::{self, Representation};` to the imports. In `read_in`, directly after the `let mut quads = r.quads_for_pattern(…)…?;` statement and before `let is_container = …`:

```rust
    // H4 (stage 4b): a resource whose content is a faithful encoding — its
    // graph has `<resource> brolly:lexicon ?l`, which `decode` requires, and
    // decodes — answers JSON with that decode when JSON is strictly
    // preferred. Decoded from the quads just read: one load. Anything else
    // (a hand-written document, a container, an auxiliary, a broken escape)
    // answers what `negotiate` picks, as before: no 406 (Decision F).
    let representation = negotiate::representation(accept);
    if representation == Representation::Json
        && meta.kind == Kind::RdfSource
        && let Ok(record) = faithful::decode(&quads, &node)
    {
        return Ok(LdpOutcome {
            body: serde_json::to_vec(&record).map_err(|e| LdpError::Store(e.to_string()))?,
            media_type: "application/json".to_string(),
            syntax: conditional::JSON,
            description,
            version,
            modified,
        });
    }
```

and replace `let format = syntax::negotiate(accept);` with:

```rust
    let format = match representation {
        Representation::Rdf(format) => format,
        Representation::Json => syntax::negotiate(accept),
    };
```

- [ ] **Step 5: Run them to verify they pass**

Run: `cargo test -p brolly-solid > /tmp/t.log 2>&1; echo exit=$?; grep -E "test result|FAILED" /tmp/t.log` — expect `exit=0` (the existing `ldp_conformance`, `acl_control` and `ldp_nonrdf` suites included: none asks for `application/json`).
Run: `cargo test -p brolly-domain > /tmp/t2.log 2>&1; echo exit=$?` — expect `exit=0`.

- [ ] **Step 6: The HTTP tests**

Append to `server/tests/xrpc.rs`:

```rust
#[tokio::test]
async fn a_record_answers_json_when_json_is_preferred_and_turtle_otherwise() {
    let h = harness().await;
    let (_, cookie) = a_member(&h, "alice").await;
    create(&h, &cookie, "com.example.thing", &tid(1), a_hard_record()).await;
    let path = path_of("com.example.thing", &tid(1));

    // Fidelity, the JSON half: GET JSON equals getRecord's value.
    let json = pod_request(&h, "GET", &path, None, &[("accept", "application/json")], None).await;
    assert_eq!(json.status, StatusCode::OK, "{}", json.text());
    assert_eq!(json.content_type.as_deref(), Some("application/json"));
    assert_eq!(json.json(), record_value(&h, "com.example.thing", &tid(1)).await);
    let tag = json.header("etag").unwrap().to_string();
    assert!(tag.ends_with(".json\""), "{tag}");
    assert!(json.header("last-modified").is_some());
    assert!(json.headers.get_all("vary").iter().any(|v| v.to_str().unwrap().contains("Accept")));

    for accept in [None, Some("*/*"), Some("application/json, text/plain, */*"), Some("application/json;q=0.5, text/turtle")] {
        let headers: Vec<(&str, &str)> = accept.map(|a| ("accept", a)).into_iter().collect();
        let r = pod_request(&h, "GET", &path, None, &headers, None).await;
        assert_eq!(r.content_type.as_deref(), Some("text/turtle"), "{accept:?}");
    }

    let head = pod_request(&h, "HEAD", &path, None, &[("accept", "application/json")], None).await;
    assert_eq!(head.status, StatusCode::OK);
    assert_eq!(head.content_type.as_deref(), Some("application/json"));
    assert_eq!(head.header("etag"), Some(tag.as_str()));

    let r = pod_request(&h, "GET", &path, None, &[("accept", "application/json"), ("if-none-match", tag.as_str())], None).await;
    assert_eq!(r.status, StatusCode::NOT_MODIFIED);
    let turtle_tag = pod_request(&h, "GET", &path, None, &[], None).await.header("etag").unwrap().to_string();
    let r = pod_request(&h, "GET", &path, None, &[("accept", "application/json"), ("if-none-match", turtle_tag.as_str())], None).await;
    assert_eq!(r.status, StatusCode::OK, "a cached Turtle tag never revalidates JSON");
}

#[tokio::test]
async fn json_on_what_has_no_json_form_answers_as_before() {
    let h = harness().await;
    let (_, cookie) = a_member(&h, "alice").await;
    create(&h, &cookie, "app.bsky.feed.post", &tid(1), post("listed")).await;
    let r = pod_request(&h, "PUT", "/~/doc", Some(&cookie), &[],
        Some(("text/turtle", "<> <https://example.org/p> \"v\" ."))).await;
    assert!(r.status.is_success(), "{}", r.text());
    for (path, as_owner) in [("/~/doc", true), ("/~/app.bsky.feed.post/", false), ("/profile", false), ("/.well-known/solid", false)] {
        let who = as_owner.then_some(cookie.as_str());
        let r = pod_request(&h, "GET", path, who, &[("accept", "application/json")], None).await;
        assert_eq!(r.status, StatusCode::OK, "{path}: {}", r.text());
        assert_eq!(r.content_type.as_deref(), Some("text/turtle"), "{path}");
    }
}
```

Run: `DOCKER_HOST=unix:///Users/nk/.orbstack/run/docker.sock cargo test -p brolly-server --test xrpc json > /tmp/t.log 2>&1; echo exit=$?; grep -E "^test |test result" /tmp/t.log`
Expected: `exit=0`. (Against Step 4 stashed, the first fails on `text/turtle` ≠ `application/json`; the second passes either way — it pins that nothing else moved.)

- [ ] **Step 7: Checks, the full suite, commit**

```bash
git add domain/src/syntax.rs adapters/solid/src/negotiate.rs adapters/solid/src/lib.rs \
  adapters/solid/src/conditional.rs adapters/solid/src/ldp.rs adapters/solid/tests/json_form.rs \
  server/tests/xrpc.rs
git commit -m "feat(solid): a faithful resource answers JSON with the JSON it was written from (H4)

A core rule naming no protocol: a faithful resource answers JSON, when
preferred strictly over every RDF match, with the decode of its own
graph — getRecord's value for a record, AS2 for a note. */* counts as
Turtle, so axios's default is unchanged; anything else answers as
before, no 406. Its own ETag token keeps Turtle tags from revalidating it.

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
git push
```

### Task 3.3: Close the part (docs)

**Files:**
- Modify: `docs/specs/2026-12-01-atproto-records-as-resources.md` (Status)
- Modify: `docs/specs/2026-09-17-interop-roadmap.md` (stage 4 paragraph, part b and c rows)
- Modify: `docs/specs/2026-11-26-atproto-data-model-and-lexicons.md` (the strictness list gains H5)
- Modify: `server/src/account.rs` (the Developers page's ATProto group: a Records row — SPEC CONFLICT 4)
- Test: `server/tests/dashboard.rs`

- [ ] **Step 1: The member-facing row (test first)**

In `server/tests/dashboard.rs`, `the_developers_page_lists_the_members_connection_details`, add `format!("{ROOT}app.bsky.feed.post/"),` to the `for value in [...]` list, and after the loop:

```rust
    assert!(reply.body.contains("does not reach Bluesky"), "the records row says what a Solid edit does");
```

Run: `DOCKER_HOST=unix:///Users/nk/.orbstack/run/docker.sock cargo test -p brolly-server --test dashboard developers > /tmp/t.log 2>&1; echo exit=$?` — expect `exit=101` (`missing https://alice.brolly.test/~/app.bsky.feed.post/`).

In `server/src/account.rs`, the ATProto `DetailGroup`'s `details`, after the `PDS` detail:

```rust
                Detail {
                    label: "Records",
                    value: format!("{}app.bsky.feed.post/", routing::storage_root(username, base)),
                    hint: "What you write through ATProto — your posts are here — is public in \
                           your pod, one resource per record at /~/{collection}/{rkey}. Changing \
                           or deleting one with a Solid app does not reach Bluesky yet. A \
                           collection folder you empty and delete comes back, public again, \
                           with your next record there.",
                },
```

Re-run the test — expect `exit=0`.

- [ ] **Step 2: The spec's Status**

Extend the `**Status:**` paragraph of `docs/specs/2026-12-01-atproto-records-as-resources.md`: `Implemented {date}: H5, H0, H6, H8, H1–H3, H7, H4, in that order (docs/plans/2026-12-01-atproto-records-as-resources.md). Decision C supersedes ADR 0022's "one-time upgrade on pod open". The member-facing statement is the Developers page's Records row; the front end's docs (brolly.id) are a follow-up. Next Solid hardening: listing bounds, and a cached usage figure for within_quota. Follow-ups: (a) RDF/XML output is malformed for a predicate whose fragment has no valid XML local-name ending — H0's escaping makes non-ASCII keys such as `ключ` hit it (keys `""` and `"123"` already did); (b) H0 changes how a stored raw key containing `%` decodes — Decision C covers development pods.` Add one sentence per divergence the execution found from this plan, if any.

- [ ] **Step 3: The roadmap**

In `docs/specs/2026-09-17-interop-roadmap.md`:
- the paragraph at ~line 105 (edit it by meaning, not by exact string: the sentence wraps across lines and the path is in backticks): `Stage 4's ATProto part a (the data model, held) is implemented (2026-12-01).` becomes `Stage 4's ATProto parts a (the data model, held) and b (records as resources) are implemented (2026-12-01 and {date}).`, and `Next: stage 4's ATProto part b (records as /~/{collection}/{rkey} resources) and the rest of that half` becomes `Next: stage 4's ATProto part c (one write path) and the rest of that half`;
- row b: replace `, existing \`at://\` graphs migrated on pod open` with `; no migration — development pods are resynced (\`brolly-admin atproto resync\`)`, and its State `Next` with `**Implemented, {date}** (\`docs/specs/2026-12-01-atproto-records-as-resources.md\`)`;
- row c: State `—` becomes `Next`.

- [ ] **Step 4: The 4a spec's strictness list**

In `docs/specs/2026-11-26-atproto-data-model-and-lexicons.md`, Rollout, after the `**\`datetime\` is also stricter…**` bullet, add:

```markdown
- **Record keys ending `.acl` or `.meta` are refused** (stage 4b, H5,
  Decision D): a record is the resource `/~/{collection}/{rkey}`, and such
  a key would name a Solid auxiliary resource. The reference accepts them.
```

- [ ] **Step 5: Checks, the full suite, commit**

Run the pre-commit checks and the full suite (House rules); `./tools/check-doc-paths.sh` must pass — the spec path the roadmap now cites exists.

```bash
git add docs/specs/2026-12-01-atproto-records-as-resources.md docs/specs/2026-09-17-interop-roadmap.md \
  docs/specs/2026-11-26-atproto-data-model-and-lexicons.md server/src/account.rs server/tests/dashboard.rs
git commit -m "docs: stage 4b is done — records are Solid resources

The roadmap marks part b implemented and part c next, and drops the
migration Decision C declined. The 4a spec's strictness list gains H5.
The Developers page says where records live, that they are public, that
a Solid edit does not reach Bluesky until part c, and what an emptied
and deleted collection does.

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
git push
```

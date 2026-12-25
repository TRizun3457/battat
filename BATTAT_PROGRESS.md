# Battat Audit Progress

> **Document status:** This file is a chronological log of Phases 1, 2.1, 2.2, and 3. The latest authoritative security status, fixes, verification results, and remaining risks are in **Phase 3 — Final Security Audit, Bug-Fix Pass, and Upstream CI Verification** at the end of this document. Earlier sections are preserved as historical records and some interim statements (for example missing `protoc`, cached Windows ACL verification, and unimplemented orphan `.json` cleanup) were superseded by Phase 3.

## Repository State

- Repository: `C:\Users\TRizun3457\Downloads\battat`
- Audited HEAD: `3072170` (`что то типа исправлений`)
- Git status before report creation: clean (`git status --short` produced no output)
- No commits, source edits, Cargo/lint changes, CI changes, or test edits were made.
- Created report files:
  - `BATTAT_AUDIT.md`
  - `BATTAT_PROGRESS.md`
- Current reported change set: only the two report files above (untracked files at the time of writing).

## Phase 1 Audit Status

**Status: COMPLETE — read-only audit finished; no fixes implemented.**

Completed work:

- Read workspace manifests, all five crate source trees, existing tests, CI/release workflows, README, and TODO.
- Verified the eight prior findings against the current `3072170` source.
- Re-ran formatting, Clippy, check, and test commands; captured the local `protoc` verification blocker.
- Checked lint configuration and the historical `assert_is_empty` lint, including the current `assertions_on_result_states` behavior.
- Produced `BATTAT_AUDIT.md` with executive summary, prior-finding verification, prioritized findings, evidence, recommended fixes, regression-test requirements, lint/warning notes, platform concerns, and verification limitations.

### Prior Finding Verification Summary

| # | Prior finding | Status |
|---|---|---|
| 1 | Windows atomic file replacement | Already fixed (residual durability note) |
| 2 | IPC server timeouts/incomplete messages | Partially confirmed |
| 3 | GUI sync state (`DaemonReady`/`is_synced`) | Confirmed |
| 4 | Partial encryption key writes | Confirmed |
| 5 | Backup/corrupted configuration recovery | Partially confirmed |
| 6 | Temporary Xray config cleanup/permissions | Partially confirmed |
| 7 | Sensitive information in logs | Already fixed (residual path-logging note) |
| 8 | Concurrent daemon instances/file cleanup races | Partially confirmed |

### Findings Requiring Fixes

Counts: **P0: 0, P1: 6, P2: 3, P3: 3**.

#### P1 — High

- **P1-1:** Default injected HTTP/SOCKS inbounds omit `listen`, so Xray can bind unauthenticated proxy listeners on all interfaces (`preprocess.rs:35-59`, `settings.rs:29-42`).
- **P1-2:** `extract_rules` uses the proxy domain/IP lists for block and direct rules; `direct_domain` also includes both proxy domain and IP (`preprocess.rs:70-161`).
- **P1-3:** `ensure_key_file` writes the final key path non-atomically without `sync_all` or failure cleanup; `read_key_file` re-applies Windows ACLs on every read and can reject a valid key if `whoami`/`icacls` fails (`storage/crypto.rs:101-151`, `:170-228`).
- **P1-4:** `DaemonReady` and `finish_delete` set `is_synced = true` before checking error responses, re-enabling daemon-dependent/destructive controls while state is uncertain (`ui/app.rs:158-179`, `:409-445`).
- **P1-5:** IPC server has no read/operation/write timeout, body `read_exact` is not cancellable by shutdown, and `JoinSet` shutdown can wait indefinitely for a partial request (`battat_ipc/src/server.rs:38-152`).
- **P1-6:** No single-instance guard; IPC listener uses `try_overwrite(true)` and ctrl-c shutdown does not explicitly stop/await the IPC server (`battat_daemon/src/main.rs:14-37`, `battat_ipc/src/server.rs:108-111`).

#### P2 — Medium

- **P2-1:** Corrupt settings cause `app()`/`main()` to exit before the `boot()` fallback; persistent data is read twice; legacy migration ordering can leave plaintext in `config.toml`; corruption backup lacks `sync_all` (`ui/main.rs:23-28`, `ui/app.rs:30-42,65-75`, `storage/file.rs:113-154,216-268,284-314`).
- **P2-2:** Managed Xray install trusts nonempty binary/version sidecar without re-verifying a pinned hash, adopts arbitrary binaries, fetches checksum from the same release endpoint, extracts in place, can leave `.part` on errors, and only warns on non-atomic version-sidecar failure (`xray_dl.rs:112-167,169-206,232-295`).
- **P2-3:** Temporary Xray config lock is created before being locked, racing with stale cleanup; cleanup scans only `.lock` files, so orphan `.json` secrets can persist. Windows ACL is applied after file creation; config lacks `sync_all`; no Windows ACL test (`battat_daemon/src/handlers.rs:143-214,226-268,328-427`).

#### P3 — Low / Hardening / Product Decisions

- **P3-1:** Non-Linux/Windows `set_sys_proxy()` has no parameter while Windows/Linux take `SysproxyInfo`; `proxy_mode` is UI-only and does not call `battat_platform`; Linux backends are stubs except gsettings, and `shell_cmd` has no timeout (`battat_platform/src/sysproxy/router.rs:26-42`, `linux/mod.rs:57-91`, `battat_app/Cargo.toml:30-32`).
- **P3-2:** Adaptive profile is unconditionally enabled via `AdaptiveConfig::default()` with a hard-coded Google probe URL and no persisted setting; needs product/privacy decision (`adaptive.rs:7-29`, `preprocess.rs:224-238`).
- **P3-3:** Residual durability/diagnostics gaps: no parent-directory fsync after atomic rename, backup lacks `sync_all`, some generic error logs include filesystem paths, Xray version sidecar is non-atomic (`storage/file.rs:99-144,249-252`, `ui/app.rs:181-187`, `xray_dl.rs:162-164,288-292`).

### Fix Application Status

- Fixes implemented: **none** (Phase 1 was restricted to read-only audit/reporting).
- Source modifications: **none**.
- Regression tests added: **none** (requirements are documented in `BATTAT_AUDIT.md` for a later implementation phase).

## Commands Executed and Results

Toolchain observed:

```text
rustc 1.97.1 (8bab26f4f 2026-07-14)
cargo 1.97.1 (c980f4866 2026-06-30)
installed targets: x86_64-pc-windows-msvc
protoc: not found on PATH
```

### Required Commands

| Command | Exit | Result |
|---|---:|---|
| `cargo fmt --check` | 0 | Formatting passes |
| `cargo fmt --all --check` / `cargo fmt --all -- --check` | 0 | Formatting passes |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | 101 | Blocked in `battat_xray` custom build script: `Could not find protoc`; did not reach linting |
| `cargo check --workspace --all-targets --all-features` | 101 | Same missing `protoc` build-script failure |
| `cargo test --workspace --all-features` | 101 | Same missing `protoc` build-script failure |

Exact failure summary captured from `cargo test --workspace --all-features` and the all-features Clippy/check commands:

```text
error: failed to run custom build command for `battat_xray v0.1.0`
...
Error: Custom { kind: NotFound, error: "Could not find `protoc`. If `protoc` is installed, try setting the `PROTOC` environment variable to the path of the `protoc` binary. ..." }
```

### Fallback Verification (Runnable Locally)

| Command | Exit | Result |
|---|---:|---|
| `cargo clippy --workspace --all-targets -- -D warnings` | 0 | Finished successfully; no warnings |
| `cargo check --workspace --all-targets` | 0 | Finished successfully; no warnings |
| `cargo clippy -p battat_app --all-targets --all-features -- -D warnings` | 0 | Finished successfully; no warnings |
| `cargo test --workspace` | 0 | Passed: `battat_app` 33, `battat_daemon` 3, `battat_ipc` 4, `battat_platform` 5, `battat_xray` 2; doc-tests 0 each |
| `cargo test -p battat_app --all-features` | 0 | Passed: 33 tests |

### Lint Configuration Investigation

- `git log --oneline -S 'assert_is_empty' -- Cargo.toml` showed it was added in initial commit `dd3ffc8` and removed in current HEAD `3072170`.
- `cargo clippy -p battat_app --all-targets -- -W clippy::assert_is_empty` reported `warning[E0602]: unknown lint: clippy::assert_is_empty`; current `Cargo.toml` does not configure it.
- Current `Cargo.toml` retains `assertions_on_result_states = "warn"`; runnable Clippy passes with no warnings. Existing tests use `unwrap_err()`/pattern matching and direct collection assertions such as `assert!(temp_files.is_empty())`, which is idiomatic for collection state. No lint configuration was changed or suppressed.

## Verification Blocker and Remaining Work

### Immediate Blocker

Install `protoc` locally or set `PROTOC` to its path, then rerun the three required all-features commands so `battat_xray` with `grpc` is actually compiled and linted/tested:

1. `cargo clippy --workspace --all-targets --all-features -- -D warnings`
2. `cargo check --workspace --all-targets --all-features`
3. `cargo test --workspace --all-features`

CI installs `protoc` via `arduino/setup-protoc@v3` (`.github/workflows/ci.yml:49-70`). The release workflow builds default features (`.github/workflows/release.yml:52-53`), and `battat_xray/build.rs:90-103` returns early when `CARGO_FEATURE_GRPC` is unset, so the missing local tool is not a confirmed release-workflow failure.

### Deferred Audit/Fix Work

1. Apply and review fixes for all P1 findings first, starting with P1-1 (bound default inbounds to loopback) and P1-2 (routing list separation), then P1-3/P1-4/P1-5/P1-6.
2. Address P2 findings (config recovery/migration, Xray installer integrity/staging, temp config race/permissions/durability).
3. Add every required regression test documented in `BATTAT_AUDIT.md`, including Windows-specific ACL/atomic-replace/cleanup tests and a stalled-IPC-client shutdown test.
4. Decide product behavior for P3-1 system-proxy wiring and P3-2 adaptive-profile defaults; apply P3-3 durability/diagnostics hardening as time permits.
5. Run cross-platform CI (Linux and Windows; macOS compile check if supported) and the full all-features commands after fixes.
6. Confirm before any later phase that only intended source/report changes are present; this phase intentionally left all application source untouched.

## Final Worktree Check

Final `git status --short` output:

```text
?? BATTAT_AUDIT.md
?? BATTAT_PROGRESS.md
```

`git diff --stat` was empty, confirming no tracked/source files were modified. The two reports remain untracked; nothing was staged or committed, and no application source, Cargo, CI, or test files were changed during this read-only audit.

## Phase 2.1 — Security and Routing Fixes (P1-1 and P1-2)

### Status

**COMPLETE for available verification — P1-1 and P1-2 implemented and covered by regression tests.** The requested all-features commands remain blocked locally by the missing `protoc` tool; this is unchanged from Phase 1 and is recorded below.

- Baseline inspection confirmed HEAD `3072170` and no tracked source changes before this phase (only the untracked Phase 1 reports existed).
- Only P1-1 and P1-2 were implemented.
- No commit or push was created.
- No Cargo dependency, CI workflow, lint configuration, or audit report content was changed.

### P1-1 Implementation — Loopback Inbounds

**File:** `crates/battat_app/src/preprocess.rs`

- Added `LOOPBACK_LISTEN = "127.0.0.1"` and shared tag constants `HTTP_INBOUND_TAG = "http-in"` and `SOCKS_INBOUND_TAG = "socks-in"`.
- Both injected HTTP and SOCKS inbounds now explicitly set `listen: Some("127.0.0.1")`.
- Existing ports, protocol, tags, and sniffing configuration are unchanged (`http-in` 10809, `socks-in` 10808 by default).
- `inject_inbounds` now starts from the configuration's existing inbounds, removes only Battat-managed inbounds identified by the two managed tags, and appends the newly generated Battat inbounds. Unrelated user-defined inbounds are preserved, and repeated preprocessing does not duplicate managed inbounds.
- No new setting, UI control, or configurable non-loopback mechanism was introduced.

### P1-2 Implementation — Routing Rule Sources

**File:** `crates/battat_app/src/preprocess.rs`

- `extract_rules` now reads `proxy`, `block`, and `direct` entries independently.
- Domain and IP rules remain separate for every category:
  - `proxy_domain` ← `proxy.domain`; `proxy_ip` ← `proxy.ip`; outbound `proxy`
  - `block_domain` ← `block.domain`; `block_ip` ← `block.ip`; outbound `block`
  - `direct_domain` ← `direct.domain` only; `direct_ip` ← `direct.ip` only; outbound `direct`
- Existing six-rule ordering for all `RoutingOrder` variants and existing empty-list filtering are preserved.
- Default `RoutingSettings` still emits the `LOCAL_IPS` list as a direct IP rule.
- Existing adaptive preprocessing remains untouched; its established behavior rewrites proxy-target rules to `balancerTag: "adaptive-balancer"` in the final generated configuration. Tests validate the final configuration with that behavior accounted for.

### Changed Files

- `crates/battat_app/src/preprocess.rs` — P1-1/P1-2 implementation and five regression tests.
- `BATTAT_PROGRESS.md` — this Phase 2.1 record.
- `BATTAT_AUDIT.md` — unchanged from Phase 1.

### Added Regression Tests

All five tests exercise `preprocess_xray_config` and assert on the actual serialized final configuration:

1. `preprocess::tests::default_injected_inbounds_listen_on_loopback`
   - Verifies default HTTP/SOCKS inbounds both contain explicit `listen: "127.0.0.1"` in serialized JSON (two occurrences).
   - Verifies existing ports, tags, protocols, and sniffing remain unchanged.
2. `preprocess::tests::injected_inbounds_preserve_unrelated_inbounds`
   - Verifies an unrelated user-defined inbound is preserved exactly.
   - Verifies a stale managed `socks-in` inbound is replaced with one loopback-bound `socks-in` rather than duplicated.
3. `preprocess::tests::distinct_routing_entries_use_their_own_lists_and_preserve_order`
   - Uses distinct proxy/block/direct domain and IP values.
   - Iterates all six `RoutingOrder` variants and verifies exact final rule sequence, source lists, and targets (`block`/`direct` outbound tags and adaptive balancer target for proxy rules).
   - Confirms block rules never contain proxy values and direct-domain/direct-IP rules stay separate.
4. `preprocess::tests::empty_routing_lists_are_filtered`
   - Verifies partially empty and fully empty routing entries emit no empty/duplicate rules and preserve only non-empty entries plus the existing adaptive fallback where generated.
5. `preprocess::tests::default_local_ips_remain_routed_directly`
   - Verifies default settings emit the complete `LOCAL_IPS` direct IP rule with no domain field.

### Phase 2.1 Verification Commands and Results

`protoc` availability check: `Get-Command protoc` found no executable (`PROTOC_NOT_FOUND`). No global environment changes were made.

| Command | Exit | Result |
|---|---:|---|
| `cargo fmt --all -- --check` | 0 | Formatting passes |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | 101 | Blocked in `battat_xray` build script: `Could not find protoc`; did not reach linting |
| `cargo check --workspace --all-targets --all-features` | 101 | Same missing `protoc` build-script failure |
| `cargo test --workspace --all-features` | 101 | Same missing `protoc` build-script failure |
| `cargo clippy --workspace --all-targets -- -D warnings` | 0 | Passed with no warnings |
| `cargo check --workspace --all-targets` | 0 | Passed with no warnings |
| `cargo test --workspace` | 0 | Passed: `battat_app` 38 (33 existing + 5 new), `battat_daemon` 3, `battat_ipc` 4, `battat_platform` 5, `battat_xray` 2; doc-tests 0 each; total 52 |
| `cargo clippy -p battat_app --all-targets --all-features -- -D warnings` | 0 | Passed with no warnings |
| `cargo test -p battat_app --all-features` | 0 | Passed: 38 tests |
| `cargo test -p battat_app preprocess::tests` | 0 | Passed: 5 targeted preprocess tests |

The all-features commands fail before linting/testing with the same missing-`protoc` build-script error documented in Phase 1. Cargo's captured `$LASTEXITCODE` was 101. CI installs `protoc`; the release workflow builds default features without `grpc`.

### Remaining Limitations and Untouched Scope

- Exact all-features Clippy/check/test verification for the `battat_xray` `grpc` feature cannot complete locally without `protoc`.
- No live Xray binary was run; loopback binding is verified through the generated serialized configuration, which explicitly sets `listen: "127.0.0.1"` on both injected inbounds.
- Only the Windows Rust target is installed locally; Linux/macOS runtime behavior was not exercised.
- Existing adaptive profile behavior was not modified.
- **P1-3, P1-4, P1-5, P1-6 and all P2/P3 findings remain untouched**, including crypto key handling, GUI synchronization, IPC server timeouts, daemon single-instance behavior, corrupt-config startup, Xray download integrity, temporary config cleanup, platform sysproxy, and durability/diagnostics items.

### Phase 2.1 Worktree State

Final `git status --short`:

```text
 M crates/battat_app/src/preprocess.rs
?? BATTAT_AUDIT.md
?? BATTAT_PROGRESS.md
```

`git diff --stat` shows only `crates/battat_app/src/preprocess.rs` changed (378 insertions, 7 deletions), including the source fixes and tests. `git diff --check` reports no whitespace errors. No commit or push was performed.

## Phase 2.2 — Remaining P1 Fixes (P1-3 through P1-6)

> **Superseded in part by Phase 3:** The Windows key-permission cache and `whoami`/`icacls` descriptions below are historical from Phase 2.2; Phase 3 replaced the crypto implementation with native handle-based Windows ACL verification/repair without caching or external commands. Orphan `.json` cleanup and identity-validated daemon config/lock cleanup were implemented in Phase 3. The `protoc` all-features blocker was resolved locally in Phase 3 using a downloaded `PROTOC` binary; Linux CI remains unexecuted.

### Status

**IMPLEMENTED for available verification — expanded Phase 2.2 scope is implemented with regression tests, including final targeted security review passes.** P1-3, P1-4, P1-5, and P1-6 plus the expanded daemon Xray lifecycle, app persistence/sync, key-permission/stale-temp, and P2 IPC client/server items are covered. The latest review pass hardened daemon temporary Xray artifacts: lock ownership is established with create-new followed immediately by `try_lock` before permission restriction or data writes, cleanup is armed only after ownership, stale cleanup rejects symlinks/reparse points and validates handle identity, `Stop` has a bounded timeout that preserves `Running` state/files on expiry, Windows ACLs use native Win32 Security APIs instead of `whoami`/`icacls`, and the config is `sync_all`ed. The preceding review pass replaced weak Windows metadata comparisons with `GetFileInformationByHandle` volume-serial/file-index identity validation, added Unix `O_NOFOLLOW` for IPC lock-file opens, added native Windows verification/repair of the `ipc-locks` directory DACL (protected per-user ACL; inherited permissions are not assumed safe), and added platform-specific regression tests. The prior review pass moved key-temp lock acquisition before permission restriction and corrected the disconnected-deletion documentation to match the `is_synced == true` rollback behavior. Default-feature formatting, check, Clippy, and all 125 workspace tests pass fresh; `battat_app --all-features` passes 67 tests. All-features workspace commands remain blocked locally by missing `protoc` (`battat_xray` build script, exit 101), unchanged from Phases 1 and 2.1.

- Branch: `main`
- HEAD: `3072170d47bcafc6510bc3806f8e738f713f09a0`
- No commit, push, reset, or history rewrite was performed.
- Phase 2.1 changes and all five `preprocess.rs` tests remain intact and passing.
- Audit P2-1/P2-2 and P3 findings remain out of scope and untouched; the expanded spec's P2 IPC client/server items were implemented, and the P2-3 daemon temporary-Xray-config lock/cleanup/permission/durability review items were fixed (orphan `.json` scanning policy remains unimplemented and is recorded as a residual gap).

### Changed Files

- `crates/battat_app/src/storage/crypto.rs` — P1-3 key-file creation/replacement hardening, secure existing-key permission verification/repair, safe stale key-temp cleanup, removal of ACL commands from reads, keyring persistence rules, and tests.
- `crates/battat_app/src/comms.rs` — `ping_daemon()` status/reconciliation helper.
- `crates/battat_app/src/ui/message.rs` — `DaemonStatus` and `ReconcileDaemon` messages plus sync-generation fields on async daemon/delete messages.
- `crates/battat_app/src/ui/state.rs` — `sync_generation` tracking for stale-response rejection.
- `crates/battat_app/src/ui/app.rs` — P1-4 synchronization reducer logic, persistence-result/rollback deletion handling, safe disconnected deletion, stale-generation rejection, unsynchronized-action guards, reconciliation/retry tasks, and expanded reducer tests.
- `crates/battat_app/src/ui/main_page/conn_panel.rs` — manual "Retry daemon sync" control while unsynchronized.
- `crates/battat_ipc/src/client.rs` — expanded P2 client hardening: explicit zero-length rejection, bounded connect/response timeout seams, request validation, and tests.
- `crates/battat_ipc/src/server.rs` — P1-5 per-stage timeouts, cancellation, connection limit, bounded client shutdown, P1-6 safe endpoint ownership/stale recovery, cross-process endpoint recovery lock, bounded accept-error backoff/termination; hardened endpoint lock with Windows `GetFileInformationByHandle` identity checks, Unix `O_NOFOLLOW`, native Windows directory ACL verification/repair, and security/cross-process tests.
- `crates/battat_ipc/src/tests.rs` — timeout, shutdown, malformed-frame, concurrency-limit, write-failure, live/stale endpoint, and concurrent endpoint recovery tests.
- `crates/battat_daemon/src/instance.rs` — new OS-backed single-instance lock with cross-process tests.
- `crates/battat_daemon/src/main.rs` — instance-lock acquisition and ordered Ctrl+C shutdown/awaiting/cleanup.
- `crates/battat_daemon/src/handlers.rs` — expanded confirmed Xray lifecycle/termination/startup checks, retryable `Stop` with bounded termination timeout, independent exit detection on `Ping`, ownership-safe temporary artifact creation/cleanup, no-follow handle-validated stale cleanup, native Windows private ACL enforcement, synced config writes, shutdown tests, and helper-process lifecycle tests.
- `crates/battat_daemon/Cargo.toml`, `crates/battat_ipc/Cargo.toml`, `Cargo.lock` — added workspace `directories` dependency to `battat_daemon` and `battat_ipc` for per-user data-directory paths (daemon instance lock and IPC endpoint lock directory); both crates also use target-specific `libc` (Unix `O_NOFOLLOW`) and `windows-sys` (native Windows file identity and ACL APIs), with workspace dependency declarations in root `Cargo.toml`.
- `BATTAT_PROGRESS.md`, `BATTAT_AUDIT.md` — expanded Phase 2.2 documentation/status updates.
- `crates/battat_app/src/preprocess.rs` — Phase 2.1 changes preserved unchanged.

### P1-3 Implementation — Encryption Key File Reliability

- New key files are created in a unique same-directory temporary file with an exclusive file lock acquired immediately after `create_new` and **before** permission restriction or any secret write (`0600` on Unix; existing owner/administrators-only Windows ACL restriction). This closes the window in which concurrent stale-temp cleanup could observe the new temp file as unlocked and remove it; failures release the lock and remove the temp file. Secret bytes are never written before permissions apply.
- Key bytes are written with `write_all`, flushed, and synced with `sync_all`; the temp file is removed on permission-setup/write/flush/sync failure, so no partial final key file is left behind.
- Publication uses `hard_link` from the synced temp file to the final path, atomically creating it without overwriting an existing valid key; parent directory sync is attempted best-effort on Unix.
- An `AlreadyExists` race validates and reads the winning key instead of overwriting it. Corrupt/short or inaccessible existing keys return clear errors and are never silently regenerated.
- `read_key_file` no longer invokes external permission/ACL commands (`whoami`/`icacls`) on every read; intact keys remain readable when permission repair is unavailable.
- New-key creation fails if the fallback file cannot be persisted rather than silently relying on keyring-only storage. Existing keyring keys are still usable during fallback-file failure with an explicit warning about reduced recoverability.
- Existing key permissions are secured on read: Unix checks metadata cheaply and repairs non-`0600` files; Windows verifies/repairs ACLs through a cached once-per-process/path path with a test seam. Repair failure is reported without corrupting or replacing the existing key bytes. Active key temp files hold exclusive locks through publish; stale unlocked `.servers.key.tmp-*` files are removed without deleting active-process temp files.
- Tests cover short/partial writes, temp cleanup, concurrent initialization (8 threads), winner-race preservation, permission setup failure cleanup, existing-key readability without ACL repair, Unix `0644` repair, repair-failure content preservation, practical Windows ACL repair plus call-once cache, stale-expired/active temp cleanup, locked-before-permission-restriction concurrent cleanup race, invalid short-file rejection/recovery, keyring/file persistence failures, and existing-key precedence.

### P1-4 Implementation — Daemon Synchronization State

- Removed optimistic `is_synced = true` assignments before result handling.
- `DaemonReady`/`DaemonStatus` now mark synchronized only after validated successful `Stopped`/`Running` responses and related state updates.
- Transport errors and `IpcResponse::Error` keep controls gated; failed `DaemonReady` operations schedule a one-shot `Ping` reconciliation (`DaemonStatus`) without an infinite retry loop. A manual `ReconcileDaemon` action/button is available when reconciliation fails.
- `finish_delete`: only `Stopped` deletes the server and marks synchronized; transport error, daemon error, and unexpected `Running` leave the server undeleted, clear `pending_delete` consistently, preserve/report an explicit error, and schedule reconciliation. `Running` reports that the daemon is still running and the server was not deleted.
- `delete_selected_server()`/`delete_selected_server_with()` return `Result<(), AppError>`; persistence failure restores the removed server, selection, and selected hash, reports the failure, and remains retryable. After a confirmed daemon shutdown, persistence failure keeps `is_synced = false` because the daemon has stopped. Disconnected deletion persists without requiring daemon shutdown; on save failure it rolls back and reports the error while preserving the existing synchronization state — the regression test expects `is_synced == true` after rollback because daemon state was unchanged.
- `sync_generation` is incremented for async operations; `DaemonReady`, `DaemonStatus`, and `DeleteSelectedServerStopped` carry the generation and stale/out-of-order responses are ignored. Dangerous actions remain gated on confirmed synchronization, and `ReconcileDaemon` clears stale pending-delete state before requesting fresh state.
- Reducer-level guards reject delete, switch, toggle, and clipboard import actions while unsynchronized; the existing UI controls remain gated by `is_synced`.
- Directed reducer tests cover failed/successful `DaemonReady`, failed `DaemonStatus` without retry loops, failed/successful delete and recovery, manual reconciliation, unsynchronized action refusal, failed import error handling, persistence failure rollback, disconnected deletion failure, stale daemon responses, and stale delete responses.

### P1-5 Implementation — IPC Server Limits and Shutdown

- Added configurable per-stage timeouts (default 10 s) for request header read, request body read, command execution, and response write; all stages are cancellable by shutdown.
- Rejects zero-length frames and oversized frames before allocating the request body, reports invalid/corrupt frames cleanly, and enforces a default maximum of 64 concurrent connections.
- Shutdown stops accepting, cancels in-flight reads/commands/writes, waits up to a bounded grace period (default 2 s), then aborts and drains remaining client tasks so stalled partial clients cannot hang shutdown.
- Response write logic accepts a generic async writer to test timeout and cancellation promptly; closed-peer write failure is verified not to stop the server.
- Tests cover idle/incomplete-header/partial-body/command/write timeouts, stalled-client and pending-command shutdown cancellation, malformed/zero/oversized/corrupt frames, connection limits, concurrent clients, and write failure recovery.

### P1-6 Implementation — Single Instance and Daemon Lifecycle

- Added `InstanceLock` (`daemon.lock` in the per-user Battat data directory) using an OS file lock held for the daemon lifetime. A second instance returns cleanly with a warning and does not run cleanup, start IPC/Xray, or disturb the live owner's files.
- Cross-process tests verify live lock rejection, stale unlocked lock-file recovery, lock release after clean/forced owner termination, and preservation of unrelated files.
- IPC listener creation uses non-overwriting options; a live endpoint is probed and protected with an `AddrInUse` error, while an unreachable stale endpoint is explicitly reclaimed after the probe fails. Tests verify a second listener cannot displace a live listener and restart succeeds after clean exit.
- Ctrl+C/exit invokes `IPC_SERVER.stop()`, awaits server shutdown up to 5 s then aborts if needed, awaits `shutdown_daemon()` for child/temp cleanup, and drops the instance lock only after cleanup. Shutdown test verifies the child process state is cleared and owned temp config/lock files are removed.
- Expanded Xray process lifecycle: daemon never transitions to `Idle` before confirmed termination; failed termination preserves `Running` state, child ownership/resources, and temp files and allows retryable `Stop`; `Ping`/status detect independent or non-zero child exit and clean resources; startup performs a bounded post-spawn early-exit check and reports the exit code; repeated start/stop and start-while-running cycles clean each previous child/config/lock; helper-process tests do not require installed Xray.

### P2 Daemon Temporary Xray Config Hardening (Review Follow-up)

- Temporary lock files are created with `create_new(true)` and immediately locked with an exclusive `try_lock()` before restrictive permissions are applied; config files are created exclusively, restricted, then written with `write_all` + `flush` + `sync_all`. No temporary config data is written before permissions are restricted.
- `TempArtifacts` cleanup is created only after the lock is held and the config file was exclusively created; lock-file `AlreadyExists` retries and config creation failures never delete another operation's lock or config files. Failure cleanup removes only files matching the current operation's owned handles while the lock remains held.
- `cleanup_stale_temp_files_in()` checks metadata/file type, opens with Unix `O_NOFOLLOW` or Windows `FILE_FLAG_OPEN_REPARSE_POINT`, verifies the opened handle matches the path (Unix device/inode; Windows `GetFileInformationByHandle` volume serial/file index), rejects symlinks/reparse points/non-regular files, holds the stale lock across validation and removal of config then lock, and validates the lock path still matches the open handle before deleting.
- `Stop` termination is bounded by `XRAY_STOP_TIMEOUT` (5 s). On timeout, the daemon rechecks `try_wait()` and only cleans up if termination is confirmed; otherwise it returns a timeout error while preserving `Running`, the `Child` handle, and the config/lock files so a later `Stop` can safely retry.
- Windows lock/config permission restriction now uses native Win32 Security APIs (`OpenProcessToken`/`GetTokenInformation`, `ConvertStringSecurityDescriptorToSecurityDescriptorW`, `SetNamedSecurityInfoW`) to install a protected current-user/SYSTEM/Administrators full-control DACL, replacing external `whoami`/`icacls` calls.
- Tests cover existing-lock conflict preservation, active-lock preservation between creation and permission setup, symlink/no-follow stale cleanup, active-process file preservation, stop timeout retention and successful retry cleanup, repeated start/stop cycles alongside another owner's files, and native Windows private-ACL verification.

### P2 Client/Server Implementation (Expanded Spec)

- **Client (`crates/battat_ipc/src/client.rs`)**: zero-length response frames are explicitly rejected as invalid data; connect and response stages use bounded timeout helpers with clear timeout errors; request frames are validated for empty/oversized size before writing; tests cover empty response, connect timeout, response timeout, and oversized request.
- **Server (`crates/battat_ipc/src/server.rs`)**: endpoint probe/reclaim/bind is serialized with a cross-process lock file keyed by endpoint name plus an in-process async mutex (Windows file locks are not reliably exclusive between same-process handles), so concurrent starts cannot displace a live winner's listener; persistent `accept` errors use bounded cancellable exponential backoff and terminate after `MAX_CONSECUTIVE_ACCEPT_ERRORS = 10`; tests cover persistent accept errors, cancellable backoff, and concurrent endpoint recovery using real running accept loops. The endpoint lock file lives in a per-user application-data `ipc-locks` directory (not the shared temp directory), is created with restrictive `0700`/`0600` defaults on Unix, and is opened with `O_NOFOLLOW` for both create-new and existing-file paths (Unix) before device/inode and hard-link validation; on Windows, files are opened with `FILE_FLAG_OPEN_REPARSE_POINT` and delete sharing denied, and the path is re-opened for handle identity validation using `GetFileInformationByHandle` volume serial number plus file index (rejecting reparse points) rather than timestamp/size/attribute comparisons. The Windows `ipc-locks` directory DACL is verified natively via `GetNamedSecurityInfoW`/`GetSecurityDescriptorControl` and repaired with `SetNamedSecurityInfoW` when it is not a protected DACL granting full inheritable access only to the current user, SYSTEM, and Built-in Administrators; inherited permissions are never assumed safe. Regression tests cover pre-existing regular file preservation/permission restriction, non-file paths, Unix symlink lock-file/directory/O_NOFOLLOW rejection, native Windows matching-metadata file-identity distinction, Windows permissive-directory ACL repair, and cross-process exclusivity/release on owner termination. External non-cooperating processes remain a residual TOCTOU risk documented by `interprocess`; the hardening does not eliminate every race from a same-user process able to modify the protected directory, and on Windows `try_overwrite(true)` is a documented no-op for named pipes.
- **Test concurrency**: daemon tests that create global temporary Xray files are serialized with a test-only async guard so snapshots remain deterministic; IPC tests wait for listener readiness before client traffic and avoid connection-limit races with readiness probes.

### Phase 2.2 Verification Commands and Results

`protoc` remained unavailable locally (`Could not find protoc`).

| Command | Exit | Result |
|---|---:|---|
| `cargo fmt --all -- --check` | 0 | Formatting passes |
| `cargo check --workspace --all-targets` | 0 | Finished successfully |
| `cargo clippy --workspace --all-targets -- -D warnings` | 0 | Finished successfully with no warnings |
| `cargo test --workspace --all-targets -- --test-threads=1` | 0 | Passed: `battat_app` 67, `battat_daemon` 22, `battat_ipc` 29, `battat_platform` 5, `battat_xray` 2; total 125 |
| `cargo test -p battat_daemon -- --test-threads=1` | 0 | Passed: 22 daemon tests on Windows (includes new conflict-preservation, create/permission race, symlink/no-follow cleanup, stop-timeout retry, repeated-cycle foreign-owner, and native Windows ACL tests) |
| `cargo test -p battat_app storage::crypto -- --test-threads=1` | 0 | Passed: 19 crypto tests (includes locked-before-permission-restriction cleanup-race test; covered by full workspace run) |
| `cargo test -p battat_ipc -- --test-threads=1` | 0 | Passed: 29 IPC tests on Windows (includes 4 endpoint lock/cross-process tests plus native Windows file-identity and permissive-directory ACL-repair tests; Unix-only symlink/O_NOFOLLOW tests are compiled on Unix only) |
| `cargo test -p battat_app --all-features` | 0 | Passed: 67 tests |
| `git diff --check` | 0 | No whitespace errors (only Git LF/CRLF conversion warnings) |
| `cargo check --workspace --all-targets --all-features` | 101 | Blocked in `battat_xray` build script: missing `protoc` |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | 101 | Same missing `protoc` build-script failure |
| `cargo test --workspace --all-features` | 101 | Same missing `protoc` build-script failure |

Exact all-features failure:

```text
error: failed to run custom build command for `battat_xray v0.1.0`
...
Error: Custom { kind: NotFound, error: "Could not find `protoc`. If `protoc` is installed, try setting the `PROTOC` environment variable to the path of the `protoc` binary. ..." }
```

### Remaining Limitations and Untouched Scope

- Exact all-features Clippy/check/test verification for `battat_xray` with `grpc` cannot complete locally without `protoc`; CI installs it.
- Only the Windows Rust target is installed locally; Linux/macOS runtime behavior (including Unix `O_NOFOLLOW`, Unix symlink tests, `0600`/directory fsync paths, and Unix stale socket reclamation) was not locally executed.
- No live Xray runtime or full GUI/daemon interaction was exercised; daemon child lifecycle uses helper test processes, not installed Xray.
- Audit P2-1/P2-2 and P3-1/P3-2/P3-3 remain out of scope and untouched; expanded spec P2 client/server items and P2-3 daemon temporary-Xray-config lock/cleanup/permission/durability findings were fixed. Orphan `battat-daemon-xray-*.json` files without a corresponding `.lock` file are still not scanned or removed by stale cleanup (documented residual gap); Windows temp-directory ACL inheritance is replaced before writing config data but the shared temp directory itself remains outside the daemon's control.
- The Windows daemon temp-file ACL test verifies the native protected per-user/SYSTEM/Administrators DACL; Windows cleanup symlink coverage exercises `symlink_file` when the test environment permits symlink creation (it succeeded on this Windows run), while Unix `O_NOFOLLOW`/symlink runtime coverage remains unexecuted locally.
- As with other lock-file protocols, a same-user process that can modify the shared temp directory can still race path operations between final validation and deletion; the daemon mitigates cooperating-process races by holding the stale lock across validation/removal and by using create-new plus lock-before-permission ordering.
- Key-file Windows ACL tests are practical tests via `icacls`/test seam; they verify repair flow, call-once caching, and key-content preservation on failure rather than parsing native ACL SIDs directly. The new IPC lock-directory ACL test exercises native Windows DACL verification/repair (using `icacls` only to create the permissive setup condition).
- Windows file identity validation depends on the filesystem providing stable volume serial/file index values through `GetFileInformationByHandle` (normal NTFS/ReFS behavior); directory ACL repair verifies/repairs the `ipc-locks` directory before any lock file is opened, but does not retroactively rewrite the DACL of a pre-existing lock file.
- External non-cooperating processes can still race endpoint reclamation on Unix because `interprocess::try_overwrite(true)` documents an unavoidable check-to-unlink TOCTOU; all Battat daemons are serialized by the hardened per-user endpoint lock, and Windows `try_overwrite` is a no-op. The endpoint lock hardening rejects symlink/non-regular/unsafe pre-existing lock files and uses protected per-user storage, but it does not eliminate all external TOCTOU races (for example, a same-user process able to modify the protected directory could still replace the lock pathname). Windows named-pipe probe timeouts can conservatively treat an unresponsive endpoint as live rather than displace it.

### Phase 2.2 Worktree State

Worktree was left uncommitted. `git diff --check` passed (exit 0; only line-ending conversion warnings).

Final `git status --short`:

```text
 M Cargo.lock
 M Cargo.toml
 M crates/battat_app/src/comms.rs
 M crates/battat_app/src/preprocess.rs
 M crates/battat_app/src/storage/crypto.rs
 M crates/battat_app/src/ui/app.rs
 M crates/battat_app/src/ui/main_page/conn_panel.rs
 M crates/battat_app/src/ui/message.rs
 M crates/battat_app/src/ui/state.rs
 M crates/battat_daemon/Cargo.toml
 M crates/battat_daemon/src/handlers.rs
 M crates/battat_daemon/src/main.rs
 M crates/battat_ipc/Cargo.toml
 M crates/battat_ipc/src/client.rs
 M crates/battat_ipc/src/server.rs
 M crates/battat_ipc/src/tests.rs
?? BATTAT_AUDIT.md
?? BATTAT_PROGRESS.md
?? battat-phase2.2.diff
?? crates/battat_daemon/src/instance.rs
```

Final `git diff --stat` (does not include untracked `instance.rs`, `BATTAT_AUDIT.md`, `BATTAT_PROGRESS.md`, or the pre-existing untracked `battat-phase2.2.diff`):

```text
 Cargo.lock                                       |    6 +
 Cargo.toml                                       |    8 +
 crates/battat_app/src/comms.rs                   |    6 +
 crates/battat_app/src/preprocess.rs              |  385 ++++-
 crates/battat_app/src/storage/crypto.rs          |  903 ++++++++++-
 crates/battat_app/src/ui/app.rs                  |  846 ++++++++++-
 crates/battat_app/src/ui/main_page/conn_panel.rs |   10 +
 crates/battat_app/src/ui/message.rs              |   15 +-
 crates/battat_app/src/ui/state.rs                |    1 +
 crates/battat_daemon/Cargo.toml                  |    7 +
 crates/battat_daemon/src/handlers.rs             | 1808 ++++++++++++++++++++--
 crates/battat_daemon/src/main.rs                 |   53 +-
 crates/battat_ipc/Cargo.toml                     |    7 +
 crates/battat_ipc/src/client.rs                  |  172 ++-
 crates/battat_ipc/src/server.rs                  | 1582 +++++++++++++++++++++-
 crates/battat_ipc/src/tests.rs                   |  710 +++++++++-
 16 files changed, 6157 insertions(+), 362 deletions(-)
```

Phase 2.1's `crates/battat_app/src/preprocess.rs` implementation and all five `preprocess::tests` remain intact and pass. Audit P2-1/P2-2 and P3 findings remain open; expanded Phase 2.2 P2 IPC client/server items and P2-3 daemon temporary-Xray-config lock/cleanup/permission/durability findings are fixed, with orphan `.json` scanning still unimplemented.

## Phase 3 — Final Security Audit, Bug-Fix Pass, and Upstream CI Verification

### Status

**CONDITIONALLY READY** — Windows all-features CI-equivalent verification passes cleanly and all scoped P1/expanded-P2 and P2-3 issues are fixed, but Linux CI could not be executed locally and prior Medium findings P2-1/P2-2 plus Low P3-1/P3-2/P3-3 remain open. This pass independently re-inspected the actual source (not prior audit claims), fixed confirmed remaining security/correctness issues, added regression tests, and ran the exact upstream all-features CI-equivalent commands on Windows. No commit, push, reset, history rewrite, workflow modification, test removal, feature disablement, or warning suppression was performed. The pre-existing untracked `battat-phase2.2.diff` was left untouched.

### Confirmed Issues Fixed in Phase 3

1. **Crypto key-file Windows ACL handling (`crates/battat_app/src/storage/crypto.rs`)** — Replaced the cached once-per-path verification and external-command path with native handle-based Win32 security APIs (`OpenProcessToken`/`GetTokenInformation`, SDDL conversion, `GetSecurityInfo`/`SetSecurityInfo`) operating on the opened key/temp handle. The DACL is checked and repaired to a protected current-user/SYSTEM/Built-in Administrators DACL with DACL protection/inheritance flags; permissions are verified/repaired before reading sensitive key bytes. Repair failure for an existing intact key logs a warning and still allows reading the key; new-key creation still fails if permissions cannot be applied. Added `path_matches_open_file` handle/path identity validation for key reads and temp cleanup, no-follow/reparse rejection, 60 s stale-temp age grace, identity-validated removal preserving replaced paths, and Unix `O_NOFOLLOW`/mode-test coverage. `icacls` appears only in Windows test setup to create a permissive ACE condition.
2. **IPC Windows pre-existing lock-file ACLs (`crates/battat_ipc/src/server.rs`)** — Lock files are opened with `GENERIC_READ | GENERIC_WRITE | WRITE_DAC` and reparse-point open flags; `validate_lock_file` now verifies and repairs the opened lock-file DACL through native handle-based `GetSecurityInfo`/`SetSecurityInfo` (`windows_security::secure_lock_file`) with a protected per-user/SYSTEM/Administrators DACL, in addition to directory ACL verification/repair. Identity checks use `GetFileInformationByHandle` volume serial/file index; Unix validates device/inode and hard links and repairs pre-existing lock-file mode to `0600`; added Windows pre-existing lock-file ACL repair/content-preservation regression test.
3. **Daemon orphan `.json` cleanup and identity-validated cleanup (`crates/battat_daemon/src/handlers.rs`, `core.rs`)** — Added `TempFileIdentity` record for opened config/lock handles and `remove_file_if_identity` so failed-start, `TempArtifacts` drop, and confirmed-stop cleanup validate path/handle identity before deleting, preserving replacement/foreign files. Orphan `battat-daemon-xray-*.json` files without a paired `.lock` are removed only when age >= 60 s after no-follow open and identity validation; recent, active, and paired files are preserved. Added orphan retention/removal and replacement-preservation regression tests.
4. **Daemon instance lock hardening (`crates/battat_daemon/src/instance.rs`)** — Unix opens lock with `O_NOFOLLOW`/`0600`; Windows opens with `FILE_FLAG_OPEN_REPARSE_POINT`; opened handles are validated as regular single-link files and reparse points rejected before any truncate/write. Added hard-link and Windows symlink rejection tests verifying targets are untouched.
5. **Bounded failed-startup reaping (`crates/battat_daemon/src/handlers.rs`)** — Startup-failure cleanup now uses bounded `reap_failed_startup_process(..., XRAY_STOP_TIMEOUT)` instead of an unbounded `wait().await`, with a regression test for a non-exiting helper child. `Stop` continues to preserve `Running`, child handle, and config/lock files on timeout until a confirmed retry.

### Phase 3 Verification Commands and Results (Windows, `rustc 1.97.1`)

`PROTOC` was set to a locally downloaded `protoc.exe` (29.3) for all-features commands. All commands were run fresh after the final source edits.

| Command | Exit | Result |
|---|---:|---|
| `cargo fmt --all -- --check` | 0 | Formatting passes |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | 0 | Finished cleanly, no warnings |
| `cargo test --workspace --all-features` | 0 | 133 tests passed, 0 failed, 0 ignored: `battat_app` 69, `battat_daemon` 27, `battat_ipc` 30, `battat_platform` 5, `battat_xray` 2; doc-tests 0 passed/0 failed |
| `cargo build --workspace --all-features` | 0 | Finished successfully |
| `git diff --check` | 0 | No whitespace errors (only Git LF/CRLF conversion warnings) |

Additional targeted Windows counts observed during this pass: `battat_app` crypto module 21 tests executed (2 additional Unix-only test functions are compiled only on Unix, 23 defined total); `battat_daemon` 27; `battat_ipc` 30. Linux compile/runtime verification is **NOT RUN**: only `x86_64-pc-windows-msvc` is installed locally and WSL/Docker/Podman are unavailable, so Unix-only paths (`O_NOFOLLOW`, Unix symlink tests, `0600` repair, directory fsync, stale socket reclamation) and upstream Linux CI remain unverified locally. `.github/workflows/ci.yml` was inspected and not modified; upstream installs `protoc` and runs fmt check on Linux plus Clippy/test/build with all features on Ubuntu and Windows.

### Final Per-Finding Disposition

| Finding | Disposition |
|---|---|
| P1-1 Injected inbounds | Fixed (loopback-only, managed inbound replacement, tests) |
| P1-2 Routing extraction/orders/local IPs | Fixed (separate proxy/block/direct lists, six orders, empty rules, local direct IPs, tests) |
| P1-3 Encryption key file | Fixed (atomic no-clobber creation, lock-before-permission, native handle Windows ACL repair/verification with no cache/commands, permissions before sensitive reads, safe existing-key handling, symlink/identity-safe cleanup, 60 s stale grace, tests) |
| P1-4 GUI sync/delete | Fixed (success-only sync, generation guards, rollback/failure handling, reconciliation/retry tests) |
| P1-5 IPC server limits/timeouts/shutdown | Fixed (per-stage timeouts, cancellation, frame/connection caps, bounded shutdown, tests) |
| P1-6 Single instance/daemon lifecycle | Fixed (single-instance lock, symlink/hard-link checks, safe endpoint ownership, ordered bounded shutdown, bounded startup reap, lifecycle tests) |
| P2 IPC client | Fixed (empty/oversized frame validation, bounded connect/response timeouts, tests) |
| P2 IPC server | Fixed (hardened per-user endpoint lock directory and lock-file ACLs including pre-existing Windows lock files and Unix `0600` repair, identity checks, bounded accept backoff, cross-process tests) |
| P2-1 Corrupt config/migration | **Open** — not changed in this pass |
| P2-2 Managed Xray installer | **Open** — not changed in this pass |
| P2-3 Temporary Xray config | Fixed (lock-first, permissions-before-data, `sync_all`, 60 s stale/orphan cleanup with no-follow/identity validation, bounded stop/startup reap, tests) |
| P3-1 System-proxy backend/API | **Open** — not fixed; UI-only feature, not current default runtime path |
| P3-2 Adaptive default/probe URL | **Open** — product/privacy decision unchanged |
| P3-3 Residual durability/diagnostics | **Open** — low-priority hardening unchanged |

All statuses and evidence are cross-referenced in `BATTAT_AUDIT.md` (Remediation Status Update and Final Per-Finding Disposition).

### Remaining Risks

- P2-1, P2-2, P3-1, P3-2, and P3-3 remain open as listed above.
- Same-user non-cooperating processes can still race path-based cleanup/reclamation between final validation and deletion; protections cover cooperating Battat processes and reject symlink/reparse/hard-link targets, but Windows volume/file-index and Unix device/inode checks are point-in-time.
- Linux-only behavior has not been executed locally and may surface compile/test issues only in upstream Linux CI.
- No live installed-Xray or full GUI/daemon integration test was run; daemon child lifecycle tests use helper processes.
- Windows temp-directory ACL test coverage uses native ACL verification, with `icacls` only used in test setup to create a permissive condition; production code uses native Win32 security APIs only.

### Phase 3 Worktree State

No commit, push, reset, or history rewrite was performed. All substantive changes remain uncommitted in the worktree/index (do not unstage): `git diff HEAD --stat` reports 19 tracked/added files, 7782 insertions(+), 448 deletions(-), including `crates/battat_daemon/src/instance.rs` (391 insertions). Untracked new documentation: `BATTAT_AUDIT.md`, `BATTAT_PROGRESS.md`; pre-existing untracked `battat-phase2.2.diff` preserved untouched. `git diff --check` exit 0 with only LF/CRLF warnings.

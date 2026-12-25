# Battat Phase 1 Read-Only Audit

Audit date: 2026-12-23  
Repository: `C:\Users\TRizun3457\Downloads\battat`  
Audited revision: `3072170` (`что то типа исправлений`)  
Mode: read-only; no application source, Cargo configuration, CI, or tests were changed. Only this report and `BATTAT_PROGRESS.md` were created.

## Scope and Method

The audit inspected every workspace crate (`battat_app`, `battat_daemon`, `battat_ipc`, `battat_platform`, `battat_xray`), the workspace `Cargo.toml`, crate manifests, CI/release workflows, README/TODO, production code, and test modules. Findings were checked against the current source at `3072170`; historical fixes were checked in git history where relevant.

No BANE work, feature implementation, source fixes, lint suppressions, or lint-configuration changes were made. Fixes below are recommendations for a later phase.

Local verification environment:

- `rustc 1.97.1 (8bab26f4f 2026-07-14)`
- `cargo 1.97.1 (c980f4866 2026-06-30)`
- Installed Rust target: `x86_64-pc-windows-msvc` only
- `protoc` is not installed locally

## Executive Summary

The repository is in a reasonable small-workspace state: formatting passes, default-feature builds/tests/clippy pass, and several earlier security/reliability fixes are present (atomic settings writes via temp-file replacement, client-side IPC timeouts/frame limits, safe IPC command logging, private temp-file permissions, and stale temp cleanup). However, the audit confirmed **six P1 issues**, **three P2 issues**, and **three P3 issues** (plus residual hardening notes). No P0 issue was confirmed.

Highest-priority risks:

1. **Unauthenticated proxy inbounds are injected without a `listen` address**, so Xray's default all-interface bind can expose HTTP/SOCKS proxy ports to the local network.
2. **Routing extraction contains a direct copy-paste bug**: block and direct rules use the proxy domain/IP lists, and the direct-domain rule also includes the proxy IP list. Configured blocking/direct routing is therefore wrong and may leak traffic or fail to block it.
3. **Fallback encryption key creation is non-atomic**: a failed write/flush can leave a short key file, losing the generated key or making the encrypted server store unreadable. Windows extra permission re-application on every read can also reject a valid key file when `whoami`/`icacls` is unavailable.
4. **GUI synchronization is optimistically marked true on failed daemon operations**, re-enabling destructive controls while daemon state is uncertain.
5. **IPC server connections have no read/operation timeout**, and request-body reads are not cancellable by the server shutdown token. A partial request can retain a connection task and block graceful shutdown.
6. **There is no single-instance guard**, and the IPC listener uses `try_overwrite(true)`. On platforms where overwrite/reclamation applies, a second daemon can displace a running listener and leave the first daemon/Xray instance orphaned.

Required all-features verification (`clippy`, `check`, and `test`) could not reach compilation of `battat_xray` because local `protoc` is missing. This is an environment verification blocker, not a confirmed repository bug: CI installs `protoc`, and the release workflow builds default features without the `grpc` feature. Default-feature Clippy/check/tests and `battat_app --all-features` Clippy/tests passed.

## Remediation Status Update (Phase 2.1, Phase 2.2, and Phase 3 Final Audit)

The original Phase 1 findings below are preserved as the historical audit of revision `3072170`. Current work remains uncommitted on branch `main` at HEAD `3072170d47bcafc6510bc3806f8e738f713f09a0`.

| Finding | Current status | Verified implementation / tests |
|---|---|---|
| P1-1 Injected inbounds | **Fixed in Phase 2.1** | `preprocess.rs` injects loopback-bound HTTP/SOCKS inbounds, preserves unrelated user inbounds, and includes regression tests for loopback listen and inbound replacement. |
| P1-2 Routing list separation | **Fixed in Phase 2.1** | `extract_rules` reads proxy/block/direct domain and IP lists independently; tests cover all six orders, empty-list filtering, and default local direct IPs. |
| P1-3 Encryption key file | **Fixed (Phase 2.2 + Phase 3 native Windows ACL hardening)** | `crypto.rs` uses same-directory unique temp files with an exclusive lock acquired immediately after `create_new` and before permission restriction or any secret write, permissions applied before writing, `write_all` + `flush` + `sync_all`, atomic no-clobber `hard_link` publication, identity-validated cleanup on every failure path, and best-effort Unix parent-directory sync. Existing key reads open with no-follow/reparse handling, validate path/handle identity before permission checks, verify/repair permissions on the opened handle **before reading secret bytes**, and treat repair failure as a warning while keeping intact key bytes readable. Windows uses native Win32 security APIs on opened handles (`OpenProcessToken`/`GetTokenInformation`, SDDL conversion, `GetSecurityInfo`/`SetSecurityInfo`) with a protected current-user/SYSTEM/Administrators DACL; there is no `whoami`/`icacls` production dependency and no stale per-path verification cache. Stale `.servers.key.tmp-*` cleanup requires age >= 60 s, opens no-follow, locks the candidate, and validates handle/path identity before removal. Tests cover partial/permission failures, concurrent initialization, winner race, short-file error, Unix `0644` repair and symlink rejection, native Windows ACL repair and revalidation after external ACL changes, repair-failure readability, recent/active/stale temp cleanup, locked-before-permission race, path replacement, and keyring/file outages. |
| P1-4 GUI synchronization | **Fixed in Phase 2.2 (expanded)** | `ui/app.rs` marks synchronized only after validated successful daemon responses, keeps controls gated on errors, adds one-shot reconciliation/manual retry, clears `pending_delete` consistently, explicitly reports `Running` disagreement during delete, and guards destructive/daemon actions while unsynchronized. `delete_selected_server()` returns persistence results and rolls back/reports failures; post-shutdown persistence failure keeps `is_synced = false`, while a disconnected save failure preserves the unchanged daemon synchronization state (the regression test expects `is_synced == true` after rollback). Sync generations reject stale/out-of-order `DaemonReady`/`DaemonStatus`/delete responses. Reducer tests cover failure/success/recovery/retry gating, rollback, stale generations, and disconnected deletion. |
| P1-5 IPC server limits/timeouts | **Fixed in Phase 2.2 (expanded)** | `battat_ipc/src/server.rs` enforces per-stage read/write/command timeouts with shutdown cancellation, validates zero/oversized frames before body allocation, caps concurrent connections, cancels stalled reads, bounds shutdown draining/abort, serializes endpoint recovery with a cross-process lock file, and bounds persistent accept errors with backoff/termination. Tests cover timeout stages, stalled shutdown, malformed frames, connection limits, concurrent clients, write failure/timeout, persistent accept errors, and concurrent endpoint recovery. |
| P1-6 Single instance / IPC ownership | **Fixed in Phase 2.2 + Phase 3 instance-lock hardening** | New `battat_daemon/src/instance.rs` holds an OS file lock for the daemon lifetime; Unix uses `0600` + `O_NOFOLLOW`, Windows uses reparse-point-aware opens, and opened handles are validated as regular single-link files before any truncation/write so symlink/hard-link targets are not modified. Tests verify cross-process rejection, release after termination, stale unlocked lock recovery, hard-link rejection (all platforms), and Unix/Windows symlink rejection without touching targets. Listener creation rejects live endpoints and reclaims stale endpoints only after a failed live probe; concurrent recovery cannot displace a live winner's listener. Daemon main explicitly stops/awaits the IPC server with a bounded timeout, cleans up Xray/temp resources, then drops the instance lock. Xray lifecycle never transitions to `Idle` before confirmed termination, preserves ownership/resources/temp files on failed termination, supports retryable `Stop`, detects independent/non-zero child exit on `Ping`, performs bounded startup failure reaping, and cleans each child across repeated start/stop cycles. |
| P2 IPC client (expanded spec) | **Fixed in Phase 2.2 (expanded)** | `battat_ipc/src/client.rs` explicitly rejects zero-length request/response frames, validates request size before writing, and separates bounded connect/response timeouts with clear timeout errors. Tests cover empty response, connect timeout, response timeout, and oversized request. |
| P2 IPC server (expanded spec) | **Fixed in Phase 2.2 + Phase 3 pre-existing lock-file ACL hardening** | Endpoint recovery probe/reclaim/bind is serialized per endpoint name via a hardened lock file in a per-user application-data `ipc-locks` directory (restrictive `0700`/`0600` Unix creation with `O_NOFOLLOW` on create-new and existing-file opens; Windows delete-sharing denied and reparse-point opens rejected). Unix validates device/inode and hard links and repairs pre-existing lock file mode to `0600`; Windows validates opened-handle-and-path identity via `GetFileInformationByHandle` volume serial number and file index. The Windows directory DACL and **every opened lock file handle** are verified natively and replaced with a protected per-user/SYSTEM/Administrators DACL when inherited or existing permissions are not provably private; the handler is opened with `WRITE_DAC` so a permissive pre-existing lock file is repaired without truncation, and inherited permissions are never assumed safe. Persistent `accept` errors use bounded cancellable exponential backoff terminating after 10 consecutive errors. Unit and cross-process regression tests cover pre-existing file preservation, unsafe paths, Unix symlinks/`O_NOFOLLOW`, native Windows matching-metadata file identity, Windows permissive-directory ACL repair, Windows permissive pre-existing lock-file ACL repair with content preservation, and cross-process exclusivity/release. |
| P2-3 Temporary Xray config cleanup/permissions | **Fixed (Phase 2.2 + Phase 3 orphan/identity cleanup)** | `handlers.rs` creates lock files with `create_new`, immediately acquires an exclusive lock before applying permissions, and arms `TempArtifacts` only after lock and config ownership are established; config writes are permission-restricted before data and finished with `sync_all`. Stale cleanup checks file type, opens with `O_NOFOLLOW`/reparse-point flags, verifies handle-to-path identity, requires age >= 60 s, skips paired configs, holds the stale lock while removing config then lock, and validates before deletion. Orphan `.json` files without a paired `.lock` are removed only when age >= 60 s after no-follow open and identity validation; recent/orphan active files are preserved. Config/lock cleanup records opened-handle identities (`TempFileIdentity`) and validates path/handle identity immediately before removal, including on `TempArtifacts::drop` and confirmed-stop cleanup. `Stop` uses a bounded termination timeout and startup failure reaping is bounded; timeout preserves `Running`, child handle, and config/lock files until a later confirmed stop. Windows ACL restriction uses native Win32 handle-based `SetSecurityInfo` (`OpenProcessToken`/`GetTokenInformation`, SDDL conversion) rather than `whoami`/`icacls`. Regression tests cover lock-conflict preservation, create/permission race, symlink/reparse cleanup rejection, active-file preservation, timeout retry cleanup, repeated cycles with foreign owner files, orphan JSON retention/removal, identity-validated replacement preservation, and native Windows private ACLs. |

Phase 3 final Windows all-features verification passed fresh with `PROTOC` pointing at a local downloaded `protoc.exe`: `cargo fmt --all -- --check` (exit 0), `cargo clippy --workspace --all-targets --all-features -- -D warnings` (exit 0, no warnings), `cargo test --workspace --all-features` (exit 0; 133 tests passed: `battat_app` 69, `battat_daemon` 27, `battat_ipc` 30, `battat_platform` 5, `battat_xray` 2; doc-tests 0/0/0), `cargo build --workspace --all-features` (exit 0), and `git diff --check` (exit 0). Linux runtime/compile verification was **not executed** locally (only `x86_64-pc-windows-msvc` is installed and no Linux environment is available), so upstream Linux CI remains unverified locally. The audit's P2-1, P2-2, P3-1, P3-2, and P3-3 findings remain **open/unchanged** and are not claimed fixed; expanded P2 IPC client/server items and P2-3 daemon temporary-Xray-config lock/cleanup/permission/durability findings are fixed. Full Phase 3 details, tests, and remaining risks are in `BATTAT_PROGRESS.md`.

### Final Per-Finding Disposition (Phase 3)

| Finding | Disposition | Evidence |
|---|---|---|
| P1-1 | Fixed | `preprocess.rs` loopback `listen: "127.0.0.1"` injection, managed inbound replacement, regression tests. |
| P1-2 | Fixed | `extract_rules` separate proxy/block/direct domain/IP lists; six-order, empty-list, and local-IP tests. |
| P1-3 | Fixed | Atomic key temp/hard-link creation, lock-before-permission, native handle-based Windows ACL verification/repair with no cache/commands, no-follow/identity checks, 60 s stale grace, crypto tests (23 test functions; 21 executed on Windows, 2 Unix-only). |
| P1-4 | Fixed | `ui/app.rs` success-only sync transitions, generation guards, reconciliation/retry, delete rollback/failure tests. |
| P1-5 | Fixed | `battat_ipc/server.rs` per-stage timeouts, cancellation, frame/connection limits, bounded shutdown; IPC tests. |
| P1-6 | Fixed | `instance.rs` single-instance lock with symlink/hard-link checks, safe listener ownership/reclaim, ordered bounded shutdown, lifecycle tests. |
| P2 IPC client | Fixed | `battat_ipc/client.rs` explicit empty/oversized validation, bounded connect/response timeouts, tests. |
| P2 IPC server | Fixed | Hardened endpoint lock directory/file ACLs (Unix and native Windows handle DACL repair including pre-existing lock files), identity checks, accept backoff, cross-process tests. |
| P2-1 Corrupt config/migration | **Open** | `app()` still propagates `import_data()` before `boot()` fallback; migration ordering and backup durability unchanged. Not fixed in this pass. |
| P2-2 Managed Xray installer | **Open** | Sidecar adoption, same-origin checksum, and in-place extraction behavior unchanged. Not fixed in this pass. |
| P2-3 Temp Xray config | Fixed | Create-new + lock-first, handle ACLs/`sync_all`, 60 s stale cleanup with no-follow/identity checks, orphan `.json` cleanup policy, identity-validated stop/failure cleanup; daemon tests. |
| P3-1 System-proxy API/backends | **Open** | Platform backend/API mismatch, UI-only feature, and Linux command timeout gaps unchanged. Not applicable to current default runtime path, but not fixed. |
| P3-2 Adaptive profile default/probe URL | **Open** | `AdaptiveConfig::default()` remains enabled with hard-coded probe URL and no persisted setting. Not fixed in this pass. |
| P3-3 Residual durability/diagnostics | **Open** | Parent-dir fsync/backup `sync_all`, path logging, and version-sidecar atomicity hardening unchanged. Not fixed in this pass. |

**Final assessment: CONDITIONALLY READY.** All scoped High (P1) findings and expanded-P2/P2-3 issues are fixed with regression coverage, and Windows all-features fmt/Clippy/test/build pass fresh. Conditions: Linux CI/compile/runtime could not be executed locally; Medium findings P2-1 (corrupt-config startup/migration transactionality) and P2-2 (managed Xray installer trust) and Low findings P3-1/P3-2/P3-3 remain open; same-user TOCTOU and unexecuted live-Xray/GUI integration remain residual risks.

## Verified Prior Findings

| # | Prior finding | Classification at `3072170` | Evidence / current state | Remaining action or gap |
|---|---|---|---|---|
| 1 | Windows atomic file replacement in `storage/file.rs` | **Already fixed** (residual durability note) | `write_atomic` (`crates/battat_app/src/storage/file.rs:62-111`) writes a unique `.{name}.tmp-*` with `create_new`, `sync_all`, then renames over the target; removes the temp file on write/rename failure. Tests `write_atomic_replaces_file_without_leaving_temp_files` and `write_atomic_rename_failure_preserves_existing_target` (`:326-369`) passed on Windows. | Parent-directory metadata is not fsynced after rename; backup files use `flush` but not `sync_all` (`:113-154`). No test for rename while the target is held open or explicit Windows sharing-mode behavior. See P3-3. |
| 2 | IPC server timeouts and incomplete message handling | **Partially confirmed** | Client has a 10-second whole-operation timeout (`battat_ipc/src/client.rs:16,57-66`), validates frame size before allocation (`:31-50`), and has oversized/truncated/corrupt tests (`:101-171`). Server enforces frame size and cancellation around the first header read and command execution (`battat_ipc/src/server.rs:47-98`). | Server has no idle/read/operation/write timeout; `read_exact` at `server.rs:69` is outside the cancellation select; shutdown `join_next` at `:145-149` can wait forever for a stalled body. See P1-5. |
| 3 | GUI synchronization state in `ui/app.rs` (`DaemonReady(result)`, `is_synced`) | **Confirmed** | `DaemonReady` sets `state.is_synced = true` before matching `Err`/`IpcResponse::Error` (`crates/battat_app/src/ui/app.rs:409-445`). `finish_delete` likewise sets true before checking the result (`:158-179`). UI controls are gated by `is_synced` (`ui/main_page/conn_panel.rs:154-174`). | Failed operations leave controls enabled while daemon state is unknown; fix and reducer tests required. See P1-4. |
| 4 | Partial encryption key writes in `storage/crypto.rs` | **Confirmed** | `ensure_key_file` creates the final path directly, then writes/flushed without `sync_all`, temp+rename, or cleanup on write/flush error (`crates/battat_app/src/storage/crypto.rs:119-151`). A short/partial file remains and subsequent reads fail the 32-byte length check (`:101-117`). | Also, `read_key_file` calls `restrict_file_permissions` on every read (`:108`), so Windows `whoami`/`icacls` failure can block reading a valid key file. Keyring-only fallback can lose access on a later keyring outage (`:199-217`). See P1-3. |
| 5 | Backup and corrupted configuration recovery | **Partially confirmed** | Corrupt TOML is backed up via `backup_corrupt_file` before returning `CorruptConfigError` (`storage/file.rs:216-268`); unit test checks backup contents (`:371-387`). | Normal startup exits on corrupt config: `app()` uses `import_data()?` (`ui/app.rs:30-42`) and `main()` exits (`ui/main.rs:23-28`), so the `boot()` fallback (`ui/app.rs:65-75`) is unreachable and data is read twice. Legacy migration ordering can leave plaintext in `config.toml` on a later write failure (`storage/file.rs:284-314`). See P2-1. |
| 6 | Temporary Xray configuration cleanup and permissions | **Partially confirmed** | Private files use `create_new` and Unix `0600`/Windows ACL restrictions (`battat_daemon/src/handlers.rs:78-163`); `TempArtifacts` removes files on failed start (`:173-200`); stale cleanup preserves held locks (`:226-272`); tests cover stale/active cleanup, failed start cleanup, and Unix `0600` (`:460-558`). | Lock file is created before being locked (`:339-349`), allowing a cleanup/lock race; cleanup scans only `.lock` files and can leave an orphan `.json` containing secrets. Windows ACL is applied after creation, config writes use `flush` but not `sync_all` (`:351-355`), and there is no Windows ACL regression test. See P2-3. |
| 7 | Sensitive information in logs | **Already fixed** (residual path-logging note) | `command_summary` (`battat_daemon/src/handlers.rs:30-44`) logs only command kind, config byte count, and `has_location_asset`; `on_command` logs that summary (`:46-47`). Test `command_summary_does_not_include_config_or_path` (`:446-458`) asserts secrets/path are absent. No full config, UUID, password, or xray path is logged by IPC command logging. | A few generic error logs still include filesystem paths (for example `ui/app.rs:184` and `storage/file.rs:249-252`); no proxy credentials were observed in those messages. See P3-3 for optional hygiene. |
| 8 | Concurrent daemon instances and file cleanup races | **Partially confirmed** | No single-instance guard exists (`battat_daemon/src/main.rs:14-37`); IPC listener uses `try_overwrite(true)` (`battat_ipc/src/server.rs:108-111`), which the `interprocess` API documents as displacing an existing active listener where supported. Stale cleanup preserves an actively locked file (`handlers.rs:249-262`; test `:461-498`). | Two daemon instances can each own Xray/state or one can be displaced/unreachable; ctrl-c shutdown does not explicitly `stop()`/await the IPC server (`main.rs:27-37`). The lock-before-lock cleanup race is also present. See P1-6 and P2-3. |

## Confirmed Findings

### P0 — Critical

None confirmed. No remote code execution, credential disclosure, or unconditional data-loss path was established from the inspected source and available runtime checks.

### P1 — High

#### P1-1: Injected HTTP/SOCKS inbounds bind to all interfaces without authentication

**Status:** Fixed and verified in Phase 2.1 (see Remediation Status Update and `BATTAT_PROGRESS.md`).

**Files/functions:**

- `crates/battat_app/src/preprocess.rs:35-59` — `inject_inbounds`
- `crates/battat_xray/src/config/mod.rs:114-137` — `InboundObject.listen` is optional and skipped when `None`
- `crates/battat_app/src/storage/settings.rs:29-42` — defaults HTTP port `10809`, SOCKS port `10808`
- `crates/battat_xray/src/config/inbounds.rs:21-67` — SOCKS/HTTP inbound settings

**Evidence / reproduction:**

`inject_inbounds` constructs both `InboundObject`s with `port`, `protocol`, `tag`, `sniffing`, and `..Default::default()`, never setting `listen`. `InboundObject::listen` is `Option<String>` with `skip_serializing_if = "Option::is_none"`, so the generated configuration omits `listen`. By Xray-core semantics, an omitted inbound `listen` means `0.0.0.0`/all interfaces; the default SOCKS auth mode is `Noauth` (`SocksAuth::Noauth`, `inbounds.rs:48-54`) and the HTTP inbound has no users configured. A generated default configuration therefore requests unauthenticated proxy listeners on all interfaces.

This was confirmed by source/configuration inspection; a live Xray runtime reproduction was not possible in this audit because no Xray binary was invoked or downloaded.

**Impact:** On a shared LAN or a network where the host firewall permits these ports, another host can use the user's HTTP/SOCKS proxy. Depending on routing, this can consume the user's proxy credentials/bandwidth and potentially reach direct-routed private addresses (`LOCAL_IPS` default in `settings.rs:80-90`), creating a local-network pivot/privacy risk. Even with a firewall, the intended local-only boundary is not explicit in the generated config.

**Recommended fix:** Set `listen: Some("127.0.0.1".to_string())` on the injected local proxy inbounds by default (or add an explicit configurable bind-address setting with a loopback default). Keep authentication/ports consistent with the chosen design, and document that exposing a non-loopback bind requires explicit user opt-in.

**Required regression tests:**

- Serialize `preprocess_xray_config` with default settings and assert both generated inbounds include `listen: "127.0.0.1"` (and the expected ports/tags).
- Test any future configured bind-address option, including rejecting/flagging non-loopback values or requiring explicit opt-in.
- Add a smoke/integration test (when an Xray test binary is available) that verifies the actual listening address is loopback, or at minimum assert the generated JSON contains the explicit loopback value.

#### P1-2: Routing rules use the proxy lists for block and direct rules

**Status:** Fixed and verified in Phase 2.1 (see Remediation Status Update and `BATTAT_PROGRESS.md`).

**Files/functions:**

- `crates/battat_app/src/preprocess.rs:70-161` — `extract_rules`
- `crates/battat_app/src/preprocess.rs:163-171` — `inject_routing`

**Evidence / reproduction:**

At `preprocess.rs:71-78`:

```rust
let proxy = &routing_settings.proxy;

let proxy_domain = rule(Some(proxy.domain.clone()), None, "proxy");
let proxy_ip = rule(None, Some(proxy.ip.clone()), "proxy");
let block_domain = rule(Some(proxy.domain.clone()), None, "block");
let block_ip = rule(None, Some(proxy.ip.clone()), "block");
let direct_domain = rule(Some(proxy.domain.clone()), Some(proxy.ip.clone()), "direct");
let direct_ip = rule(None, Some(proxy.ip.clone()), "direct");
```

`routing_settings.block` and `routing_settings.direct` are never read. All three outbound categories receive the proxy lists; additionally, `direct_domain` puts both domain and IP criteria on one rule instead of using only `direct.domain`. If lists are empty, the filter at `:143-160` removes rules based on those wrong lists. The default `direct.ip` local-address ranges (`settings.rs:80-90`) are therefore not emitted.

**Impact:** User-configured blocked domains/IPs are not sent to the `block` blackhole, direct-routed domains/IPs are not sent to `direct`, and domains in the proxy list can be matched by a `direct` rule depending on the configured order. This is both a functional bug and a security/privacy issue: blocked traffic may be proxied/directed unexpectedly, and direct/proxy routing policy is not honored. The impact depends on which order is selected; every `RoutingOrder` arm is affected.

**Recommended fix:** Read each routing entry independently and keep domain/IP rule shapes separate, for example:

```rust
let block = &routing_settings.block;
let direct = &routing_settings.direct;

let block_domain = rule(Some(block.domain.clone()), None, "block");
let block_ip = rule(None, Some(block.ip.clone()), "block");
let direct_domain = rule(Some(direct.domain.clone()), None, "direct");
let direct_ip = rule(None, Some(direct.ip.clone()), "direct");
```

Do not combine domain and IP lists in one direct rule unless that is an explicit product requirement.

**Required regression tests:**

- Call `extract_rules`/`preprocess_xray_config` with distinct proxy, block, and direct domain/IP entries and assert every emitted rule's `outbound_tag` is paired only with its own list.
- Assert `direct_domain` contains only direct domains and `direct_ip` only direct IPs.
- Cover all six `RoutingOrder` variants and assert ordering is preserved.
- Cover empty-list filtering and verify default `LOCAL_IPS` still produce direct IP rules.

#### P1-3: Encryption key file can be left partial/corrupt and read permission failures can block valid keys

**Status:** Fixed in Phase 2.2 and hardened in Phase 3 (see Remediation Status Update and `BATTAT_PROGRESS.md`).

**Files/functions:**

- `crates/battat_app/src/storage/crypto.rs:101-117` — `read_key_file`
- `crates/battat_app/src/storage/crypto.rs:119-151` — `ensure_key_file`
- `crates/battat_app/src/storage/crypto.rs:53-99` — Windows `restrict_file_permissions`
- `crates/battat_app/src/storage/crypto.rs:170-228` — `load_key`

**Evidence / reproduction:**

`ensure_key_file` opens the final path with `create_new(true)` and then calls `file.write_all(key)?; file.flush()?;`. There is no `sync_all`, no temporary file + atomic rename, and no removal/cleanup if `write_all` or `flush` fails. If a write fails after creating the file, a zero-length or short file remains at the key path. On the next call, `create_new` returns `AlreadyExists`, `read_key_file` reads the short file, and the 32-byte conversion fails with an invalid-length `CryptoError` (`:110-116`). Because `store_keyring` is only called after `ensure_key_file` succeeds, the newly generated key may not exist anywhere else, leaving the server store undecryptable.

`read_key_file` also calls `restrict_file_permissions(path)?` on every read (`:108`). On Windows this spawns `whoami` to resolve the SID and `icacls` to set ACLs (`:53-99`). If either command is missing, blocked by policy, or fails, reading an otherwise valid key file fails and startup/decryption is blocked. In the opposite fallback path, if `ensure_key_file` fails but `store_keyring` succeeds (`:209-212`), the key is used from the keyring only and a later keyring outage loses access.

**Impact:** A disk-full/I/O error or process interruption during key creation can permanently break access to the encrypted server store for that installation. On Windows, environment/policy differences can make an intact key file unreadable. This is a data-availability/reliability issue; the store itself uses authenticated encryption (`ChaCha20Poly1305`) and existing corruption detection tests pass, so the risk is not silent wrong-key decryption but loss of access.

**Recommended fix:**

- Create a uniquely named temporary file in the target directory with owner-only permissions (Unix `0600`; Windows restrict ACL before writing or use a native private-file API), write all 32 bytes, `flush`, `sync_all`, and atomically rename to the final key path. Clean up the temp file on every error path and fsync the directory where supported.
- Handle the `AlreadyExists` race by reading the winning key only after validating complete length; never overwrite an existing valid key.
- Do not fail `read_key_file` solely because re-applying permissions failed; apply/verify permissions on creation and treat repair as best-effort with a warning, or separate the permission-repair path from decryption.
- Reconsider the keyring-only fallback path: if the fallback file cannot be persisted, report/handle the reduced recoverability explicitly rather than silently continuing with a keyring-only key.

**Required regression tests:**

- Inject/induce a failed or partial key write (a helper around the writer/temp path or a test hook) and assert no partial final key file remains and the original key (if any) is preserved.
- Assert a fully written key file is atomically replaced/created, has the expected permissions, and survives `AlreadyExists` races.
- Test that an existing valid key is readable even when permission repair fails/is unavailable (especially Windows ACL behavior).
- Test keyring fallback behavior when key-file persistence fails and when the keyring subsequently becomes unavailable.
- Keep the existing round-trip/corruption/wrong-key tests; add a test asserting a short key file produces a clear error and can be recovered without silently overwriting another valid key.

#### P1-4: GUI clears `is_synced` gating on failed daemon responses

**Status:** Fixed and verified in Phase 2.2 (see Remediation Status Update and `BATTAT_PROGRESS.md`).

**Files/functions:**

- `crates/battat_app/src/ui/app.rs:409-445` — `DaemonReady`
- `crates/battat_app/src/ui/app.rs:158-179` — `finish_delete`
- `crates/battat_app/src/ui/main_page/conn_panel.rs:154-174` — control gating

**Evidence / reproduction:**

`DaemonReady` executes `state.is_synced = true;` at `app.rs:410` before inspecting the result. Both the transport `Err` branch (`:414-419`) and `IpcResponse::Error` branch (`:422-425`) leave `is_synced` true. Similarly, `finish_delete` executes `state.is_synced = true;` at `:163` before handling the result; `Err`, `IpcResponse::Error`, and an unexpected `Running` response all leave it true, while `pending_delete` has already been taken (`:158-161`).

The power, delete, and import buttons are enabled based on `is_synced` in `conn_panel.rs:154-174`. The state reducer also sets `is_synced = false` before starting toggle/switch/delete requests (`ui/app.rs:150,363,402`), so a failed request incorrectly transitions the UI back to a synchronized state without reconciling with the daemon.

**Impact:** After a failed start, stop, switch, or delete-preparation request, the UI re-enables actions while the daemon may still be running or in an unknown state. This permits overlapping requests, a delete action based on stale connection state, and confusing/unsafe UI behavior. For `finish_delete`, taking the pending index and then not completing deletion can also lose the retry context.

**Recommended fix:**

- Remove the optimistic `is_synced = true` assignments. Determine synchronization only from a successful, fully processed daemon outcome (`Stopped`/`Running` as appropriate) after updating `connected_at` and related state.
- On transport errors or `IpcResponse::Error`, keep the controls gated temporarily and reconcile by issuing a `Ping`/status request (or add an explicit retry path). Preserve or clearly reset `pending_delete` so the user can retry without an unrecoverable disabled UI.
- Consider centralizing daemon state transitions in a small helper so every response type has explicit success/error/retry handling.

**Required regression tests:**

- Pure reducer tests: from a state with `is_synced = false`, feed `DaemonReady(Err(...))` and `DaemonReady(Ok(IpcResponse::Error(...)))`; assert `is_synced` remains false and the error is surfaced, with a recovery/status-reconciliation task or retry path scheduled.
- Feed `finish_delete` with transport error, `IpcResponse::Error`, and `IpcResponse::Running`; assert no deletion occurs, state is not marked synchronized, and the pending/index state is handled consistently.
- Assert successful `Stopped`/`Running` responses transition to `is_synced = true` only after associated state updates.
- Add a reducer test for a failed delete followed by recovery/retry so controls are never permanently deadlocked.

#### P1-5: IPC server lacks per-connection timeouts and cancellable body reads

**Status:** Fixed and verified in Phase 2.2 (see Remediation Status Update and `BATTAT_PROGRESS.md`).

**Files/functions:**

- `crates/battat_ipc/src/server.rs:38-98` — `handle_connection`
- `crates/battat_ipc/src/server.rs:100-152` — `run`
- Client-side comparison: `crates/battat_ipc/src/client.rs:16,31-91`

**Evidence / reproduction:**

The server reads a frame length inside a cancellation select (`server.rs:47-59`), rejects lengths over `MAX_IPC_FRAME_SIZE` (`:61-66`), then allocates the buffer and performs:

```rust
connection.read_exact(&mut req_buf).await?;
```

at `server.rs:69` with no timeout and no `select!` against `conn_shutdown`. Command execution is cancellable (`:74-79`), but response writes (`:94-96`) also have no timeout/cancellation. Each accepted connection is spawned into an unbounded `JoinSet` (`:113,136-140`). When the server receives shutdown (`:120-122`), it breaks out of the accept loop and waits for every client task with `clients.join_next().await` (`:145-149`).

A local client can connect and send only a frame length (or a partial body) and then keep the connection open. The corresponding task remains stuck in `read_exact`; if shutdown is requested, the server cannot finish joining that task. Repeated connections can accumulate tasks until local process resources are exhausted.

The client already has a 10-second operation timeout and correct frame-size/truncated/corrupted response tests (`client.rs:16,57-66,101-171`), which addresses only the client side.

**Impact:** Local denial of service against the daemon: stalled connection tasks accumulate, and graceful daemon/server shutdown can hang indefinitely. A crashed or malicious local client can trigger this without authentication because the server treats connection framing as trusted. The client timeout does not protect the server from a non-battat client.

**Recommended fix:**

- Wrap each request header read, body read, response write/flush, and command execution in bounded timeouts and/or the shutdown cancellation select.
- Ensure an incomplete body is cancelled promptly when shutdown is requested; use `tokio::select!` around `read_exact` and do not block the post-loop `join_next` indefinitely. Add a bounded shutdown wait plus abort/drain policy.
- Limit the maximum number of concurrent connections and reject zero-length/malformed frames cleanly.
- Keep the frame-size check before allocation; optionally use `read_exact` only after checking a timeout-specific error and report protocol errors without panics.
- Consider adding a connection idle timeout and total request timeout (the client's 10 seconds is a reasonable ceiling to align with, or make it configurable).

**Required regression tests:**

- Server test with a client that sends only a length or a partial body: assert the server drops/times out the connection after the configured timeout and does not grow tasks indefinitely.
- Shutdown test with a stalled partial-body client: request `server.stop()`/cancellation and assert `run` completes within a bounded time (using paused/fake time or short test timeout).
- Test oversized server request frames and malformed/zero-length frames are rejected without allocation or panic.
- Keep and extend round-trip and concurrent-client tests; add a test for response-write cancellation/timeout if a test seam is added.

#### P1-6: No single-instance guard; IPC listener can overwrite an active daemon

**Status:** Fixed in Phase 2.2 and hardened in Phase 3 (see Remediation Status Update and `BATTAT_PROGRESS.md`).

**Files/functions:**

- `crates/battat_daemon/src/main.rs:14-37` — daemon startup/shutdown
- `crates/battat_ipc/src/server.rs:100-111` — listener creation with `try_overwrite(true)`
- `crates/battat_daemon/src/handlers.rs:274-282,401-427` — shutdown/stop cleanup
- `crates/battat_daemon/src/core.rs:10-30` — process-global state

**Evidence / reproduction:**

`main` performs no application lock or existing-instance check before starting the server and accepting commands. `IpcServer::run` creates the listener with:

```rust
ListenerOptions::new()
    .name(name_ref.to_ns_name::<GenericNamespaced>()?)
    .try_overwrite(true)
    .create_tokio()?;
```

`interprocess` documents `try_overwrite(true)` as attempting to replace a previous listener even if it is still running and accepting connections (on Unix; its docs also note named pipes cannot be overwritten on Windows). There is no ownership token or PID check in the daemon.

Each daemon has its own global `DAEMON_STATE` and can launch its own Xray child and temp files. Cleanup preserves files whose lock is held, so an older daemon's lock may keep secrets/files alive while its IPC endpoint is unreachable. On ctrl-c, `tokio::select!` chooses `signal::ctrl_c()` (`main.rs:27-33`); `server_task` is not explicitly stopped/awaited, `IPC_SERVER.stop()` is never called, and the task relies on runtime drop for termination. `shutdown_daemon()` stops Xray (`handlers.rs:274-282`), but the server is not coordinated with that shutdown.

**Impact:** A second daemon launch can displace the first daemon's IPC name (where supported), leaving the first daemon/Xray process orphaned and the GUI connected to a different state owner. Users can end up with multiple Xray processes/temporary configs and inconsistent stop/cleanup behavior. Shutdown ordering is nondeterministic, increasing the chance of races with connection tasks.

**Recommended fix:**

- Add a process-wide single-instance lock (for example a lock file in the app data directory or an OS mutex) acquired before starting IPC/Xray; if held, exit cleanly or signal/inspect the existing daemon.
- Do not use `try_overwrite(true)` for a live daemon endpoint. Prefer `try_overwrite(false)`/explicit stale endpoint cleanup after verifying no live owner, and handle `AddrInUse` as a clear startup result.
- On shutdown, call `IPC_SERVER.stop()`, await the server task with a bounded timeout, stop Xray, and remove temp artifacts in a defined order. Ensure the lock file is held until cleanup completes.
- Consider exposing a single-instance ownership marker containing PID/start time for diagnostics, but do not rely solely on PID files (stale PID reuse).

**Required regression tests:**

- Start one server/daemon on a unique name, then attempt a second listener/daemon with the same name and assert the first remains reachable and the second does not displace it.
- Test stale endpoint/name reclamation after a clean first-daemon exit without allowing takeover of a live endpoint.
- Shutdown test: with an active IPC server (and a stalled client if combined with P1-5), trigger cancellation and assert the server task exits, resources are released, and the Xray child is stopped.
- Daemon-level integration test (where spawning a dummy child is practical) verifying two starts cannot produce two live daemon states and cleanup does not remove an active instance's files.

### P2 — Medium

#### P2-1: Corrupt configuration exits before the recovery fallback; migration is not transactional

**Status:** Open — unchanged from Phase 1; not fixed in this pass (see Final Per-Finding Disposition).

**Files/functions:**

- `crates/battat_app/src/main.rs:23-28` — startup error exit
- `crates/battat_app/src/ui/app.rs:30-42` — `app()` calls `import_data()?`
- `crates/battat_app/src/ui/app.rs:65-75` — unreachable `boot()` fallback
- `crates/battat_app/src/storage/file.rs:113-154` — `backup_corrupt_file`
- `crates/battat_app/src/storage/file.rs:216-268` — `read_settings_file`
- `crates/battat_app/src/storage/file.rs:284-314` — `import_data`

**Evidence / reproduction:**

`read_settings_file` correctly backs up an unparseable config and returns `AppError::CorruptConfigError` (`file.rs:233-258`). However, `app()` calls `let data = import_data()?;` at `ui/app.rs:34` before constructing the iced application. `main.rs:23-28` handles `Err` by logging and `process::exit(1)`. Therefore the fallback path in `boot()` (`ui/app.rs:66-75`), which would construct `PersistentDataInternal::default()` and display `last_error`, cannot run during normal startup. `app()` also reads/migrates data for the theme, then `boot()` calls `import_data()` a second time (`ui/app.rs:66`), duplicating I/O and migration side effects.

`import_data` migration is also multi-step: it writes the encrypted server store (`file.rs:310`) and then rewrites settings (`:311`); if the second write fails, the function returns an error while the old plaintext legacy servers may remain in `config.toml`. If an encrypted store already exists and legacy servers are present (`:288-296`), `export_settings` errors propagate and prevent startup while plaintext remains. `backup_corrupt_file` uses `write_all` + `flush` but not `sync_all` (`:136-144`), so a crash after backup creation may not preserve the backup durably.

**Impact:** A malformed `config.toml` prevents the GUI from starting at all even though the original file was preserved and a backup may exist; users must manually inspect/delete/restore the file. Repeated reads can race with external changes or perform migration twice. A failure during legacy migration can leave sensitive plaintext server configuration in `config.toml` and/or block startup.

**Recommended fix:**

- Load persistent data once at startup and pass it into the iced boot/state initialization, or make `app()` tolerant of `CorruptConfigError` by using defaults plus a load-error message/theme fallback.
- Make the `boot()` fallback reachable for corrupt config, missing key/data errors as appropriate, and display the backup path so recovery is actionable. Optionally offer restoring a valid backup through an explicit UI/CLI action.
- Make legacy migration ordering safe: durably persist encrypted servers before removing plaintext, and if removing plaintext fails, still allow loading the encrypted store with a clear warning rather than failing startup whenever possible. Ensure migration is idempotent and crash-safe.
- Use `sync_all` for corrupt-file backups (and directory fsync where supported).

**Required regression tests:**

- Unit/integration test that a corrupt `config.toml` still produces a usable application boot state (defaults + load error) rather than returning from `app()`, and that a `.corrupt-*.bak` file contains the original bytes.
- Test that `read_settings_file` returns `CorruptConfigError` while preserving the original, and that the startup layer handles it without `process::exit`.
- Migration fault-injection tests: failure after encrypted server-store write keeps startup usable; failure stripping legacy plaintext does not silently lose data and logs/surfaces a recovery warning; repeated startup is idempotent.
- Assert persistent data is loaded once per startup path (or that two reads have no observable migration/IO side effects).

#### P2-2: Managed Xray installation trusts sidecars/arbitrary binaries and verifies against a same-origin checksum

**Status:** Open — unchanged from Phase 1; not fixed in this pass (see Final Per-Finding Disposition).

**Files/functions:**

- `crates/battat_app/src/xray_dl.rs:112-167` — `ensure_managed`
- `crates/battat_app/src/xray_dl.rs:169-206` — `download_archive`, `fetch_expected_sha256`
- `crates/battat_app/src/xray_dl.rs:232-265` — `extract_archive`
- `crates/battat_app/src/xray_dl.rs:279-295` — `managed_install_is_ready`
- `crates/battat_app/src/xray_dl.rs:403-416` — test explicitly blesses adoption

**Evidence / reproduction:**

`managed_install_is_ready` returns true when the binary is a nonempty file and the version sidecar equals `XRAY_VERSION` (`:279-285`). If the sidecar is missing, it adopts any existing nonempty binary, writes the current version sidecar, and returns true (`:288-294`); the test `existing_binary_without_version_is_adopted` (`:403-416`) asserts this behavior. No binary hash is recorded or re-verified on reuse.

During installation, the archive is downloaded to `.part` (`:137-138`), then the expected SHA-256 is fetched from the same GitHub release endpoint by appending `.dgst` (`:141,192-206`), and compared (`:144-147`). This detects transport/download corruption but is not an independent authenticity check if the release endpoint/account or TLS path is compromised. `download_archive` uses `tokio::fs::File::create` directly on `.part` (`:177`); cleanup of `.part` occurs only on checksum mismatch (`:145`) and after successful extraction (`:151`), so a download/flush error, checksum-fetch error, or extraction error can leave `.part` behind. `extract_archive` writes entries directly into the managed directory with `fs::File::create` (`:239-259`), with no staging directory/atomic swap; a partial extraction can leave a partial or replaced binary. The version sidecar is written with non-atomic `fs::write`, and failure is only a warning (`:162-164`), as is missing-sidecar adoption (`:290-292`).

**Impact:** If a managed binary is corrupted, partially extracted, or replaced locally, the app may execute it without re-verifying a known hash. A compromised release endpoint could supply both a malicious archive and its matching `.dgst`. Failed downloads/extractions can leave stale/partial files, and repeated launches can re-download when the version sidecar write fails. This is primarily a supply-chain/integrity hardening issue; the app still requires the user to have selected/launched Xray, and local filesystem tampering is a prerequisite for the adoption case.

**Recommended fix:**

- Embed/pin the expected SHA-256 for the pinned `XRAY_VERSION` (or use a signed manifest/independent trust source) and verify it before extraction; do not treat a checksum fetched from the same release URL as independently trusted.
- Download to a uniquely named temporary file, remove it on every error path (RAII guard), verify hash, extract into a staging directory, validate the expected entry/binary and permissions/hash, then atomically swap/rename into the managed directory. Never overwrite the active installation in-place before validation.
- Store the binary hash in the version metadata and verify it before considering an existing managed install ready. Do not silently adopt an arbitrary binary without a version/hash; require explicit user configuration for non-managed binaries or download/verify afresh.
- Write version/hash metadata atomically with `sync_all` and propagate or surface failure; ensure managed directory permissions are private where appropriate.

**Required regression tests:**

- Change/remove the sidecar adoption test so a nonempty arbitrary binary without a matching verified hash is not trusted silently (download/replace or return an explicit error).
- Tampered binary with matching version sidecar is rejected/reinstalled.
- Checksum mismatch and checksum-fetch failure both leave no `.part` or staged artifacts and preserve the previous working installation.
- Extraction failure leaves no partially installed binary that readiness accepts.
- Version/hash metadata write failure is surfaced and does not cause an unsafe readiness result; successful install records a verifiable hash.

#### P2-3: Temporary Xray config lock/cleanup race, permission window, and durability gaps

**Status:** Fixed in Phase 2.2 + Phase 3 (including orphan `.json` cleanup and identity-validated cleanup; see Remediation Status Update and Final Per-Finding Disposition).

**Files/functions:**

- `crates/battat_daemon/src/handlers.rs:143-163` — `create_private_file`
- `crates/battat_daemon/src/handlers.rs:173-214` — `TempArtifacts`, `temp_paths`
- `crates/battat_daemon/src/handlers.rs:226-268` — `cleanup_stale_temp_files_in`
- `crates/battat_daemon/src/handlers.rs:328-399` — `start_checked`
- `crates/battat_daemon/src/handlers.rs:401-427` — `stop_checked`

**Evidence / reproduction:**

`start_checked` creates the private lock file (`:343-347`) and only then calls `lock_file.try_lock()` (`:349`). The json config is created/written afterwards (`:351-355`). Meanwhile, stale cleanup finds files named `battat-daemon-xray-*.lock`, opens and tries to lock them (`:235-266`); if the lock can be acquired (because the new daemon has not locked it yet), cleanup drops its lock handle and removes the corresponding `.json` and lock path (`:253-259`).

That create-before-lock window lets cleanup observe and remove the lock before the daemon locks it. On platforms/paths where deletion succeeds, the daemon may then hold a lock on an unlinked file while creating the config at the same pathname; the lock path no longer exists. Cleanup only scans `.lock` entries (`:241-247`), so an orphaned `.json` containing Xray credentials is never considered for cleanup, and later stale cleanup cannot find it. In other interleavings the daemon's `try_lock` can fail with `WouldBlock`, causing a spurious start failure. `stop_checked` also drops `lock_file` before removing the config/lock paths (`:419-423`), creating another cleanup window. The config is written with `write_all` + `flush` but no `sync_all` (`:351-355`). On Windows, `create_private_file` creates the file first and applies the restricted ACL afterwards (`:154-160`), leaving a brief inheritance window; `icacls`/`whoami` failures remove the file but are not covered by a Windows-specific test.

Existing tests verify stale cleanup/active-lock preservation, failed-start cleanup, and Unix `0600` permissions (`:460-558`), but not the create/lock race, orphan `.json` handling, Windows ACLs, or durability.

**Impact:** A narrow race can leave a temporary Xray configuration containing server secrets in the temp directory permanently (or until external cleanup), and can cause spurious start failures. Permission windows on Windows and missing fsync are hardening/durability gaps. Xray temp configs contain connection credentials (UUID/password) and are security-sensitive.

**Recommended fix:**

- Make lock acquisition part of the visible creation protocol, or use a stale-age grace period and revalidation before cleanup removes files. Do not remove a newly created lock merely because it is momentarily unlocked. For example, only consider locks older than a safety threshold stale, re-check after acquiring, and inspect orphan `.json` files by age as well.
- Consider a dedicated private temp directory with restricted permissions and a process-level/stale cleanup scheme rather than independent lock files in the shared temp root.
- Keep the lock held through stopping/killing Xray and removing both files; drop the handle only after cleanup. Use `sync_all` for config writes and atomic temp+rename where feasible.
- Apply owner-only file permissions/ACL at creation (or create in a private directory), and avoid relying on external commands with silent failures. Add Windows ACL tests on Windows CI.

**Required regression tests:**

- Deterministic race test/seam where cleanup runs between lock-file creation and `try_lock`: assert either the daemon wins and cleanup preserves the pair, or startup cleanly retries; never leave an orphan `.json` that cleanup ignores.
- Test cleanup of an orphaned `battat-daemon-xray-*.json` without a lock file (or explicitly document/implement a safe policy).
- Assert a lock is not considered stale immediately after creation; test active-lock preservation and cleanup after process/lock release.
- Windows ACL/permission test for `create_private_file` (skip gracefully only on unsupported environments if necessary), plus failed-start cleanup coverage on Windows.
- Verify stop removes config/lock while the lock remains held and that cleanup cannot race a stop.

### P3 — Low / Hardening and Product Decisions

#### P3-1: Cross-platform system-proxy API mismatch and incomplete/unbounded platform backend

**Status:** Open — not fixed in this pass; not applicable to the current default runtime path because `proxy_mode` is UI-only (see Final Per-Finding Disposition).

**Files/functions:**

- `crates/battat_platform/src/sysproxy/router.rs:26-42` — `set_sys_proxy` signatures
- `crates/battat_platform/src/sysproxy/linux/mod.rs:57-91` — backend dispatch and `shell_cmd`
- `crates/battat_platform/src/sysproxy/linux/{kioslaverc,network_manager,xfconf,fallback}.rs` — `NotImplemented` stubs
- `crates/battat_platform/src/sysproxy/windows.rs` — Windows registry implementation
- `crates/battat_app/src/ui/main_page/conn_panel.rs:18-57` — feature-gated mode UI
- `crates/battat_app/Cargo.toml:30-32` — `proxy_mode` feature only

**Evidence / reproduction:**

For unsupported targets (`#[cfg(not(any(target_os = "linux", target_os = "windows")))]`), `set_sys_proxy()` is declared with **no parameters** (`router.rs:37-42`), while Windows/Linux versions take `proxy: SysproxyInfo` (`:26-35`). No current in-tree caller invokes `set_sys_proxy`, so the workspace can compile the crate in isolation, but any cross-platform caller using the real signature will fail to compile on macOS/other targets. On Linux, `shell_cmd` calls `Command::output()` synchronously with no timeout (`linux/mod.rs:79-91`), and several backends return `SysproxyError::NotImplemented`; the UI feature only updates `state.proxy_mode` and does not call `battat_platform` (which is not a dependency of `battat_app`). README lists System Proxy as unchecked.

**Impact:** The `proxy_mode` switch is currently UI-only and does not apply system proxy settings; wire-up will encounter the cross-platform signature mismatch. Linux command helpers could hang on a stuck DBus/gsettings/dconf call once wired. This is an incomplete feature/platform issue rather than a regression in the current default path.

**Recommended fix:** Use one signature (`set_sys_proxy(proxy: SysproxyInfo)`) on all targets, returning `UnsupportedOS` on unsupported platforms; add timeout/process termination handling to Linux helpers; implement and test each backend before wiring; keep the feature explicitly gated and add cross-target compile checks in CI (including macOS if supported).

**Required regression tests:** Cross-target compilation test (at least Windows/Linux in CI; macOS compile check if adding macOS support); Linux shell-command timeout test with a controlled hanging child; backend parsing/round-trip tests for the implemented backends; integration test that enabling the feature calls the platform backend only on supported OSes and reports `UnsupportedOS` otherwise.

#### P3-2: Adaptive profile is unconditionally enabled with a hard-coded external probe URL

**Status:** Open — product/privacy decision not changed in this pass (see Final Per-Finding Disposition).

**Files/functions:**

- `crates/battat_app/src/adaptive.rs:7-29` — `AdaptiveConfig::default` has `enabled: true` and hard-coded `probe_url`
- `crates/battat_app/src/preprocess.rs:224-238` — always applies `AdaptiveConfig::default()`
- `crates/battat_app/src/storage/settings.rs:12-27` — no adaptive setting is persisted
- `crates/battat_app/src/adaptive.rs:321-516` — existing adaptive tests

**Evidence / reproduction:** `preprocess_xray_config` unconditionally calls `apply_adaptive_profile(value, &AdaptiveConfig::default())?` at `preprocess.rs:234-236`. Defaults enable probing to `https://www.google.com/generate_204` every `30s`, add `adaptive-fast`/`adaptive-stealth` outbounds, an observatory, and a least-ping balancer for every server configuration. Users cannot disable it via `BattatSettings` in this revision.

**Impact:** This may be intentional product behavior, but it adds unsolicited network probing to a third-party endpoint, can alter imported configs/routing, and may fail or behave poorly in networks where Google is blocked. It is a privacy/compatibility/product-design concern, not confirmed as an unintended code defect.

**Recommended fix:** Make adaptive mode explicitly configurable/opt-in (persist in `BattatSettings`), allow configuring the probe URL/interval, and document the extra outbounds/routing rewrite. Preserve a clean opt-out path and validate generated config against Xray for common server types.

**Required regression tests:** Default-disabled or explicitly enabled behavior per chosen default; settings serialization round-trip; disabled config remains byte-for-byte semantically unchanged; invalid/missing probe URL handling; generated outbound/routing structure for opt-in mode.

#### P3-3: Residual durability and diagnostics hygiene

**Status:** Open — low-priority hardening not changed in this pass (see Final Per-Finding Disposition).

**Files/functions:**

- `crates/battat_app/src/storage/file.rs:99-104` — rename without parent-directory fsync
- `crates/battat_app/src/storage/file.rs:136-144` — backup write/flush without `sync_all`
- `crates/battat_app/src/ui/app.rs:181-187` — xray path logged on resolve error
- `crates/battat_app/src/storage/file.rs:249-252` — config path logged on corruption
- `crates/battat_app/src/xray_dl.rs:162-164,288-292` — non-atomic version sidecar writes

**Evidence:** `write_atomic` syncs the temp file before rename but does not sync the parent directory, which is the usual POSIX durability step for a rename after power loss. `backup_corrupt_file` flushes but does not `sync_all`. A few generic error messages include filesystem paths; these are not proxy config/UUID/password leaks, but may be sensitive in logs/support bundles. The Xray version sidecar is written directly and failures only warn.

**Recommended fix:** Add best-effort directory fsync where supported (document Windows behavior), use `sync_all` for backup files and sidecar/version metadata, and consider path redaction or explicit diagnostic logging policy if paths are considered sensitive. Keep existing atomic-write and log-summary tests passing.

**Required regression tests:** Failure/durability-oriented tests where feasible (e.g., helper-level sync call assertions or temp-file cleanup/rename failure), Windows rename-replace test with an open target handle if supported, and log-redaction tests for any new diagnostic formatting. These are low-priority hardening items and should not delay P1 fixes.

## Existing Warnings and Lint Configuration

### Required verification status

| Command | Result |
|---|---|
| `cargo fmt --check` | Exit 0 |
| `cargo fmt --all -- --check` | Exit 0 |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | Exit 101 — build failed in `battat_xray` build script: `Could not find protoc`; compilation/linting of the workspace did not complete |
| `cargo check --workspace --all-targets --all-features` | Exit 101 — same missing `protoc` build-script failure |
| `cargo test --workspace --all-features` | Exit 101 — same missing `protoc` build-script failure |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 — no warnings |
| `cargo check --workspace --all-targets` | Exit 0 — no warnings |
| `cargo clippy -p battat_app --all-targets --all-features -- -D warnings` | Exit 0 — no warnings |
| `cargo test --workspace` | Exit 0 — `battat_app` 33, `battat_daemon` 3, `battat_ipc` 4, `battat_platform` 5, `battat_xray` 2; doc-tests 0 each |
| `cargo test -p battat_app --all-features` | Exit 0 — 33 passed |

The all-features failure occurs before linting because `battat_xray/build.rs:90-103` compiles protobuf definitions only when `CARGO_FEATURE_GRPC` is set and `prost-build` requires `protoc`; the local environment has no `protoc`. CI installs it with `arduino/setup-protoc@v3` (`.github/workflows/ci.yml:49-70`). The release workflow builds with default features (`cargo build --release --workspace`, `.github/workflows/release.yml:52-53`), so `build.rs` returns early without requiring `protoc` there. This is an environment blocker for the exact requested commands, not evidence of a repository compile failure.

### `assert_is_empty`, `assertions_on_result_states`, and test assertion style

- `assert_is_empty = "warn"` existed in the initial commit `dd3ffc8` and was removed in current HEAD (`3072170`); the current workspace lint table (`Cargo.toml:42-78`) does not contain it. Requesting it explicitly with `-W clippy::assert_is_empty` produces `warning[E0602]: unknown lint`, confirming it is not a valid current Clippy lint. Removing it was correct; it should not be restored.
- `assertions_on_result_states = "warn"` remains enabled (`Cargo.toml:52`). The current tests use `unwrap_err()` where the error value is needed (crypto/IPC tests) and `matches!`/`assert!(!...)` where appropriate; fallback Clippy emitted no warnings under `-D warnings`. `assert!(temp_files.is_empty())` in `storage/file.rs:366` asserts collection state, not a `Result` state, and is clear and idiomatic (the explicit context message in `handlers.rs:534-537` is also good practice).
- Idiomatic recommendation: assert exact state/values directly (`assert!(items.is_empty())`, `assert_eq!`), and for `Result` use `expect`/`expect_err` or match the error when the error matters. Avoid `assert!(result.is_err())`/`assert!(result.is_ok())`, which triggered the `assertions_on_result_states` lint rationale and gives less diagnostic context. No lint configuration or warning suppression was added or changed during this audit.
- Existing workspace allowances (`doc_markdown`, `map_unwrap_or`, `missing_errors_doc`, `missing_panics_doc`, `must_use_candidate`, `unreadable_literal`, `similar_names`, `Cargo.toml:72-78`) were left untouched. No Clippy warnings were produced by the successful fallback commands.

## Platform Concerns and Limitations

- **Windows:** Local tests ran on `x86_64-pc-windows-msvc`; `write_atomic` replacement and rename-failure preservation tests passed. Windows `whoami`/`icacls` permission handling in `crypto.rs` and daemon temp-file creation is a behavioral dependency that can fail under constrained environments; no dedicated Windows ACL test currently exists. Named-pipe overwrite semantics differ from Unix and need to be covered when fixing P1-6. No live registry/system-proxy change was tested.
- **Linux:** Source review only (no Linux target installed and no Linux runtime). Linux backend parsing/units are covered by existing platform tests where cross-platform code permits, but `gsettings`/KDialog/KDE/NetworkManager/Xfconf/fallback behavior, `shell_cmd` timeout behavior, and file permission/cleanup behavior were not runtime-tested. Several Linux backends return `NotImplemented`.
- **macOS and other targets:** Not locally compilable (only Windows target installed). The non-Linux/Windows `set_sys_proxy` signature mismatch is an API hazard; the Xray `build.rs` grpc path requires `protoc` when gRPC is enabled. README marks macOS as untested.
- **Xray runtime:** No Xray binary was downloaded or executed during this read-only audit. P1-1's all-interface behavior is based on the generated configuration omitting `listen` and Xray's documented default; actual socket binding should be confirmed in a runtime integration test once an Xray binary is available.
- **IPC/daemon runtime:** Unit tests exercise framing/client validation and cleanup helpers; full daemon/GUI process interaction, concurrent second-instance behavior, and stalled-client shutdown were verified by source inspection and test design, not by launching an interactive GUI or real daemon pair.

## Consolidated Regression Test Checklist

| Finding | Minimum tests to add before accepting a fix |
|---|---|
| P1-1 | Default generated inbound JSON includes loopback `listen`; configured bind-address cases; optional Xray socket smoke test. |
| P1-2 | Distinct proxy/block/direct entries produced under all routing orders; direct domain/IP separation; empty-list filtering and default local IPs. |
| P1-3 | Partial key-write failure cleanup/atomic replacement; existing-key race; read with unavailable permission-repair path; keyring fallback outage; short key-file recovery error. |
| P1-4 | Reducer tests for `DaemonReady`/`finish_delete` error/running/success outcomes and retry/reconciliation without deadlocking. |
| P1-5 | Partial request timeout/close; server shutdown while a partial body is stalled; malformed/oversized server frames; concurrent connection bound. |
| P1-6 | Second listener cannot displace a live first listener; clean shutdown stops server/child; stale name cleanup only after owner exit. |
| P2-1 | Corrupt config boots with fallback state instead of exiting; backup bytes preserved; migration failure/retry idempotence and plaintext handling. |
| P2-2 | No silent adoption of unverified binary; tampered sidecar/binary rejection; `.part`/staging cleanup on checksum/fetch/extract failure; hash metadata verification. |
| P2-3 | Create-before-lock cleanup race; orphan `.json` policy; stale-age/active-lock behavior; windows ACL test; stop cleanup ordering. |
| P3-1 | Cross-target compile checks and Linux command-timeout test; backend dispatch/UnsupportedOS tests. |
| P3-2 | Opt-in/opt-out adaptive configuration and serialization; unchanged config when disabled; probe URL validation. |
| P3-3 | Durability/sync checks where testable; optional path-redaction and open-handle rename tests. |

## Audit Conclusion

Phase 1 is complete and read-only. The prior atomic-settings-replacement and log-redaction fixes are present and backed by passing tests. The remaining work is led by the default inbound exposure, routing copy-paste bug, encryption-key atomicity/permission handling, GUI sync-state reset, IPC server timeout/cancellation gaps, and daemon single-instance enforcement. No source or configuration changes were made in this phase; the only created files are `BATTAT_AUDIT.md` and `BATTAT_PROGRESS.md`.

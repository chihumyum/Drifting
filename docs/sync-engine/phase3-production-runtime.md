# Phase 3 production runtime composition

Status: implemented for already-activated provider bindings. Initial connection,
restore and provider switching remain separate durable orchestration flows; this
module never manufactures a binding or exposes unfinished UI.

`src/renderer/sync/production-runtime.ts` is the App-scope owner of the running
SyncEngine coordinator. It waits for `db:ready`, reads the single App-wide
provider authority, and mounts one `SqliteSyncGenerationRuntime` per active
SyncGeneration.
`sync:authority-changed` replaces the complete generation; `db:error` tears the
current generation down without making a later database recovery impossible.

## Product wiring

Each Hosted runtime receives:

- one shared Hosted immutable-object provider (`createHostedProvider`) backed by
  the native Tauri transport;
- the integrity-checking plaintext object codec; there is no Drifting-held
  Project content key, and the Hosted operator can process the synchronized objects;
- `nativeSyncAssetBlobPort`, so verified source blobs precede owner mutations;
- `productionSyncDomainMaterializationKernel`, never raw remote SQL;
- the durable non-secret native installation writer identity; and
- the local persistence barrier before segment sealing; and
- a lazy per-project `ProviderSnapshotPublisher` checkpoint hook using the same
  provider handle, object codec and native asset capture port.

The checkpoint hook is part of every mounted production project, rather than an
unreferenced library API. It opens its internal provider handle only when the scheduler
asks to evaluate checkpoint policy. The shared policy then refuses capture for
detached/non-active SyncGenerations or any open frontier gap, semantic conflict or
blocked quarantine, and publishes blobs/package/commit marker in that order.

The supervisor validates that all bindings have the same provider mode and
authority generation; only Hosted bindings are mounted. Local mode returns before loading the native writer
identity, constructing a provider or installing network/lifecycle callbacks.

Native asset attempt reconciliation runs before any project cycle. This finishes
or rolls back crash-interrupted asset activation receipts before a remote
`asset.bind` can be applied. A failing storage reconciliation is reported and
skipped; it never keeps the runtime from mounting. An activation that still
throws is reported as `sync-activation-failed`, and Account settings shows that
sync could not start instead of waiting forever.

`ProductSyncRuntimeControl` is the only UI-facing bridge. The active supervisor
attaches the current coordinator and removes it before generation replacement.
Its immutable snapshot contains only registered `syncGenerationIds`, an
`activationFailed` flag and sanitized phase/outcome/pending diagnostics; it cannot expose provider credentials,
filesystem references, resumable sessions, content or reducer payloads. Manual
sync requests are routed back to registered projects through this bridge.

## Lifecycle and replacement

Runtime reloads are serialized and revision-guarded. A stale async activation
cannot install callbacks after a database error, App provider transition, or
React unmount. Replacement first removes the old coordinator signals and
SyncGeneration registrations, then mounts the new authority generation.
Product UI continues to present Projects rather than transport generations.

The existing coordinator owns commit debounce, per-project adaptive foreground
polling, online/offline/resume triggers and best-effort lifecycle flush. A newly
mounted project receives the coordinator's immediate `start` cycle; subsequent
polls use the 5-second active, 30-second warm and 60-second idle cadence without
letting one project's activity accelerate every SyncGeneration. This remains
foreground pull rather than push or background realtime. Network I/O never runs
inside an authored SQLite transaction and provider failure never blocks local
editing.

Each cycle, and each checkpoint capture, first drains pending authored local
writes (`flushLocalSyncDurability`: the active editor, open Yjs documents,
pending asset files and atomic sync transactions) without running close-only
lifecycle steps (`v2-handoff`, WAL `TRUNCATE` checkpoints, Markdown projections
or keychain writes). A local write that failed elsewhere, such as an entity
transaction, an asset file or a Yjs persistence batch, surfaces there once. The
runtime wraps that failure as
`SyncLocalFlushError` (`LOCAL_FLUSH_FAILED`, retryable), so the coordinator
retries the cycle with backoff and it is reported as `local-flush-failed` with
`reason: sync-cycle` rather than as `sync-blocked`. Only non-retryable stops
other than sign-out, cancellation and project deletion are `sync-blocked:<code>`.

## Checkpoint capture failures

By the checkpoint step a cycle has pulled, applied and published, so a
checkpoint that cannot be captured does not undo that. The publisher wraps a
failure of the capture step alone (reading and building the package, not the
flush before it, staging or upload) as `SyncSnapshotCaptureError`
(`SNAPSHOT_CAPTURE_FAILED`, not retryable, message of its cause). The cycle
lane keeps such a failure as `lastCheckpointError` with a count of
`checkpointFailures` and finishes the cycle as a success; any other error at
checkpointing, or one met while cancelling, still fails the cycle. Genesis
provisioning, which captures through the same publisher, and book export,
which captures directly, still fail on it.

The failure stays visible while it lasts. The runtime diagnostics carry
`checkpointErrorCode` (the cause's code, such as `ORDER_AUTHORITY_MISSING`)
and `checkpointFailures` until a checkpoint is created; the sanitized
diagnostic summary lists that code beside the cycles' own. Each failed capture
is reported as `sync-checkpoint-failed:<code>`, at most once an hour per code
by the crash reporter's own throttle.

When the cause is a missing order register (`NormalizedOrderAuthorityMissingError`),
the production checkpoint hook (`withCheckpointCaptureRecovery`) first repairs
it: `repairLibraryItemOrderAuthority` gives every live
library item without a current-incarnation register one, after the last placed
item and in UTF-8 id order, as one ordinary `library.order-repair` change set
through the authored runner, and ranks the local `orderKey` projection the way a
remote apply of it would. The next cycle seals and publishes the repair, and
that cycle's checkpoint is captured. A repair that cannot commit is reported as
`sync-order-repair-failed`.

Several devices may repair at once and still converge. Each order register is
a last-writer-wins register per item under the total sync order, so every
replica keeps the same winner whatever the arrival order. Which items are
missing, and the keys they get, depend only on replicated state (rows,
lifecycles, registers), so devices that have seen the same history write the
same keys; devices that have not still agree on the winner, and equal keys are
ordered by id as any tie is. A placed item is never written again, so once a
repair has arrived no device repairs that item a second time. Only library
items are repaired; a missing register in another list is reported and left as
it is. The sync-health model, which only shows problems the author can act on,
does not show it.

## Machine acceptance

```bash
pnpm exec vitest run \
  src/renderer/sync/production-runtime.test.ts \
  src/renderer/sync/production-runtime-failures.test.ts \
  src/renderer/sync/product-runtime-control.test.ts \
  src/renderer/sync/app-authority-repository.integration.test.ts \
  src/renderer/sync/checkpoint/provider-publisher.integration.test.ts \
  src/renderer/sync/checkpoint/capture-recovery.test.ts \
  src/renderer/sync/checkpoint/order-authority-repair.integration.test.ts \
  src/renderer/sync/engine/cycle.test.ts \
  src/renderer/sync/engine/status-store.test.ts
pnpm exec eslint \
  src/renderer/sync/production-runtime.ts \
  src/renderer/sync/production-runtime.test.ts \
  src/renderer/sync/production-runtime-failures.test.ts \
  src/renderer/sync/product-runtime-control.ts \
  src/renderer/sync/product-runtime-control.test.ts \
  src/renderer/sync/app-authority-repository.ts \
  src/renderer/app/effects/AppEffects.tsx \
  src/renderer/lib/events.ts --max-warnings=0
pnpm typecheck
```

Machine-readable evidence:
[`acceptance/phase3-production-runtime.json`](acceptance/phase3-production-runtime.json).

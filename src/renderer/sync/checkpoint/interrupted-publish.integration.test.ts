import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';

import { and, eq } from 'drizzle-orm';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { ProductFileBackedSqliteGateway } from '../../lib/agent/runtime/acceptance/p3-file-backed-sqlite';
import type { DbClient } from '../../lib/db';
import {
  BookNodeTable,
  NodeContentTable,
  ProjectTable,
  SyncBlobStateTable,
  SyncCheckpointTable,
  SyncFrontierTable,
  SyncGenerationTable,
  SyncLocalObjectTable,
  SyncProviderBindingTable,
  SyncQuarantinedObjectTable,
  SyncRemoteObjectTable,
  SyncSegmentTable,
  SyncTransferTable,
} from '../../schema/drizzle';
import { SyncLogCompactor } from '../compaction/policy';
import type { SyncEngineBlobPort } from '../engine/blob-port';
import { SqliteSyncGenerationRuntime } from '../engine/durable-runtime';
import { PlaintextSyncEngineObjectCodec } from '../engine/plaintext-object-codec';
import {
  recordAuthoredChangeSetInTransaction,
  SyncChangeBuilder,
  type SyncWriterIdentitySource,
} from '../journal';
import {
  sha256Bytes,
  type LocalObjectRef,
  type ObjectLogProvider,
  type ProviderBinding,
  type ProviderGeneration,
  type SyncObjectKind,
} from '../protocol';
import { MemoryObjectLogProvider, MemoryProviderLocalObjectStore } from '../providers';
import { throwIfProviderAborted } from '../providers/provider-error';
import {
  invalidateSqliteReducerStateCache,
  observeLocalAuthoredReducerInTransaction,
  type SyncDomainMaterializationKernel,
} from '../reducer';
import { createProviderCheckpointHook, ProviderSnapshotPublisher } from './provider-publisher';

/*
 * A snapshot upload that reached the provider before the client gave up on it
 * (a cancelled cycle, a lost response) leaves its local row `publishing`. The
 * next pull lists that object; it must reuse the row instead of inserting a
 * second one for the same logical key, which the unique index refused on every
 * cycle and stopped the project's sync for good (alpha.12 and alpha.15
 * reports).
 */

const PROJECT_ID = 'project-interrupted-publish';
const SYNC_GENERATION_ID = 'sync-generation-interrupted-publish';
const PROJECT_SYNC_ID = 'project-sync-interrupted-publish';
const NODE_ID = 'node-interrupted-publish';
const NOW = '2026-10-01T12:00:00.000Z';
const NOW_MS = Date.parse(NOW);
const UNIQUE_LOGICAL_KEY =
  /UNIQUE constraint failed: sync_local_object\.sync_generation_id, sync_local_object\.logical_key_id/u;

const directories: string[] = [];
const gateways: ProductFileBackedSqliteGateway[] = [];
let nextRef = 1;

const titleKernel: SyncDomainMaterializationKernel = {
  async validate() {
    return [];
  },
  async materialize({ tx, effects }) {
    for (const effect of effects) {
      if (
        effect.materialize &&
        effect.type === 'field.set' &&
        effect.target.kind === 'node' &&
        effect.target.id === NODE_ID &&
        effect.field === 'title' &&
        typeof effect.value === 'string'
      ) {
        await tx.update(BookNodeTable).set({ title: effect.value }).where(eq(BookNodeTable.id, NODE_ID));
      }
    }
  },
};

const noBlobs: SyncEngineBlobPort = {
  async prepareOutbound() {
    throw new Error('No asset is expected in this fixture');
  },
  async verifyAndInstallInbound() {
    throw new Error('No asset is expected in this fixture');
  },
};

interface World {
  readonly clock: { value: number };
  readonly objects: MemoryProviderLocalObjectStore;
  /** Prunes like Hosted, so snapshot objects are part of every pull's backlog. */
  readonly provider: MemoryObjectLogProvider;
}

interface Device {
  readonly id: string;
  readonly db: DbClient;
  readonly gateway: ProductFileBackedSqliteGateway;
  readonly identity: SyncWriterIdentitySource;
  readonly binding: ProviderBinding;
  readonly generation: ProviderGeneration;
  readonly runtime: SqliteSyncGenerationRuntime;
  readonly checkpoints: boolean;
}

function createWorld(): World {
  const clock = { value: NOW_MS };
  const objects = new MemoryProviderLocalObjectStore();
  const provider = new MemoryObjectLogProvider(objects, {
    pruning: { graceMs: 30 * 24 * 60 * 60 * 1_000, nowMs: () => clock.value },
  });
  return { clock, objects, provider };
}

async function createDatabase(deviceId: string): Promise<{ db: DbClient; gateway: ProductFileBackedSqliteGateway }> {
  const directory = await mkdtemp(path.join(tmpdir(), `drifting-interrupted-publish-${deviceId}-`));
  directories.push(directory);
  const gateway = new ProductFileBackedSqliteGateway(path.join(directory, 'drifting.db'));
  gateways.push(gateway);
  const db = gateway.client();
  await db.insert(ProjectTable).values({
    id: PROJECT_ID,
    userId: 'local-user',
    name: 'Interrupted publish',
    createdAt: NOW,
    updatedAt: NOW,
  });
  await db.insert(BookNodeTable).values({
    id: NODE_ID,
    projectId: PROJECT_ID,
    kind: 'chapter',
    title: 'Initial',
    summary: '',
    writingStatus: 'draft',
    positionX: 0,
    positionY: 0,
    createdAt: NOW,
    updatedAt: NOW,
  });
  await db.insert(NodeContentTable).values({
    nodeId: NODE_ID,
    contentJson: '{"type":"doc","content":[]}',
    createdAt: NOW,
    updatedAt: NOW,
  });
  await db.insert(SyncGenerationTable).values({
    syncGenerationId: SYNC_GENERATION_ID,
    projectId: PROJECT_ID,
    projectSyncId: PROJECT_SYNC_ID,
    generationNumber: 1,
    protocolVersion: 1,
    domainSchemaVersion: 1,
    status: 'active',
    createdAt: NOW,
    updatedAt: NOW,
  });
  // A ready binding requires a completed connect attempt whose marker row
  // exists; that marker never had local bytes, so it is recorded as removed.
  const run = (sql: string, ...values: unknown[]) => gateway.database.prepare(sql).run(...(values as never[]));
  run(
    `INSERT INTO sync_connect_attempt
      (attempt_id, authority_generation, kind, target_mode, target_account_subject_id,
       target_credential_secret_ref, state, created_at, updated_at)
     VALUES ('connect-hosted', 1, 'connect', 'hosted', 'account', ?, 'preparing', ?, ?)`,
    `secret-${deviceId}`, NOW, NOW,
  );
  run(
    `UPDATE sync_app_authority SET transition_state = 'connecting', target_mode = 'hosted',
       attempt_id = 'connect-hosted', updated_at = ? WHERE id = 'app'`,
    NOW,
  );
  run(
    `INSERT INTO sync_remote_object
      (id, sync_generation_id, provider_object_id, logical_key_id, object_kind,
       stored_sha256, size_bytes, first_observed_at, last_observed_at, removed_at)
     VALUES ('connect-marker', ?, 'connect-provider-marker', 'connect-logical-marker',
             'snapshot-commit', ?, 1, ?, ?, ?)`,
    SYNC_GENERATION_ID, '0'.repeat(64), NOW, NOW, NOW,
  );
  run(
    `INSERT INTO sync_connect_generation_attempt
      (attempt_id, source_sync_generation_id, commit_marker_object_id, state, created_at, updated_at)
     VALUES ('connect-hosted', ?, 'connect-marker', 'committed', ?, ?)`,
    SYNC_GENERATION_ID, NOW, NOW,
  );
  run(
    `UPDATE sync_connect_generation_attempt SET state = 'activated', activation_receipt = 'test',
       activated_at = ?, updated_at = ? WHERE attempt_id = 'connect-hosted'`,
    NOW, NOW,
  );
  run(
    `UPDATE sync_connect_attempt SET state = 'completed', completed_at = ?, updated_at = ?
     WHERE attempt_id = 'connect-hosted'`,
    NOW, NOW,
  );
  run(
    `UPDATE sync_app_authority SET mode = 'hosted', generation = 2, transition_state = 'stable',
       target_mode = NULL, attempt_id = NULL, updated_at = ? WHERE id = 'app'`,
    NOW,
  );
  run(
    `INSERT INTO sync_provider_account
      (id, singleton_key, authority_id, provider_kind, authority_generation,
       account_subject_id, credential_secret_ref, created_at, updated_at)
     VALUES (?, 1, 'app', 'hosted', 2, 'account', ?, ?, ?)`,
    `account-${deviceId}`, `secret-${deviceId}`, NOW, NOW,
  );
  await db.insert(SyncProviderBindingTable).values({
    syncGenerationId: SYNC_GENERATION_ID,
    providerAccountId: `account-${deviceId}`,
    providerNamespace: 'reference-provider',
    state: 'ready',
    connectedAt: NOW,
    updatedAt: NOW,
  });
  return { db, gateway };
}

/**
 * A device wired like production: a Hosted-like pruning provider, and (with
 * `checkpoints`) the provider checkpoint hook with pruning switched off.
 */
async function createDevice(
  world: World,
  id: string,
  options: {
    readonly checkpoints?: boolean;
    readonly opened?: { db: DbClient; gateway: ProductFileBackedSqliteGateway };
  } = {},
): Promise<Device> {
  const { db, gateway } = options.opened ?? (await createDatabase(id));
  const checkpoints = options.checkpoints ?? false;
  const identity: SyncWriterIdentitySource = {
    installationId: `installation-${id}`,
    createWriterIdentity: () => ({ writerId: `writer-${id}`, writerEpoch: `epoch-${id}` }),
  };
  const binding: ProviderBinding = {
    bindingId: `binding-${id}`,
    syncGenerationId: SYNC_GENERATION_ID,
    accountRef: null,
    secretRef: null,
    authorityGeneration: 2,
  };
  const objectCodec = new PlaintextSyncEngineObjectCodec({
    allocate: (input) => world.objects.ref(`${id}.${input.purpose}.${nextRef++}`),
    read: (ref, signal) => world.objects.read(ref, signal),
    write: (ref, bytes, signal) => world.objects.write(ref, bytes, signal),
  });
  const nowMs = () => world.clock.value;
  const nowIso = () => new Date(world.clock.value).toISOString();
  const generation = await world.provider.openGeneration(binding);
  const checkpoint = checkpoints
    ? createProviderCheckpointHook({
        db,
        syncGenerationId: SYNC_GENERATION_ID,
        publisher: new ProviderSnapshotPublisher({
          db,
          projectId: PROJECT_ID,
          syncGenerationId: SYNC_GENERATION_ID,
          provider: world.provider,
          providerGeneration: generation,
          objectCodec,
          blobPort: noBlobs,
          assetCapturePort: {
            async captureCanonicalSource() {
              throw new Error('No asset is expected in this fixture');
            },
          },
          nowMs,
          nowIso,
        }),
        nowMs,
        prunesHistory: true,
        compaction: new SyncLogCompactor({
          db,
          syncGenerationId: SYNC_GENERATION_ID,
          provider: world.provider,
          providerGeneration: generation,
          objectCodec,
          pruneEnabled: false,
          nowMs,
        }),
      })
    : undefined;
  const runtime = new SqliteSyncGenerationRuntime({
    db,
    syncGenerationId: SYNC_GENERATION_ID,
    projectId: PROJECT_ID,
    provider: world.provider,
    providerBinding: binding,
    objectCodec,
    writerIdentity: identity,
    domainKernel: titleKernel,
    clock: { nowMs, nowIso },
    ...(checkpoint ? { checkpoint } : {}),
  });
  return { id, db, gateway, identity, binding, generation, runtime, checkpoints };
}

/** Closes the device's database file and opens it again, as an updated app does. */
async function restart(world: World, device: Device): Promise<Device> {
  await device.gateway.close();
  gateways.splice(gateways.indexOf(device.gateway), 1);
  invalidateSqliteReducerStateCache();
  const gateway = new ProductFileBackedSqliteGateway(device.gateway.databasePath);
  gateways.push(gateway);
  return createDevice(world, device.id, {
    checkpoints: device.checkpoints,
    opened: { db: gateway.client(), gateway },
  });
}

async function authorTitle(world: World, device: Device, title: string): Promise<void> {
  invalidateSqliteReducerStateCache();
  world.clock.value += 1_000;
  const clock = { nowMs: world.clock.value, nowIso: new Date(world.clock.value).toISOString() };
  const changes = new SyncChangeBuilder();
  changes.add({
    action: 'field.set',
    target: { family: 'entity', kind: 'node', id: NODE_ID, incarnation: 0 },
    payload: { field: 'title', value: title },
  });
  await device.db.transaction(async (tx) => {
    await tx.update(BookNodeTable).set({ title }).where(eq(BookNodeTable.id, NODE_ID));
    const recorded = await recordAuthoredChangeSetInTransaction(tx, {
      projectId: PROJECT_ID,
      projectSyncId: PROJECT_SYNC_ID,
      syncGenerationId: SYNC_GENERATION_ID,
      identity: device.identity,
      clock,
    }, changes);
    await observeLocalAuthoredReducerInTransaction(tx, { changeSet: recorded.changeSet, clock });
  });
}

async function cycle(device: Device, controller = new AbortController()) {
  invalidateSqliteReducerStateCache();
  return device.runtime.runCycle(new Set(['manual']), controller.signal);
}

type UploadInput = Parameters<ObjectLogProvider['uploadImmutable']>[0];

/**
 * The first upload of `objectKind` from `device` reaches the provider, then
 * the client fails it as `afterUpload` does.
 */
function interruptUploadOnce(
  world: World,
  device: Device,
  objectKind: SyncObjectKind,
  afterUpload: (input: UploadInput) => never,
): void {
  const upload = world.provider.uploadImmutable.bind(world.provider);
  let fired = false;
  vi.spyOn(world.provider, 'uploadImmutable').mockImplementation(async (input) => {
    const result = await upload(input);
    if (fired || input.objectKind !== objectKind || input.generation.bindingId !== device.binding.bindingId) {
      return result;
    }
    fired = true;
    afterUpload(input);
  });
}

/** Suspend, quit or going offline while the request completes: Hosted throws after it. */
function cancelCycle(controller: AbortController) {
  return (input: UploadInput): never => {
    controller.abort();
    throwIfProviderAborted(input.signal);
    throw new Error('unreachable: the cycle was cancelled');
  };
}

function loseResponse(): never {
  throw Object.assign(new Error('provider-unavailable'), { code: 'provider-unavailable', retryable: true });
}

async function title(device: Device): Promise<string | undefined> {
  return (await device.db.select({ title: BookNodeTable.title }).from(BookNodeTable))[0]?.title;
}

async function onlyCheckpoint(device: Device) {
  const rows = await device.db.select().from(SyncCheckpointTable);
  expect(rows).toHaveLength(1);
  return rows[0]!;
}

async function localObjects(device: Device, objectKind: SyncObjectKind) {
  return device.db
    .select()
    .from(SyncLocalObjectTable)
    .where(
      and(
        eq(SyncLocalObjectTable.syncGenerationId, SYNC_GENERATION_ID),
        eq(SyncLocalObjectTable.objectKind, objectKind),
      ),
    );
}

async function rowsForLogicalKey(device: Device, logicalKeyId: string) {
  return device.db
    .select({ id: SyncLocalObjectTable.id, state: SyncLocalObjectTable.state })
    .from(SyncLocalObjectTable)
    .where(
      and(
        eq(SyncLocalObjectTable.syncGenerationId, SYNC_GENERATION_ID),
        eq(SyncLocalObjectTable.logicalKeyId, logicalKeyId),
      ),
    );
}

async function remoteKinds(world: World, device: Device): Promise<string[]> {
  return (await world.provider.listInventory({ generation: device.generation })).objects
    .map((object) => object.objectKind)
    .sort();
}

async function appliedSeq(device: Device, writer: Device): Promise<number> {
  const [row] = await device.db
    .select({ appliedSeq: SyncFrontierTable.appliedSeq })
    .from(SyncFrontierTable)
    .where(eq(SyncFrontierTable.writerId, `writer-${writer.id}`));
  return row?.appliedSeq ?? 0;
}

function expectSqliteClean(device: Device): void {
  expect(device.gateway.database.prepare('PRAGMA foreign_key_check').all()).toEqual([]);
  expect(device.gateway.database.prepare('PRAGMA integrity_check').all()).toEqual([
    { integrity_check: 'ok' },
  ]);
}

afterEach(async () => {
  vi.restoreAllMocks();
  invalidateSqliteReducerStateCache();
  for (const gateway of gateways.splice(0)) await gateway.close();
  for (const directory of directories.splice(0)) await rm(directory, { recursive: true, force: true });
});

describe('a snapshot upload that reached the provider before the client gave up on it', () => {
  it.each([
    { cutOff: 'the cycle is cancelled after the upload completed', fail: cancelCycle },
    { cutOff: 'the upload response is lost', fail: () => loseResponse },
  ])('keeps the project syncing and finishes the checkpoint when $cutOff', async ({ fail }) => {
    const world = createWorld();
    const a = await createDevice(world, 'a', { checkpoints: true });
    const b = await createDevice(world, 'b');

    await authorTitle(world, a, 'One');
    const controller = new AbortController();
    interruptUploadOnce(world, a, 'checkpoint', fail(controller));
    await expect(cycle(a, controller)).rejects.toThrow();
    vi.restoreAllMocks();

    const captured = await onlyCheckpoint(a);
    expect(captured.state).toBe('publishing');
    const [packageRow] = await localObjects(a, 'checkpoint');
    expect(packageRow).toMatchObject({ logicalKeyId: captured.logicalKeyId, state: 'publishing' });
    expect(await remoteKinds(world, a)).toEqual(['checkpoint', 'segment']);

    await cycle(b);
    expect(await title(b)).toBe('One');
    await authorTitle(world, b, 'Two');
    await cycle(b);

    // The pull lists the package A was still publishing; the checkpoint step
    // of the same cycle finds it by stat and publishes the marker.
    await expect(cycle(a)).resolves.toMatchObject({ checkpointCreated: true });
    expect(await title(a)).toBe('Two');
    expect(await onlyCheckpoint(a)).toMatchObject({ checkpointId: captured.checkpointId, state: 'published' });
    expect(await rowsForLogicalKey(a, packageRow!.logicalKeyId)).toEqual([
      { id: packageRow!.id, state: 'published' },
    ]);
    expect((await localObjects(a, 'snapshot-commit')).map(({ state }) => state)).toEqual(['published']);
    expect(await remoteKinds(world, a)).toEqual(['checkpoint', 'segment', 'segment', 'snapshot-commit']);
    const uploads = await a.db
      .select({ objectKind: SyncTransferTable.objectKind, state: SyncTransferTable.state })
      .from(SyncTransferTable)
      .where(eq(SyncTransferTable.direction, 'upload'));
    expect(uploads.map(({ objectKind }) => objectKind).sort()).toEqual(['checkpoint', 'segment', 'snapshot-commit']);
    expect(uploads.every(({ state }) => state === 'completed')).toBe(true);

    // Local edits upload again.
    await authorTitle(world, a, 'Three');
    await cycle(a);
    await cycle(b);
    expect(await title(b)).toBe('Three');
    expect(await a.db.select().from(SyncProviderBindingTable)).toMatchObject([{ state: 'ready' }]);
    expectSqliteClean(a);
    expectSqliteClean(b);
  });

  it('lets an install already stuck on such a row sync again after updating, without repair', async () => {
    const world = createWorld();
    let a = await createDevice(world, 'a', { checkpoints: true });
    const b = await createDevice(world, 'b');

    // The package lands, then the commit marker upload is cut off after it
    // reached the provider: the published checkpoint is visible remotely
    // while locally the marker is still `publishing`.
    await authorTitle(world, a, 'One');
    const interrupted = new AbortController();
    interruptUploadOnce(world, a, 'snapshot-commit', cancelCycle(interrupted));
    await expect(cycle(a, interrupted)).rejects.toThrow('cancelled');
    vi.restoreAllMocks();

    // The author keeps writing; each later cycle sealed it and then stopped.
    await authorTitle(world, a, 'Written while stuck');
    const cancelled = new AbortController();
    const listChanges = world.provider.listChanges.bind(world.provider);
    vi.spyOn(world.provider, 'listChanges').mockImplementation(async (input) => {
      if (input.generation.bindingId === a.binding.bindingId) {
        cancelled.abort();
        throwIfProviderAborted(cancelled.signal);
      }
      return listChanges(input);
    });
    await expect(cycle(a, cancelled)).rejects.toThrow('cancelled');
    vi.restoreAllMocks();

    // Meanwhile the other device's edits wait on the provider.
    await cycle(b);
    await authorTitle(world, b, 'Two');
    await cycle(b);

    // This is the state the reports show: the marker is on the provider with
    // the bytes of the row still publishing, and the second row the pull used
    // to insert for its logical key is refused by the unique index.
    const captured = await onlyCheckpoint(a);
    expect(captured.state).toBe('publishing');
    const [marker] = await localObjects(a, 'snapshot-commit');
    expect(marker).toMatchObject({ state: 'publishing' });
    const remoteMarker = await world.provider.statImmutable({
      generation: a.generation,
      objectKind: 'snapshot-commit',
      logicalKeyId: marker!.logicalKeyId,
    });
    expect(remoteMarker).toMatchObject({
      storedSha256: `sha256:${marker!.storedSha256}`,
      sizeBytes: marker!.sizeBytes,
    });
    expect(await a.db.select().from(SyncSegmentTable).where(eq(SyncSegmentTable.state, 'sealed'))).toHaveLength(1);
    expect(() =>
      a.gateway.database
        .prepare(
          `INSERT INTO sync_local_object
            (id, sync_generation_id, object_kind, logical_key_id, storage_ref, stored_sha256,
             size_bytes, codec, state, created_at)
           VALUES (?, ?, 'snapshot-commit', ?, 'stuck.inbox', ?, ?, 'opaque', 'staged', ?)`,
        )
        .run(
          JSON.stringify(['local-object', SYNC_GENERATION_ID, marker!.logicalKeyId]),
          SYNC_GENERATION_ID,
          marker!.logicalKeyId,
          marker!.storedSha256,
          marker!.sizeBytes,
          NOW,
        ),
    ).toThrow(UNIQUE_LOGICAL_KEY);

    // The updated app opens the same database and syncs without any repair.
    a = await restart(world, a);
    await expect(cycle(a)).resolves.toMatchObject({ publishedSegments: 1, checkpointCreated: true });
    expect(await title(a)).toBe('Two');
    expect(await onlyCheckpoint(a)).toMatchObject({ checkpointId: captured.checkpointId, state: 'published' });
    expect(await rowsForLogicalKey(a, marker!.logicalKeyId)).toEqual([{ id: marker!.id, state: 'published' }]);
    expect(await a.db.select().from(SyncSegmentTable).where(eq(SyncSegmentTable.state, 'sealed'))).toEqual([]);
    expect(await remoteKinds(world, a)).toEqual(['checkpoint', 'segment', 'segment', 'segment', 'snapshot-commit']);

    await cycle(b);
    expect(await appliedSeq(b, a)).toBe(2);
    expect(await a.db.select().from(SyncProviderBindingTable)).toMatchObject([{ state: 'ready' }]);
    expectSqliteClean(a);
  });

  it('keeps a blob row the checkpoint was still publishing instead of staging a download over it', async () => {
    const world = createWorld();
    const a = await createDevice(world, 'a', { checkpoints: true });
    // A verified local blob, as an authored image leaves it.
    const bytes = new TextEncoder().encode('synthetic image bytes');
    const sha256 = await sha256Bytes(bytes);
    const hex = sha256.slice('sha256:'.length);
    const logicalKeyId = await sha256Bytes(new TextEncoder().encode(`blob\0${SYNC_GENERATION_ID}\0${sha256}`));
    const sourceRef = world.objects.ref('a.authored.blob') as LocalObjectRef;
    await world.objects.write(sourceRef, bytes, new AbortController().signal);
    const blobRowId = JSON.stringify(['local-object', SYNC_GENERATION_ID, logicalKeyId]);
    await a.db.insert(SyncLocalObjectTable).values({
      id: blobRowId,
      syncGenerationId: SYNC_GENERATION_ID,
      objectKind: 'blob',
      logicalKeyId,
      storageRef: sourceRef,
      storedSha256: hex,
      contentSha256: hex,
      sizeBytes: bytes.byteLength,
      codec: 'raw',
      state: 'verified',
      createdAt: NOW,
      verifiedAt: NOW,
    });
    await a.db.insert(SyncBlobStateTable).values({
      syncGenerationId: SYNC_GENERATION_ID,
      blobId: sha256,
      logicalKeyId,
      contentSha256: hex,
      sizeBytes: bytes.byteLength,
      mime: 'image/png',
      localObjectId: blobRowId,
      localState: 'verified',
      remoteState: 'missing',
      verifiedAt: NOW,
      updatedAt: NOW,
    });
    await authorTitle(world, a, 'One');

    // The cycle uploads the blob, then the checkpoint re-publishes it; the
    // cycle is cancelled once that stat has answered.
    const controller = new AbortController();
    const stat = world.provider.statImmutable.bind(world.provider);
    let blobStats = 0;
    vi.spyOn(world.provider, 'statImmutable').mockImplementation(async (input) => {
      const result = await stat(input);
      if (input.objectKind === 'blob' && ++blobStats === 2) {
        controller.abort();
        throwIfProviderAborted(controller.signal);
      }
      return result;
    });
    await expect(cycle(a, controller)).rejects.toThrow('cancelled');
    vi.restoreAllMocks();
    expect(await rowsForLogicalKey(a, logicalKeyId)).toEqual([{ id: blobRowId, state: 'publishing' }]);

    // The next pull lists the blob for the first time. It used to stage a
    // download over this row, which the checkpoint then refused to publish
    // on every cycle.
    await expect(cycle(a)).resolves.toMatchObject({ checkpointCreated: true });
    expect(await localObjects(a, 'blob')).toMatchObject([
      { id: blobRowId, storageRef: sourceRef, storedSha256: hex, state: 'published' },
    ]);
    expect(
      await a.db.select().from(SyncTransferTable).where(eq(SyncTransferTable.direction, 'download')),
    ).toEqual([]);
    expect((await onlyCheckpoint(a)).state).toBe('published');
    expectSqliteClean(a);
  });

  it('quarantines provider bytes that differ from the row still publishing and keeps the local bytes', async () => {
    const world = createWorld();
    const a = await createDevice(world, 'a', { checkpoints: true });
    await authorTitle(world, a, 'One');

    // Different bytes take the package's logical key on the provider just
    // before A's publisher looks: the row stays `publishing`.
    const foreign = new TextEncoder().encode('not the package this installation captured');
    const foreignRef = world.objects.ref('foreign.package') as LocalObjectRef;
    await world.objects.write(foreignRef, foreign, new AbortController().signal);
    const stat = world.provider.statImmutable.bind(world.provider);
    let raced = false;
    vi.spyOn(world.provider, 'statImmutable').mockImplementation(async (input) => {
      if (!raced && input.objectKind === 'checkpoint') {
        raced = true;
        await world.provider.uploadImmutable({
          generation: input.generation,
          sourceRef: foreignRef,
          objectKind: 'checkpoint',
          logicalKeyId: input.logicalKeyId,
          storedSha256: await sha256Bytes(foreign),
          sizeBytes: foreign.byteLength,
          transferId: 'foreign-package',
          signal: new AbortController().signal,
        });
      }
      return stat(input);
    });
    await expect(cycle(a)).rejects.toThrow('conflicting immutable bytes');
    vi.restoreAllMocks();
    const [before] = await localObjects(a, 'checkpoint');
    expect(before).toMatchObject({ state: 'publishing' });
    const localBytes = await world.objects.read(before!.storageRef as LocalObjectRef, new AbortController().signal);

    // The pull neither inserts a second row nor overwrites this one: the
    // provider copy goes to its own quarantine row and the binding blocks.
    await expect(cycle(a)).resolves.toMatchObject({ converged: false, checkpointCreated: false });
    expect(await a.db.select().from(SyncProviderBindingTable)).toMatchObject([{ state: 'blocked-corrupt' }]);
    expect(await localObjects(a, 'checkpoint')).toEqual([before]);
    expect(await rowsForLogicalKey(a, before!.logicalKeyId)).toEqual([{ id: before!.id, state: 'publishing' }]);
    expect(await world.objects.read(before!.storageRef as LocalObjectRef, new AbortController().signal))
      .toEqual(localBytes);
    const [quarantine] = await a.db.select().from(SyncQuarantinedObjectTable);
    expect(quarantine).toMatchObject({ reason: 'logical-key-object-collision', state: 'blocked-corrupt' });
    expect(quarantine!.localObjectId).not.toBe(before!.id);
    const [foreignRemote] = await a.db
      .select()
      .from(SyncRemoteObjectTable)
      .where(eq(SyncRemoteObjectTable.id, quarantine!.remoteObjectId!));
    expect(foreignRemote).toMatchObject({
      logicalKeyId: before!.logicalKeyId,
      storedSha256: (await sha256Bytes(foreign)).slice('sha256:'.length),
    });
    expect((await onlyCheckpoint(a)).state).not.toBe('published');
    expectSqliteClean(a);
  });
});

import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';

import { and, asc, eq } from 'drizzle-orm';
import { afterEach, describe, expect, it } from 'vitest';

import type { LibraryItem } from '../../domain/library-item';
import { ProductFileBackedSqliteGateway } from '../../lib/agent/runtime/acceptance/p3-file-backed-sqlite';
import type { DbClient } from '../../lib/db';
import {
  LibraryItemTable,
  ProjectTable,
  SyncCheckpointTable,
  SyncGenerationTable,
  SyncOrderRegisterTable,
  SyncProviderBindingTable,
} from '../../schema/drizzle';
import { createLibraryItemSqliteRepository } from '../../sqlite-repo/library-item-repo';
import { libraryMutationPayload } from '../../usecase/library-item-payload';
import {
  planLibraryItemOrderRepairInTransaction,
  repairLibraryItemOrderAuthority,
} from '../../usecase/library-item-order-repair';
import type { SyncEngineBlobPort } from '../engine/blob-port';
import { SyncSnapshotCaptureError } from '../engine/cycle';
import { SqliteSyncGenerationRuntime, type SyncEngineRuntimeClock } from '../engine/durable-runtime';
import { PlaintextSyncEngineObjectCodec } from '../engine/plaintext-object-codec';
import {
  appendAuthoredDomainMutation,
  appendPlannedAuthoredOrderInTransaction,
  createAuthoredTransactionRunner,
  type SyncWriterIdentitySource,
} from '../journal';
import type { ProviderBinding, ProviderGeneration } from '../protocol';
import { MemoryObjectLogProvider, MemoryProviderLocalObjectStore } from '../providers';
import { invalidateSqliteReducerStateCache } from '../reducer';
import { productionSyncDomainMaterializationKernel } from '../reducer/production-domain-kernel';
import { captureSnapshot } from './capture';
import { withCheckpointCaptureRecovery, type CheckpointCaptureFailure } from './capture-recovery';
import { NormalizedOrderAuthorityMissingError } from './domain-catalog';
import { createProviderCheckpointHook, ProviderSnapshotPublisher } from './provider-publisher';

const PROJECT_ID = 'project-order-repair';
const SYNC_GENERATION_ID = 'sync-generation-order-repair';
const PROJECT_SYNC_ID = 'project-sync-order-repair';
const NOW = '2026-12-01T12:00:00.000Z';
const NOW_MS = Date.parse(NOW);
const PLACED = 'material-placed';
// Out of creation order, so the repair's id order is what places them.
const MISSING_B = 'material-missing-b';
const MISSING_A = 'material-missing-a';

const directories: string[] = [];
const gateways: ProductFileBackedSqliteGateway[] = [];

const noBlobs: SyncEngineBlobPort = {
  async prepareOutbound() {
    throw new Error('No asset is expected in this fixture');
  },
  async verifyAndInstallInbound() {
    throw new Error('No asset is expected in this fixture');
  },
};
const noAssets = {
  async captureCanonicalSource(): Promise<never> {
    throw new Error('No asset is expected in this fixture');
  },
};

interface World {
  readonly clock: { value: number };
  readonly objects: MemoryProviderLocalObjectStore;
  readonly provider: MemoryObjectLogProvider;
}

interface Device {
  readonly id: string;
  readonly db: DbClient;
  readonly runtime: SqliteSyncGenerationRuntime;
  readonly generation: ProviderGeneration;
  readonly run: ReturnType<typeof createAuthoredTransactionRunner>;
  readonly reports: CheckpointCaptureFailure[];
}

function createWorld(): World {
  const objects = new MemoryProviderLocalObjectStore();
  return { clock: { value: NOW_MS }, objects, provider: new MemoryObjectLogProvider(objects) };
}

/** A project bound to a ready Hosted generation, as a completed connect leaves it. */
async function createDatabase(deviceId: string) {
  const directory = await mkdtemp(path.join(tmpdir(), `drifting-order-repair-${deviceId}-`));
  directories.push(directory);
  const gateway = new ProductFileBackedSqliteGateway(path.join(directory, 'drifting.db'));
  gateways.push(gateway);
  const db = gateway.client();
  await db.insert(ProjectTable).values({
    id: PROJECT_ID,
    userId: 'local-user',
    name: 'Order repair project',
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
       stored_sha256, size_bytes, first_observed_at, last_observed_at)
     VALUES ('connect-marker', ?, 'connect-provider-marker', 'connect-logical-marker',
             'snapshot-commit', ?, 1, ?, ?)`,
    SYNC_GENERATION_ID, '0'.repeat(64), NOW, NOW,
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
  return db;
}

/**
 * One replica with the production domain kernel. With `checkpoints`, its
 * cycles capture a checkpoint whenever a change set is new, through the same
 * recovery the production runtime wraps around its hook.
 */
async function createDevice(world: World, id: string, options: { checkpoints: boolean }): Promise<Device> {
  const db = await createDatabase(id);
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
  let nextRef = 1;
  const objectCodec = new PlaintextSyncEngineObjectCodec({
    allocate: (input) => world.objects.ref(`${id}.${input.purpose}.${nextRef++}`),
    read: (ref, signal) => world.objects.read(ref, signal),
    write: (ref, bytes, signal) => world.objects.write(ref, bytes, signal),
  });
  const clock: SyncEngineRuntimeClock = {
    nowMs: () => world.clock.value,
    nowIso: () => new Date(world.clock.value).toISOString(),
  };
  const run = createAuthoredTransactionRunner({
    database: () => db,
    identity: async () => identity,
    clock: () => {
      world.clock.value += 1_000;
      return { nowMs: world.clock.value, nowIso: new Date(world.clock.value).toISOString() };
    },
    syncGenerationIds: {
      createSyncGenerationId: () => SYNC_GENERATION_ID,
      createProjectSyncId: () => PROJECT_SYNC_ID,
    },
  });
  const generation = await world.provider.openGeneration(binding);
  const reports: CheckpointCaptureFailure[] = [];
  let nextSnapshot = 1;
  const checkpoint = options.checkpoints
    ? withCheckpointCaptureRecovery(
        createProviderCheckpointHook({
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
            assetCapturePort: noAssets,
            nowMs: () => world.clock.value,
            nowIso: () => new Date(world.clock.value).toISOString(),
          }),
          createSnapshotId: () => `checkpoint-${id}-${nextSnapshot++}`,
          nowMs: () => world.clock.value,
          changeSetThreshold: 1,
          segmentByteThreshold: Number.MAX_SAFE_INTEGER,
          maxAgeMs: Number.MAX_SAFE_INTEGER,
        }),
        {
          repairOrderAuthority: () => repairLibraryItemOrderAuthority({ db, projectId: PROJECT_ID, run }),
          report: (failure) => reports.push(failure),
        },
      )
    : undefined;
  const runtime = new SqliteSyncGenerationRuntime({
    db,
    syncGenerationId: SYNC_GENERATION_ID,
    projectId: PROJECT_ID,
    provider: world.provider,
    providerBinding: binding,
    objectCodec,
    blobPort: noBlobs,
    writerIdentity: identity,
    domainKernel: productionSyncDomainMaterializationKernel,
    clock,
    checkpoint,
  });
  return { id, db, runtime, generation, run, reports };
}

function textItem(id: string): LibraryItem {
  return {
    id,
    projectId: PROJECT_ID,
    title: id,
    kind: 'text',
    assetId: null,
    externalUrl: null,
    previewImageUrl: null,
    bodyJson: null,
    notesJson: null,
    provenanceJson: null,
    orderKey: 0,
    folderId: null,
    taskTodos: true,
    createdAt: NOW,
    updatedAt: NOW,
  };
}

/**
 * A material committed through the authored path. Without `placed` it is
 * journaled the way `drifting-core`'s library writer does it: no order.
 */
async function createMaterial(device: Device, id: string, options: { placed: boolean }): Promise<void> {
  invalidateSqliteReducerStateCache();
  await device.run(PROJECT_ID, 'library.create', async ({ tx, changes }) => {
    const item = await createLibraryItemSqliteRepository(PROJECT_ID, tx).create(textItem(id));
    appendAuthoredDomainMutation(changes, {
      entityType: 'libraryItem',
      mutationType: 'create',
      entityId: id,
      projectId: PROJECT_ID,
      payload: libraryMutationPayload(item),
    });
    if (options.placed) {
      await appendPlannedAuthoredOrderInTransaction(tx, changes, {
        projectId: PROJECT_ID,
        listKind: 'library-item',
        scope: PROJECT_ID,
        desiredEntityIds: [id],
      });
    }
  });
}

async function cycle(device: Device) {
  invalidateSqliteReducerStateCache();
  return device.runtime.runCycle(new Set(['manual']), new AbortController().signal);
}

async function repair(device: Device): Promise<number> {
  invalidateSqliteReducerStateCache();
  return repairLibraryItemOrderAuthority({ db: device.db, projectId: PROJECT_ID, run: device.run });
}

async function registers(device: Device) {
  return device.db
    .select()
    .from(SyncOrderRegisterTable)
    .where(
      and(
        eq(SyncOrderRegisterTable.syncGenerationId, SYNC_GENERATION_ID),
        eq(SyncOrderRegisterTable.listKind, 'library-item'),
      ),
    )
    .orderBy(asc(SyncOrderRegisterTable.entityId));
}

/** The list as a reader sees it: ids by the numeric projection. */
async function shelf(device: Device): Promise<string[]> {
  const rows = await device.db
    .select({ id: LibraryItemTable.id, orderKey: LibraryItemTable.orderKey })
    .from(LibraryItemTable)
    .where(eq(LibraryItemTable.projectId, PROJECT_ID))
    .orderBy(asc(LibraryItemTable.orderKey), asc(LibraryItemTable.id));
  return rows.map((row) => `${row.orderKey}:${row.id}`);
}

async function pendingRepair(device: Device) {
  return device.db.transaction((tx) => planLibraryItemOrderRepairInTransaction(tx, PROJECT_ID));
}

async function remoteKinds(world: World, generation: ProviderGeneration): Promise<string[]> {
  const page = await world.provider.listInventory({ generation });
  return page.objects.map(({ objectKind }) => objectKind).sort();
}

async function capture(device: Device) {
  return captureSnapshot({
    db: device.db,
    projectId: PROJECT_ID,
    syncGenerationId: SYNC_GENERATION_ID,
    snapshotId: `probe-${device.id}`,
    snapshotKind: 'checkpoint',
    packageLogicalKeyId: 'probe-package',
    capturedAt: { wallMs: NOW_MS, counter: 0 },
    committedAt: { wallMs: NOW_MS, counter: 1 },
    assetPort: noAssets,
  });
}

afterEach(async () => {
  invalidateSqliteReducerStateCache();
  for (const gateway of gateways.splice(0)) await gateway.close();
  for (const directory of directories.splice(0)) await rm(directory, { recursive: true, force: true });
});

describe('library order authority repair', () => {
  it('keeps the cycle, reports the capture once, repairs, and publishes the next checkpoint', async () => {
    const world = createWorld();
    const a = await createDevice(world, 'a', { checkpoints: true });
    await createMaterial(a, PLACED, { placed: true });
    await createMaterial(a, MISSING_B, { placed: false });
    await createMaterial(a, MISSING_A, { placed: false });

    const first = await cycle(a);

    // Pull, apply and publish stand; only the checkpoint is missing.
    expect(first).toMatchObject({ publishedSegments: 1, checkpointCreated: false });
    expect(a.runtime.status).toMatchObject({
      lastOutcome: 'success',
      lastError: null,
      checkpointFailures: 1,
    });
    expect(a.runtime.status.lastCheckpointError).toBeInstanceOf(SyncSnapshotCaptureError);
    expect(a.runtime.status.lastCheckpointError?.cause).toBeInstanceOf(NormalizedOrderAuthorityMissingError);
    expect(a.reports).toHaveLength(1);
    expect(a.reports[0]!.error.cause).toMatchObject({ code: 'ORDER_AUTHORITY_MISSING', listKind: 'library-item' });
    expect(a.reports[0]!.repair).toEqual({ placed: 2 });
    expect(await a.db.select().from(SyncCheckpointTable)).toEqual([]);
    expect(await remoteKinds(world, a.generation)).toEqual(['segment']);

    // The repair placed both after the placed one, in id order, and the
    // local list follows the registers.
    const repaired = await registers(a);
    expect(repaired.map((row) => row.entityId)).toEqual([MISSING_A, MISSING_B, PLACED]);
    const placedKey = repaired.find((row) => row.entityId === PLACED)!.positionKey;
    const [keyA, keyB] = [MISSING_A, MISSING_B].map(
      (id) => repaired.find((row) => row.entityId === id)!.positionKey,
    );
    expect(placedKey < keyA! && keyA! < keyB!).toBe(true);
    expect(new Set(repaired.filter((row) => row.entityId !== PLACED).map((row) => row.changeSetId)).size).toBe(1);
    expect(await shelf(a)).toEqual([`0:${PLACED}`, `1:${MISSING_A}`, `2:${MISSING_B}`]);
    await expect(pendingRepair(a)).resolves.toEqual([]);

    const second = await cycle(a);

    // The repair went out as an ordinary change set, and the checkpoint
    // that follows it is captured and published.
    expect(second).toMatchObject({ publishedSegments: 1, checkpointCreated: true });
    expect(a.runtime.status).toMatchObject({
      lastOutcome: 'success',
      lastCheckpointError: null,
      checkpointFailures: 0,
    });
    expect(a.reports).toHaveLength(1);
    expect(await a.db.select({ state: SyncCheckpointTable.state }).from(SyncCheckpointTable)).toEqual([
      { state: 'published' },
    ]);
    expect(await remoteKinds(world, a.generation)).toEqual([
      'checkpoint',
      'segment',
      'segment',
      'snapshot-commit',
    ]);
  });

  it('converges when two devices repair the same library before either sees the other', async () => {
    const world = createWorld();
    const a = await createDevice(world, 'a', { checkpoints: true });
    const b = await createDevice(world, 'b', { checkpoints: true });
    await createMaterial(a, PLACED, { placed: true });
    await createMaterial(a, MISSING_B, { placed: false });
    await createMaterial(a, MISSING_A, { placed: false });

    // A publishes the materials, cannot capture, and repairs locally.
    await cycle(a);
    expect(a.reports.map((report) => report.repair)).toEqual([{ placed: 2 }]);
    // B receives the materials but not A's repair, and repairs the same way.
    await cycle(b);
    expect(b.runtime.status).toMatchObject({ lastOutcome: 'success', checkpointFailures: 1 });
    expect(b.reports.map((report) => report.repair)).toEqual([{ placed: 2 }]);
    // Same replicated state, same keys; only the writers differ.
    const keys = async (device: Device) =>
      (await registers(device)).map((row) => [row.entityId, row.positionKey, row.writerId]);
    expect(await keys(a)).toEqual([
      [MISSING_A, expect.any(String), 'writer-a'],
      [MISSING_B, expect.any(String), 'writer-a'],
      [PLACED, expect.any(String), 'writer-a'],
    ]);
    expect((await keys(b)).map(([entityId, positionKey]) => [entityId, positionKey])).toEqual(
      (await keys(a)).map(([entityId, positionKey]) => [entityId, positionKey]),
    );
    expect((await keys(b)).map(([, , writerId]) => writerId)).toEqual(['writer-b', 'writer-b', 'writer-a']);

    // Both repairs cross in flight.
    for (const device of [a, b, a, b]) await cycle(device);

    const converged = await registers(a);
    expect(await registers(b)).toEqual(converged);
    // B's repair is later under the total order, so it holds both registers.
    expect(converged.map((row) => row.writerId)).toEqual(['writer-b', 'writer-b', 'writer-a']);
    expect(await shelf(a)).toEqual([`0:${PLACED}`, `1:${MISSING_A}`, `2:${MISSING_B}`]);
    expect(await shelf(b)).toEqual(await shelf(a));
    for (const device of [a, b]) {
      await expect(pendingRepair(device)).resolves.toEqual([]);
      expect(device.reports).toHaveLength(1);
      expect(device.runtime.status).toMatchObject({ lastOutcome: 'success', checkpointFailures: 0 });
    }
    expect(
      (await a.db.select({ state: SyncCheckpointTable.state }).from(SyncCheckpointTable)).length,
    ).toBeGreaterThan(0);
    expect(
      (await b.db.select({ state: SyncCheckpointTable.state }).from(SyncCheckpointTable)).length,
    ).toBeGreaterThan(0);
  });

  it('converges when the devices repair from different histories', async () => {
    const world = createWorld();
    const a = await createDevice(world, 'a', { checkpoints: false });
    const b = await createDevice(world, 'b', { checkpoints: false });
    await createMaterial(a, PLACED, { placed: true });
    await createMaterial(a, MISSING_B, { placed: false });
    await cycle(a);
    await cycle(b);
    // A has one more unplaced material that B has not received.
    await createMaterial(a, MISSING_A, { placed: false });

    expect(await repair(b)).toBe(1);
    expect(await repair(a)).toBe(2);
    expect(await repair(a)).toBe(0);
    for (const device of [a, b, a, b]) await cycle(device);

    const converged = await registers(a);
    expect(await registers(b)).toEqual(converged);
    expect(converged.map((row) => row.entityId)).toEqual([MISSING_A, MISSING_B, PLACED]);
    expect(await shelf(b)).toEqual(await shelf(a));
    for (const device of [a, b]) {
      await expect(pendingRepair(device)).resolves.toEqual([]);
      await expect(capture(device)).resolves.toMatchObject({ packageBytes: expect.any(Uint8Array) });
    }
  });
});

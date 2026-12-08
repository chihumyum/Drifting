import { insertYjsMaterializationReceiptInTransaction } from '../../sqlite-repo/yjs-materialization-receipt-repo';
import { and, eq, inArray } from 'drizzle-orm';
import * as Y from 'yjs';
import { yDocToProsemirrorJSON } from 'y-prosemirror';
import type { DbTransaction } from '../../lib/db';

import {
  isEntityKind,
  isCommentTargetKind,
  isStructuralEntityKind,
} from '../../domain/entity-kinds';
import {
  normalizeRelationTypeDefinition,
  normalizeRelationTypeName,
  validateRelationAgainstType,
  type EntityRelationType,
} from '../../domain/entity-relation-type';
import {
  MAX_CELL_H,
  MAX_CELL_W,
  MIN_CELL_H,
  MIN_CELL_W,
} from '../../domain/plot-grid';
import { stringifyKv } from '../../domain/kv';
import { isValidMaterialProvenanceJson } from '../../domain/material-provenance';
import { normalizeLegacyUrlRecord } from '../../domain/library-item';
import {
  parseDocId,
  proseDocId,
  type DocKind,
  type ProseEntityType,
} from '../../lib/yjs-doc-id';
import {
  AgentMemoryTable,
  BookActTable,
  BookElementTable,
  BookNodeTable,
  CommentActionTable,
  CommentTable,
  DriftGroupTable,
  ElementCategoryTable,
  ElementPatchTable,
  EntityKvEntryTable,
  EntityRelationTable,
  EntityRelationTypeEndpointKindTable,
  EntityRelationTypeTable,
  LibraryItemTable,
  MaterialFolderTable,
  NodeContentTable,
  NodeStorylineLinkTable,
  PlotGridCellTable,
  PlotGridColumnTable,
  PlotGridDocumentTable,
  PlotGridRowTable,
  ProjectAssetTable,
  ProjectTable,
  StorylineTable,
  SyncBlobStateTable,
  SyncProviderBindingTable,
  SyncGenerationTable,
  TimelineMarkerTable,
  WritingDayTable,
} from '../../schema/drizzle';
import { createProjectAssetSqliteRepository } from '../../sqlite-repo/project-asset-repo';
import { createPlotGridRepository, plotGridDocumentId } from '../../sqlite-repo/plot-grid-repo';
import { createYjsRepository } from '../../sqlite-repo/yjs-repo';
import { deleteProjectDataInTransaction } from '../../sqlite-repo/project-deletion-repo';
import { assertFractionalPositionKey } from '../journal/order-authority';
import {
  NODE_PRIMARY_STORYLINE_FIELD,
  NODE_PRIMARY_STORYLINE_REGISTER_KIND,
  STORYLINE_MEMBERSHIP_SET_KIND,
} from '../journal/storyline-membership';
import {
  compareUtf8Bytewise,
  parseProjectAssetMutationV1,
  parseYjsUpdatePayload,
  validateProjectAssetBindSemantics,
  type CanonicalCborValue,
  type ProjectAssetBindPayloadV1,
  type ProjectAssetOwnerV1,
  type SyncMutationAction,
} from '../protocol';
import type {
  SemanticConflictDraft,
  ReducerEffect,
} from './types';
import type {
  SyncDomainMaterializationContext,
  SyncDomainMaterializationKernel,
} from './sqlite-materializer';
import { applyToStoredYjsDocument } from './yjs-validation-documents';

type CborRecord = Readonly<Record<string, CanonicalCborValue>>;
type FieldEffect = Extract<ReducerEffect, { type: 'field.set' }>;
type LifecycleEffect = Extract<ReducerEffect, { type: 'entity.lifecycle' }>;
type OrderEffect = Extract<ReducerEffect, { type: 'order.position' }>;
type ExternalEffect = Extract<ReducerEffect, { payload: CanonicalCborValue }>;
type AssetEffect = ExternalEffect & { readonly type: 'asset.bind' | 'asset.unbind' };

const EXTERNAL_ACTIONS = new Set<SyncMutationAction>([
  'yjs.update',
  'asset.bind',
  'asset.unbind',
  'sync-generation.purge',
]);

export const PRODUCTION_DOMAIN_KERNEL_COVERAGE = Object.freeze({
  entityKinds: Object.freeze([
    'project',
    'node',
    'node-content',
    'storyline',
    NODE_PRIMARY_STORYLINE_REGISTER_KIND,
    'element',
    'element-category',
    'element-patch',
    'library-item',
    'entity-relation',
    'entity-relation-type',
    'comment',
    'comment-action',
    'agent-memory',
    'book-act',
    'drift-group',
    'material-folder',
    'timeline-marker',
    'writing-day',
    'kv-entry',
    'plot-grid-row',
    'plot-grid-column',
    'plot-grid-cell',
  ]),
  setKinds: Object.freeze(['alias', 'membership']),
  orderKinds: Object.freeze([
    'storyline',
    'drift-group',
    'element-patch',
    'library-item',
    'kv-entry',
    'plot-grid-row',
    'plot-grid-column',
  ]),
  tupleKinds: Object.freeze(['node:graph.position', 'node-content:plot-grid-size']),
  externalActions: Object.freeze([...EXTERNAL_ACTIONS]),
  failClosedKinds: Object.freeze(['chapter']),
  failClosed: Object.freeze([
    'chapter target kind (chapters are node entities with an authored bookOrder field)',
    'retired node-storyline-link lifecycle/whole-array payloads',
    'unknown kind, field, tuple, set, order, payload, or future external action',
  ]),
});

const STRING = (value: CanonicalCborValue): boolean => typeof value === 'string';
const NON_EMPTY_STRING = (value: CanonicalCborValue): boolean =>
  typeof value === 'string' && value.trim().length > 0;
const NULLABLE_STRING = (value: CanonicalCborValue): boolean => value === null || STRING(value);
const BOOLEAN = (value: CanonicalCborValue): boolean => typeof value === 'boolean';
const FINITE_NUMBER = (value: CanonicalCborValue): boolean =>
  typeof value === 'number' && Number.isFinite(value);
const NULLABLE_FINITE_NUMBER = (value: CanonicalCborValue): boolean =>
  value === null || FINITE_NUMBER(value);
const NON_NEGATIVE_INTEGER = (value: CanonicalCborValue): boolean =>
  typeof value === 'number' && Number.isSafeInteger(value) && value >= 0;
/** A calendar date as the writer's own device saw it, YYYY-MM-DD. */
const DAY_KEY = (value: CanonicalCborValue): boolean =>
  typeof value === 'string' && /^\d{4}-(0[1-9]|1[0-2])-(0[1-9]|[12]\d|3[01])$/u.test(value);

function record(value: CanonicalCborValue): CborRecord | null {
  return value !== null && typeof value === 'object' && !Array.isArray(value) && !(value instanceof Uint8Array)
    ? value as CborRecord
    : null;
}

function stringArray(value: CanonicalCborValue): value is string[] {
  return Array.isArray(value) && value.every((entry) => typeof entry === 'string');
}

function validJson(value: CanonicalCborValue): boolean {
  if (typeof value !== 'string') return false;
  try {
    JSON.parse(value);
    return true;
  } catch {
    return false;
  }
}

function oneOf(...values: readonly string[]) {
  const allowed = new Set(values);
  return (value: CanonicalCborValue): boolean => typeof value === 'string' && allowed.has(value);
}

type FieldValidator = (value: CanonicalCborValue) => boolean;
const FIELD_POLICY: Readonly<Record<string, Readonly<Record<string, FieldValidator>>>> = {
  project: { name: NON_EMPTY_STRING, summary: STRING, deletedAt: NULLABLE_STRING },
  node: {
    title: NON_EMPTY_STRING,
    summary: STRING,
    bookOrder: NULLABLE_FINITE_NUMBER,
    narrativeOrder: NULLABLE_FINITE_NUMBER,
    writingStatus: oneOf('draft', 'finished', 'discarded', 'drifting', 'resting'),
    kind: oneOf('chapter', 'drift'),
    driftGroupId: NULLABLE_STRING,
    deletedAt: NULLABLE_STRING,
  },
  'node-content': {},
  [NODE_PRIMARY_STORYLINE_REGISTER_KIND]: {
    [NODE_PRIMARY_STORYLINE_FIELD]: NULLABLE_STRING,
  },
  storyline: {
    name: NON_EMPTY_STRING,
    color: NON_EMPTY_STRING,
    summary: STRING,
    nodeContentTemplateJson: validJson,
    deletedAt: NULLABLE_STRING,
  },
  element: {
    categoryId: NULLABLE_STRING,
    name: NON_EMPTY_STRING,
    summary: STRING,
    groupName: NULLABLE_STRING,
    portraitAssetId: NULLABLE_STRING,
    deletedAt: NULLABLE_STRING,
  },
  'element-category': {
    name: NON_EMPTY_STRING,
    elementTemplateJson: validJson,
    color: NON_EMPTY_STRING,
    layoutMode: oneOf('auto', 'pinned'),
    gridX: NULLABLE_FINITE_NUMBER,
    gridY: NULLABLE_FINITE_NUMBER,
    deletedAt: NULLABLE_STRING,
  },
  'element-patch': {
    sourceNodeId: NULLABLE_STRING,
    sourceBlockId: NULLABLE_STRING,
    sourceBlockText: NULLABLE_STRING,
    textAnchorJson: (value) => value === null || validJson(value),
    invalidatedAt: NULLABLE_STRING,
    title: NULLABLE_STRING,
    contentJson: validJson,
  },
  'library-item': {
    title: STRING,
    kind: oneOf('image', 'pdf', 'url', 'text'),
    assetId: NULLABLE_STRING,
    externalUrl: NULLABLE_STRING,
    bodyJson: (value) => value === null || validJson(value),
    notesJson: (value) => value === null || validJson(value),
    provenanceJson: (value) =>
      value === null || (typeof value === 'string' && isValidMaterialProvenanceJson(value)),
    // A folder id may outlive its folder after concurrent edits; the panel
    // shows such a material at the root, so existence is not an invariant.
    folderId: NULLABLE_STRING,
    taskTodos: BOOLEAN,
  },
  'entity-relation': {
    fromKind: (value) => isEntityKind(value),
    fromId: NON_EMPTY_STRING,
    toKind: (value) => isStructuralEntityKind(value),
    toId: NON_EMPTY_STRING,
    relationTypeId: NON_EMPTY_STRING,
  },
  'entity-relation-type': {
    name: NON_EMPTY_STRING,
    normalizedName: NON_EMPTY_STRING,
    description: STRING,
    orientation: oneOf('directed', 'symmetric'),
    systemKey: (value) => value === null || value === 'generic-association',
    locked: BOOLEAN,
    sourceRole: STRING,
    targetRole: STRING,
    sourceKinds: (value) => stringArray(value) && value.every(isEntityKind),
    targetKinds: (value) => stringArray(value) && value.every(isStructuralEntityKind),
  },
  comment: {
    kind: oneOf('note', 'todo'),
    // Image/PDF materials take region comments (docs/material-workbench.md).
    targetKind: (value) => value === null || isCommentTargetKind(value),
    targetId: NULLABLE_STRING,
    targetBlockId: NULLABLE_STRING,
    anchorJson: validJson,
    authorKind: oneOf('user', 'ai', 'copilot', 'external'),
    authorId: NULLABLE_STRING,
    authorName: NULLABLE_STRING,
    bodyJson: validJson,
    status: oneOf('open', 'resolved', 'converted'),
    priority: NULLABLE_STRING,
    source: oneOf('manual', 'copilot', 'api'),
    metadataJson: (value) => value === null || validJson(value),
    targetBlockIdsJson: validJson,
    resolvedAt: NULLABLE_STRING,
  },
  'comment-action': {
    commentId: NON_EMPTY_STRING,
    kind: NON_EMPTY_STRING,
    label: NULLABLE_STRING,
    payloadJson: validJson,
    status: oneOf('pending', 'applied', 'failed'),
    resultJson: (value) => value === null || validJson(value),
    createdByKind: NON_EMPTY_STRING,
    createdById: NULLABLE_STRING,
    appliedAt: NULLABLE_STRING,
  },
  'agent-memory': {
    kind: oneOf('preference', 'veto', 'directive'),
    body: STRING,
    targetKind: NULLABLE_STRING,
    targetId: NULLABLE_STRING,
    targetBlockId: NULLABLE_STRING,
    source: oneOf('author', 'agent'),
    originRef: NULLABLE_STRING,
    status: oneOf('pending', 'active', 'dismissed'),
    supersedesId: NULLABLE_STRING,
    deletedAt: NULLABLE_STRING,
  },
  'book-act': {
    name: NON_EMPTY_STRING,
    color: NULLABLE_STRING,
    startOrder: NULLABLE_FINITE_NUMBER,
    driftNodeId: NULLABLE_STRING,
  },
  'drift-group': { name: NON_EMPTY_STRING, parentGroupId: NULLABLE_STRING, color: NULLABLE_STRING },
  'material-folder': { name: NON_EMPTY_STRING, parentFolderId: NULLABLE_STRING },
  'timeline-marker': { narrativeOrder: FINITE_NUMBER, label: STRING, driftNodeId: NULLABLE_STRING },
  // Only the words change; the day and the device are a row's identity.
  'writing-day': { words: NON_NEGATIVE_INTEGER },
  'kv-entry': {
    ownerKind: oneOf('project', 'storyline', 'element-category', 'element'),
    ownerId: NON_EMPTY_STRING,
    namespace: oneOf('facts', 'storyline-template', 'element-template'),
    key: STRING,
    value: STRING,
  },
  'plot-grid-row': { documentId: NON_EMPTY_STRING, label: STRING },
  'plot-grid-column': { documentId: NON_EMPTY_STRING, label: STRING },
  'plot-grid-cell': {
    documentId: NON_EMPTY_STRING,
    rowId: NON_EMPTY_STRING,
    columnId: NON_EMPTY_STRING,
    value: STRING,
  },
};

const SEED_ONLY_POLICY: Readonly<Record<string, Readonly<Record<string, FieldValidator>>>> = {
  node: {
    positionX: FINITE_NUMBER,
    positionY: FINITE_NUMBER,
    // Canonical prose metrics are local projections. They may still appear in
    // a local create seed while the journal migration is being completed, but
    // the remote materializer never writes them.
    wordCount: FINITE_NUMBER,
    wordCountBasisKind: NULLABLE_STRING,
    wordCountBasisHash: NULLABLE_STRING,
    wordCountBasisRevision: NULLABLE_FINITE_NUMBER,
    wordCountBasisServerSeq: NULLABLE_FINITE_NUMBER,
  },
  'element-patch': { elementId: NON_EMPTY_STRING },
  'writing-day': { day: DAY_KEY, deviceKey: NON_EMPTY_STRING },
};

function conflict(
  effect: ReducerEffect,
  code: string,
  message: string,
  details: CanonicalCborValue = {},
): SemanticConflictDraft {
  return {
    code,
    scope: JSON.stringify([code, effect.target.kind, effect.target.id, effect.target.incarnation]),
    message,
    target: {
      kind: effect.target.kind,
      id: effect.target.id,
      incarnation: effect.target.incarnation,
    },
    details,
    blockedEffectIds: [effect.effectId],
  };
}

const effectsByEntity = new WeakMap<readonly ReducerEffect[], ReadonlyMap<string, ReadonlyMap<string, readonly ReducerEffect[]>>>();
type SetMemberEffect = Extract<ReducerEffect, { type: 'set.member' }>;
const setMembersByKey = new WeakMap<readonly ReducerEffect[], ReadonlyMap<string, SetMemberEffect>>();

/** The first set.member effect for a set and member, like a scan of `effects` in order. */
function setMemberEffect(effects: readonly ReducerEffect[], setKind: string, setId: string, memberId: string): SetMemberEffect | undefined {
  let index = setMembersByKey.get(effects);
  if (!index) {
    const members = new Map<string, SetMemberEffect>();
    for (const effect of effects) {
      if (effect.type !== 'set.member') continue;
      const key = JSON.stringify([effect.target.kind, effect.target.id, effect.memberId]);
      if (!members.has(key)) members.set(key, effect);
    }
    index = members;
    setMembersByKey.set(effects, index);
  }
  return index.get(JSON.stringify([setKind, setId, memberId]));
}

/**
 * Validation looks up an entity for nearly every effect in the full
 * projection. Index each projection once so a write stays linear in its size.
 */
function effectsForEntity(effects: readonly ReducerEffect[], kind: string, id: string): readonly ReducerEffect[] {
  let index = effectsByEntity.get(effects);
  if (!index) {
    const kinds = new Map<string, Map<string, ReducerEffect[]>>();
    for (const effect of effects) {
      let ids = kinds.get(effect.target.kind);
      if (!ids) kinds.set(effect.target.kind, (ids = new Map()));
      const bucket = ids.get(effect.target.id);
      if (bucket) bucket.push(effect);
      else ids.set(effect.target.id, [effect]);
    }
    index = kinds;
    effectsByEntity.set(effects, index);
  }
  return index.get(kind)?.get(id) ?? [];
}

function entityConflict(
  effects: readonly ReducerEffect[],
  effect: ReducerEffect,
  code: string,
  message: string,
  details: CanonicalCborValue = {},
): SemanticConflictDraft {
  return {
    ...conflict(effect, code, message, details),
    blockedEffectIds: effectsForEntity(effects, effect.target.kind, effect.target.id)
      .map(({ effectId }) => effectId),
  };
}

function candidateRecord(effects: readonly ReducerEffect[], kind: string, id: string): CborRecord | null {
  const entityEffects = effectsForEntity(effects, kind, id);
  const lifecycle = entityEffects.find((effect): effect is LifecycleEffect =>
    effect.type === 'entity.lifecycle' && effect.status === 'live' && effect.seed !== null,
  );
  if (!lifecycle?.seed) return null;
  const result: Record<string, CanonicalCborValue> = { ...lifecycle.seed };
  for (const effect of entityEffects) {
    if (effect.type === 'field.set' && effect.materialize) result[effect.field] = effect.value;
  }
  return result;
}

function requiredSeedFields(kind: string): readonly string[] {
  switch (kind) {
    case 'project': return ['name'];
    case 'node': return ['title', 'kind'];
    case 'storyline': return ['name', 'color'];
    case 'element': return ['name'];
    case 'element-category': return ['name', 'color'];
    case 'element-patch': return ['elementId'];
    case 'library-item': return ['title', 'kind'];
    case 'entity-relation': return ['fromKind', 'fromId', 'toKind', 'toId', 'relationTypeId'];
    case 'entity-relation-type': return ['name', 'orientation', 'sourceKinds', 'targetKinds'];
    case 'comment': return ['kind', 'bodyJson'];
    case 'comment-action': return ['commentId', 'kind'];
    case 'agent-memory': return ['kind', 'body'];
    case 'book-act': return ['name'];
    case 'drift-group': return ['name'];
    case 'material-folder': return ['name'];
    case 'timeline-marker': return ['narrativeOrder'];
    case 'writing-day': return ['day', 'deviceKey', 'words'];
    case 'kv-entry': return ['ownerKind', 'ownerId', 'namespace', 'key', 'value'];
    case 'plot-grid-row':
    case 'plot-grid-column': return ['documentId'];
    case 'plot-grid-cell': return ['documentId', 'rowId', 'columnId'];
    case 'node-content': return [];
    default: return ['__unsupported__'];
  }
}

function lifecycleProseEntityType(kind: string): ProseEntityType | null {
  switch (kind) {
    case 'node': return 'node';
    case 'element': return 'element';
    case 'storyline': return 'storyline';
    case 'element-category': return 'category';
    default: return null;
  }
}

function proseOwnerKind(kind: DocKind): string {
  switch (kind) {
    case 'node-content': return 'node';
    case 'element': return 'element';
    case 'storyline': return 'storyline';
    case 'category': return 'element-category';
    case 'library-item': return 'library-item';
  }
}

/**
 * Field, tuple, order, set and lifecycle checks read nothing but their own
 * effect, and the reducer reuses the effect of every unchanged register
 * (reducer.ts `projectedEffect`). Each is therefore checked once rather than
 * on every keystroke, which re-parsed every JSON body in the project.
 */
const ownEffectIssues = new WeakMap<ReducerEffect, readonly SemanticConflictDraft[]>();

function ownIssues(effect: ReducerEffect, check: () => readonly SemanticConflictDraft[]): readonly SemanticConflictDraft[] {
  let issues = ownEffectIssues.get(effect);
  if (!issues) {
    issues = check();
    ownEffectIssues.set(effect, issues);
  }
  return issues;
}

function single(issue: SemanticConflictDraft | null): readonly SemanticConflictDraft[] {
  return issue ? [issue] : [];
}

function validateFieldEffect(effect: FieldEffect): SemanticConflictDraft | null {
  const policy = FIELD_POLICY[effect.target.kind]?.[effect.field];
  if (!policy) {
    return conflict(
      effect,
      'domain.unsupported-field',
      `Sync v1 does not classify ${effect.target.kind}.${effect.field} as a materializable authored field`,
      { field: effect.field },
    );
  }
  if (!policy(effect.value)) {
    return conflict(
      effect,
      'domain.invalid-field-value',
      `Invalid value for ${effect.target.kind}.${effect.field}`,
      { field: effect.field },
    );
  }
  return null;
}

function validateLifecycleEffect(effect: LifecycleEffect): readonly SemanticConflictDraft[] {
  if (effect.target.kind === 'chapter') {
    return [conflict(effect, 'domain.unsupported-kind', 'chapter is not a sync target; chapters are node entities')];
  }
  if (effect.target.kind === NODE_PRIMARY_STORYLINE_REGISTER_KIND) {
    return [conflict(effect, 'membership.register-has-no-lifecycle', 'Primary storyline authority is a field register, not an entity lifecycle')];
  }
  if (!Object.prototype.hasOwnProperty.call(FIELD_POLICY, effect.target.kind)) {
    return [conflict(effect, 'domain.unsupported-kind', `No production materializer exists for ${effect.target.kind}`)];
  }
  if (effect.status === 'unresolved') {
    return [conflict(effect, 'domain.unresolved-lifecycle', 'Unresolved lifecycle cannot materialize')];
  }
  if (effect.status !== 'live' || !effect.seed) return [];
  const issues: SemanticConflictDraft[] = [];
  for (const field of requiredSeedFields(effect.target.kind)) {
    if (field === '__unsupported__' || !Object.prototype.hasOwnProperty.call(effect.seed, field)) {
      issues.push(conflict(
        effect,
        'domain.incomplete-seed',
        `${effect.target.kind} seed is missing ${field}`,
        { field },
      ));
    }
  }
  for (const [field, value] of Object.entries(effect.seed)) {
    if (['id', 'projectId', 'createdAt', 'updatedAt'].includes(field)) continue;
    const validator = FIELD_POLICY[effect.target.kind]?.[field] ?? SEED_ONLY_POLICY[effect.target.kind]?.[field];
    if (!validator) {
      issues.push(conflict(
        effect,
        'domain.unsupported-seed-field',
        `Sync v1 does not classify ${effect.target.kind}.${field}`,
        { field },
      ));
    } else if (validator && !validator(value)) {
      issues.push(conflict(
        effect,
        'domain.invalid-seed-value',
        `Invalid seed value for ${effect.target.kind}.${field}`,
        { field },
      ));
    }
  }
  return issues;
}

function validateTupleEffect(effect: Extract<ReducerEffect, { type: 'tuple.set' }>): SemanticConflictDraft | null {
  const value = record(effect.value);
  if (effect.target.kind === 'node' && effect.tuple === 'graph.position') {
    if (value && FINITE_NUMBER(value.x) && FINITE_NUMBER(value.y) && Object.keys(value).length === 2) return null;
  } else if (effect.target.kind === 'node-content' && effect.tuple === 'plot-grid-size') {
    if (
      value &&
      FINITE_NUMBER(value.cellW) &&
      FINITE_NUMBER(value.cellH) &&
      (value.cellW as number) >= MIN_CELL_W &&
      (value.cellW as number) <= MAX_CELL_W &&
      (value.cellH as number) >= MIN_CELL_H &&
      (value.cellH as number) <= MAX_CELL_H &&
      Object.keys(value).length === 2
    ) return null;
  }
  return conflict(effect, 'domain.unsupported-or-invalid-tuple', `Invalid tuple ${effect.target.kind}.${effect.tuple}`);
}

function validateOrderEffect(effect: OrderEffect): SemanticConflictDraft | null {
  if (!PRODUCTION_DOMAIN_KERNEL_COVERAGE.orderKinds.includes(effect.target.kind as never)) {
    return conflict(effect, 'domain.unsupported-order', `No production order projection exists for ${effect.target.kind}`);
  }
  try {
    assertFractionalPositionKey(effect.positionKey);
  } catch (error) {
    return conflict(effect, 'domain.invalid-order-key', error instanceof Error ? error.message : String(error));
  }
  return null;
}

function validateSetEffect(effect: Extract<ReducerEffect, { type: 'set.member' }>): SemanticConflictDraft | null {
  if (effect.target.kind === 'alias') {
    return typeof effect.value === 'string' || (!effect.present && effect.value === null)
      ? null
      : conflict(effect, 'alias.invalid-value', 'Alias OR-set values must be strings');
  }
  if (effect.target.kind === STORYLINE_MEMBERSHIP_SET_KIND) {
    return effect.value === null
      ? null
      : conflict(effect, 'membership.invalid-value', 'Storyline membership OR-set values must be null');
  }
  return conflict(effect, 'domain.unsupported-set', `No production set projection exists for ${effect.target.kind}`);
}

function liveLifecycleCandidate(
  effects: readonly ReducerEffect[],
  kind: string,
  id: string,
): CborRecord | null | undefined {
  const lifecycle = effectsForEntity(effects, kind, id).find((effect): effect is LifecycleEffect =>
    effect.type === 'entity.lifecycle',
  );
  if (!lifecycle) return undefined;
  if (lifecycle.status !== 'live') return null;
  return candidateRecord(effects, kind, id);
}

async function validateLiveChapterAndStoryline(
  context: SyncDomainMaterializationContext,
  effect: ReducerEffect,
  nodeId: string,
  storylineId: string,
): Promise<readonly SemanticConflictDraft[]> {
  const issues: SemanticConflictDraft[] = [];
  const localNode = liveLifecycleCandidate(context.effects, 'node', nodeId);
  const storedNodes = localNode === undefined
    ? await context.tx
        .select({ kind: BookNodeTable.kind, deletedAt: BookNodeTable.deletedAt })
        .from(BookNodeTable)
        .where(and(eq(BookNodeTable.id, nodeId), eq(BookNodeTable.projectId, context.changeSet.projectId)))
        .limit(1)
    : [];
  const nodeKind = localNode?.kind ?? storedNodes[0]?.kind;
  const nodeLive = localNode !== null && (
    localNode !== undefined || (storedNodes[0] !== undefined && storedNodes[0].deletedAt === null)
  );
  if (!nodeLive || nodeKind !== 'chapter') {
    issues.push(conflict(
      effect,
      'membership.invalid-node',
      'Storyline membership requires a live chapter in the same project',
      { nodeId },
    ));
  }

  const localStoryline = liveLifecycleCandidate(context.effects, 'storyline', storylineId);
  const storedStorylines = localStoryline === undefined
    ? await context.tx
        .select({ id: StorylineTable.id, deletedAt: StorylineTable.deletedAt })
        .from(StorylineTable)
        .where(and(eq(StorylineTable.id, storylineId), eq(StorylineTable.projectId, context.changeSet.projectId)))
        .limit(1)
    : [];
  const storylineLive = localStoryline !== null && (
    localStoryline !== undefined ||
    (storedStorylines[0] !== undefined && storedStorylines[0].deletedAt === null)
  );
  if (!storylineLive) {
    issues.push(conflict(
      effect,
      'membership.invalid-storyline',
      'Storyline membership requires a live storyline in the same project',
      { storylineId },
    ));
  }
  return issues;
}

async function validateStorylineMembershipInvariant(
  context: SyncDomainMaterializationContext,
  effect: Extract<ReducerEffect, { type: 'set.member' }>,
): Promise<readonly SemanticConflictDraft[]> {
  if (effect.target.kind !== STORYLINE_MEMBERSHIP_SET_KIND || !effect.present) return [];
  return validateLiveChapterAndStoryline(
    context,
    effect,
    effect.memberId,
    effect.target.id,
  );
}

function isPrimaryStorylineAssignment(effect: FieldEffect): boolean {
  return effect.target.kind === NODE_PRIMARY_STORYLINE_REGISTER_KIND
    && effect.field === NODE_PRIMARY_STORYLINE_FIELD
    && effect.value !== null;
}

async function validatePrimaryStorylineInvariant(
  context: SyncDomainMaterializationContext,
  effect: FieldEffect,
): Promise<readonly SemanticConflictDraft[]> {
  if (!isPrimaryStorylineAssignment(effect)) return [];
  const storylineId = effect.value as string;
  const issues = [...await validateLiveChapterAndStoryline(
    context,
    effect,
    effect.target.id,
    storylineId,
  )];
  const canonicalMembership = setMemberEffect(context.effects, STORYLINE_MEMBERSHIP_SET_KIND, storylineId, effect.target.id);
  const storedMembership = canonicalMembership
    ? canonicalMembership.present
    : (await context.tx
        .select({ nodeId: NodeStorylineLinkTable.nodeId })
        .from(NodeStorylineLinkTable)
        .where(
          and(
            eq(NodeStorylineLinkTable.nodeId, effect.target.id),
            eq(NodeStorylineLinkTable.storylineId, storylineId),
          ),
        )
        .limit(1))[0] !== undefined;
  if (!storedMembership) {
    issues.push(conflict(
      effect,
      'membership.primary-not-member',
      'Primary storyline must reference a currently present OR-set membership',
      { storylineId },
    ));
  }
  return issues;
}

function parseYjsPayload(effect: Extract<ReducerEffect, { type: 'yjs.update' }>): Uint8Array | null {
  try {
    return parseYjsUpdatePayload(effect.payload).update;
  } catch {
    return null;
  }
}

/** The stored rows every asset bind in the projection is checked against. */
interface AssetBindFacts {
  readonly blobStates: ReadonlyMap<string, string>;
  readonly assets: ReadonlyMap<string, typeof ProjectAssetTable.$inferSelect>;
  readonly portraitOwners: ReadonlyMap<string, { id: string; portraitAssetId: string | null }>;
  readonly libraryOwners: ReadonlyMap<string, { id: string; kind: string; assetId: string | null }>;
  /** Asset id → ids of every element or library item stored as its owner. */
  readonly storedOwners: ReadonlyMap<string, readonly string[]>;
}

async function selectByIdChunks<T>(ids: ReadonlySet<string>, read: (chunk: string[]) => Promise<T[]>): Promise<T[]> {
  const all = [...ids];
  const rows: T[] = [];
  for (let offset = 0; offset < all.length; offset += 500) {
    rows.push(...await read(all.slice(offset, offset + 500)));
  }
  return rows;
}

/**
 * Validation covers the whole projection on every apply, so a blocked bind
 * lands once it becomes admissible. Its stored rows are read in a few batched
 * queries rather than five per bind, which every keystroke would otherwise
 * pay for each image and PDF in the project.
 */
async function loadAssetBindFacts(context: SyncDomainMaterializationContext): Promise<AssetBindFacts> {
  const blobIds = new Set<string>();
  const assetIds = new Set<string>();
  const portraitOwnerIds = new Set<string>();
  const libraryOwnerIds = new Set<string>();
  for (const effect of context.effects) {
    if (effect.type !== 'asset.bind' || !effect.materialize) continue;
    const parsed = parseProjectAssetMutationV1({ action: effect.type, target: effect.target, payload: effect.payload });
    if (!parsed.ok || parsed.value.action !== 'asset.bind') continue;
    const { blobId, owner } = parsed.value.payload;
    blobIds.add(blobId);
    assetIds.add(effect.target.id);
    (owner.kind === 'element-portrait' ? portraitOwnerIds : libraryOwnerIds).add(owner.id);
  }
  const { tx, changeSet } = context;
  const [blobs, assets, portraitOwners, libraryOwners, portraitHolders, libraryHolders] = await Promise.all([
    selectByIdChunks(blobIds, (chunk) => tx.select({ blobId: SyncBlobStateTable.blobId, localState: SyncBlobStateTable.localState }).from(SyncBlobStateTable).where(and(eq(SyncBlobStateTable.syncGenerationId, changeSet.syncGenerationId), inArray(SyncBlobStateTable.blobId, chunk)))),
    selectByIdChunks(assetIds, (chunk) => tx.select().from(ProjectAssetTable).where(inArray(ProjectAssetTable.id, chunk))),
    selectByIdChunks(portraitOwnerIds, (chunk) => tx.select({ id: BookElementTable.id, portraitAssetId: BookElementTable.portraitAssetId }).from(BookElementTable).where(and(inArray(BookElementTable.id, chunk), eq(BookElementTable.projectId, changeSet.projectId)))),
    selectByIdChunks(libraryOwnerIds, (chunk) => tx.select({ id: LibraryItemTable.id, kind: LibraryItemTable.kind, assetId: LibraryItemTable.assetId }).from(LibraryItemTable).where(and(inArray(LibraryItemTable.id, chunk), eq(LibraryItemTable.projectId, changeSet.projectId)))),
    selectByIdChunks(assetIds, (chunk) => tx.select({ id: BookElementTable.id, assetId: BookElementTable.portraitAssetId }).from(BookElementTable).where(inArray(BookElementTable.portraitAssetId, chunk))),
    selectByIdChunks(assetIds, (chunk) => tx.select({ id: LibraryItemTable.id, assetId: LibraryItemTable.assetId }).from(LibraryItemTable).where(inArray(LibraryItemTable.assetId, chunk))),
  ]);
  const storedOwners = new Map<string, string[]>();
  for (const { id, assetId } of [...portraitHolders, ...libraryHolders]) {
    if (assetId === null) continue;
    const owners = storedOwners.get(assetId) ?? [];
    owners.push(id);
    storedOwners.set(assetId, owners);
  }
  return {
    blobStates: new Map(blobs.map(({ blobId, localState }) => [blobId, localState])),
    assets: new Map(assets.map((row) => [row.id, row])),
    portraitOwners: new Map(portraitOwners.map((row) => [row.id, row])),
    libraryOwners: new Map(libraryOwners.map((row) => [row.id, row])),
    storedOwners,
  };
}

async function validateExternalEffect(
  context: SyncDomainMaterializationContext,
  effect: Extract<ReducerEffect, { type: 'yjs.update' | 'asset.bind' | 'asset.unbind' | 'sync-generation.purge' }>,
  assetFacts: AssetBindFacts,
): Promise<readonly SemanticConflictDraft[]> {
  if (effect.type === 'yjs.update') {
    const update = parseYjsPayload(effect);
    const parsedDoc = parseDocId(effect.target.id);
    if (!update || !parsedDoc || effect.target.kind !== 'prose-document') {
      return [conflict(effect, 'yjs.invalid-update', 'Yjs update requires a canonical prose doc id and non-empty byte update')];
    }
    try {
      const ownerKind = proseOwnerKind(parsedDoc.kind);
      let ownerExists = Boolean(
        candidateRecord(context.effects, ownerKind, parsedDoc.entityId),
      );
      if (parsedDoc.kind === 'node-content') {
        ownerExists ||= (await context.tx.select({ id: BookNodeTable.id }).from(BookNodeTable).where(and(eq(BookNodeTable.id, parsedDoc.entityId), eq(BookNodeTable.projectId, context.changeSet.projectId))).limit(1)).length === 1;
      } else if (parsedDoc.kind === 'element') {
        ownerExists ||= (await context.tx.select({ id: BookElementTable.id }).from(BookElementTable).where(and(eq(BookElementTable.id, parsedDoc.entityId), eq(BookElementTable.projectId, context.changeSet.projectId))).limit(1)).length === 1;
      } else if (parsedDoc.kind === 'storyline') {
        ownerExists ||= (await context.tx.select({ id: StorylineTable.id }).from(StorylineTable).where(and(eq(StorylineTable.id, parsedDoc.entityId), eq(StorylineTable.projectId, context.changeSet.projectId))).limit(1)).length === 1;
      } else if (parsedDoc.kind === 'library-item') {
        // Only a note owns a document; images and PDFs keep their bytes.
        ownerExists ||= (await context.tx.select({ id: LibraryItemTable.id }).from(LibraryItemTable).where(and(eq(LibraryItemTable.id, parsedDoc.entityId), eq(LibraryItemTable.projectId, context.changeSet.projectId), eq(LibraryItemTable.kind, 'text'))).limit(1)).length === 1;
      } else {
        ownerExists ||= (await context.tx.select({ id: ElementCategoryTable.id }).from(ElementCategoryTable).where(and(eq(ElementCategoryTable.id, parsedDoc.entityId), eq(ElementCategoryTable.projectId, context.changeSet.projectId))).limit(1)).length === 1;
      }
      if (!ownerExists) {
        return [conflict(effect, 'yjs.missing-owner', 'Yjs document owner does not exist in this project')];
      }
      await applyToStoredYjsDocument(context.tx, effect.target.id, update);
      return [];
    } catch (error) {
      return [conflict(effect, 'yjs.invalid-update', error instanceof Error ? error.message : String(error))];
    }
  }
  if (effect.type === 'asset.bind' || effect.type === 'asset.unbind') {
    const parsed = parseProjectAssetMutationV1({
      action: effect.type,
      target: effect.target,
      payload: effect.payload,
    });
    if (!parsed.ok || parsed.value.action !== effect.type) {
      return [conflict(effect, 'asset.invalid-payload', 'Asset mutation payload does not match the protocol schema')];
    }
    if (parsed.value.action === 'asset.bind') {
      const semantic = validateProjectAssetBindSemantics(parsed.value.payload);
      if (semantic.length > 0) {
        return [conflict(effect, 'asset.invalid-metadata', semantic.map(({ message }) => message).join('; '))];
      }
      if (assetFacts.blobStates.get(parsed.value.payload.blobId) !== 'verified') {
        return [conflict(effect, 'asset.blob-not-verified', 'Asset owner cannot materialize before its blob is locally verified')];
      }
      const payload = parsed.value.payload;
      const sourceSha256 = payload.sourceSha256.slice('sha256:'.length);
      const existing = assetFacts.assets.get(effect.target.id);
      if (existing && (
        existing.projectId !== context.changeSet.projectId ||
        existing.kind !== payload.kind ||
        existing.sourceMime !== payload.sourceMime ||
        existing.sourceSizeBytes !== payload.sourceSizeBytes ||
        existing.sourceSha256 !== sourceSha256 ||
        existing.width !== payload.width ||
        existing.height !== payload.height
      )) {
        return [conflict(effect, 'asset.immutable-metadata-mismatch', 'Asset identity already has different immutable metadata')];
      }
      if (payload.owner.kind === 'element-portrait') {
        const owner = assetFacts.portraitOwners.get(payload.owner.id);
        if (payload.kind !== 'image' || !owner || (owner.portraitAssetId !== null && owner.portraitAssetId !== effect.target.id)) {
          return [conflict(effect, 'asset.invalid-owner', 'Portrait assets require an existing unbound element and image metadata')];
        }
      } else {
        const owner = assetFacts.libraryOwners.get(payload.owner.id);
        // A material imported on another device arrives with its bind in
        // the same change set, before it has a row here; its seed has the kind.
        const ownerKind = owner?.kind ?? candidateRecord(context.effects, 'library-item', payload.owner.id)?.kind;
        const boundElsewhere = owner !== undefined && owner.assetId !== null && owner.assetId !== effect.target.id;
        if (ownerKind !== payload.kind || boundElsewhere) {
          return [conflict(effect, 'asset.invalid-owner', 'Asset kind must match an existing or newly created unbound library item')];
        }
      }
      if ((assetFacts.storedOwners.get(effect.target.id) ?? []).some((id) => id !== payload.owner.id)) {
        return [conflict(effect, 'asset.multiple-owners', 'An asset can have exactly one owner')];
      }
    }
    return [];
  }
  if (
    effect.target.kind !== 'sync-generation' ||
    effect.target.id !== context.changeSet.syncGenerationId ||
    record(effect.payload) === null ||
    Object.keys(record(effect.payload)!).length !== 0
  ) {
    return [conflict(effect, 'generation.invalid-purge', 'sync-generation.purge must target the current SyncGeneration with an empty payload')];
  }
  return [];
}

function winningIso(effect: ReducerEffect): string {
  const wallMs = 'order' in effect && effect.order ? effect.order.hlc.wallMs : Date.now();
  const date = new Date(wallMs);
  return Number.isNaN(date.valueOf()) ? new Date(0).toISOString() : date.toISOString();
}

function baseSeed(context: SyncDomainMaterializationContext, effect: LifecycleEffect): Record<string, unknown> {
  return {
    ...(effect.seed ?? {}),
    id: effect.target.id,
    projectId: context.changeSet.projectId,
    createdAt: winningIso(effect),
    updatedAt: winningIso(effect),
  };
}

/**
 * Nullable references whose foreign key is `ON DELETE SET NULL`. Purging the
 * target clears the rows already present, but a lifecycle seed keeps the
 * reference it was created with and a register may name a target purged here
 * since. Both land as null, as the purge left the other rows: an element
 * created in a category that was later purged is re-materialized from its
 * seed on every remote edit, and would otherwise fail the foreign key and
 * stop the project's sync.
 */
const SET_NULL_REFERENCES: Readonly<Record<string, Readonly<Record<string, 'element-category' | 'node'>>>> = {
  element: { categoryId: 'element-category' },
  'element-patch': { sourceNodeId: 'node' },
  // An act's or timeline marker's drift binding is validated instead: a
  // missing drift node holds it as a conflict before it reaches SQLite.
};

/** Lifecycle kinds a set-null reference may name, upserted before the rest. */
const REFERENCED_LIFECYCLE_KINDS = new Set(['element-category', 'node']);

/**
 * Required references whose foreign key is `ON DELETE CASCADE`, by the kind
 * of the child. Deleting the parent takes the child rows with it on the
 * device that deletes it, but a child's lifecycle stays live unless the same
 * change-set ends it too: builds before 2026-12-08 purged a comment without
 * its actions and an element without its patches, and another device can
 * add a child concurrently with the purge. Such a child does not land while
 * its parent row is absent, as the device that deleted the parent has no such
 * row either. Inserting it failed the foreign key, and a fresh device, or any
 * device after a restart, re-materializes every live lifecycle on its next
 * apply: that stopped the project's sync there.
 */
const CASCADE_PARENTS: Readonly<Record<string, { readonly field: string; readonly parent: 'comment' | 'element' }>> = {
  'comment-action': { field: 'commentId', parent: 'comment' },
  'element-patch': { field: 'elementId', parent: 'element' },
  // Plot grid rows, columns and cells check their document, row and column in
  // plotGridParentsExist. Node content, a plot grid's document, prose and
  // storyline memberships materialize only while the node (and storyline)
  // they belong to is live. A relation whose type is gone is held as a
  // conflict by validation.
};

/** Lifecycle kinds a cascade child names, upserted after set-null targets (an element names its category). */
const CASCADE_PARENT_KINDS = new Set<string>(Object.values(CASCADE_PARENTS).map(({ parent }) => parent));

/** The parent a live cascade child's seed names, or null for any other effect. */
function cascadeParentId(effect: ReducerEffect): string | null {
  if (effect.type !== 'entity.lifecycle' || effect.status !== 'live' || !effect.seed) return null;
  const reference = CASCADE_PARENTS[effect.target.kind];
  const parentId = reference ? effect.seed[reference.field] : undefined;
  return typeof parentId === 'string' ? parentId : null;
}

async function cascadeParentExists(context: SyncDomainMaterializationContext, effect: LifecycleEffect): Promise<boolean> {
  const parentId = cascadeParentId(effect);
  if (parentId === null) return true;
  const projectId = context.changeSet.projectId;
  const rows = CASCADE_PARENTS[effect.target.kind]!.parent === 'comment'
    ? await context.tx.select({ id: CommentTable.id }).from(CommentTable)
      .where(and(eq(CommentTable.id, parentId), eq(CommentTable.projectId, projectId))).limit(1)
    : await context.tx.select({ id: BookElementTable.id }).from(BookElementTable)
      .where(and(eq(BookElementTable.id, parentId), eq(BookElementTable.projectId, projectId))).limit(1);
  return rows.length === 1;
}

/** Order in which live lifecycles are upserted: what a row names lands before it. */
function lifecycleLandingRank(kind: string): number {
  if (REFERENCED_LIFECYCLE_KINDS.has(kind)) return 0;
  return CASCADE_PARENT_KINDS.has(kind) ? 1 : 2;
}

async function landedReference(
  context: SyncDomainMaterializationContext,
  kind: string,
  field: string,
  value: unknown,
): Promise<unknown> {
  const target = SET_NULL_REFERENCES[kind]?.[field];
  if (!target || typeof value !== 'string') return value;
  const projectId = context.changeSet.projectId;
  const rows = target === 'node'
    ? await context.tx.select({ id: BookNodeTable.id }).from(BookNodeTable)
      .where(and(eq(BookNodeTable.id, value), eq(BookNodeTable.projectId, projectId))).limit(1)
    : await context.tx.select({ id: ElementCategoryTable.id }).from(ElementCategoryTable)
      .where(and(eq(ElementCategoryTable.id, value), eq(ElementCategoryTable.projectId, projectId))).limit(1);
  return rows.length === 1 ? value : null;
}

async function upsertLifecycleLive(
  context: SyncDomainMaterializationContext,
  effect: LifecycleEffect,
): Promise<void> {
  if (!(await cascadeParentExists(context, effect))) return;
  const seed = baseSeed(context, effect);
  for (const field of Object.keys(SET_NULL_REFERENCES[effect.target.kind] ?? {})) {
    seed[field] = await landedReference(context, effect.target.kind, field, seed[field]);
  }
  switch (effect.target.kind) {
    case 'project':
      await context.tx.insert(ProjectTable).values({
        id: effect.target.id,
        name: seed.name as string,
        summary: (seed.summary as string | undefined) ?? '',
        userId: 'local-sync',
        createdAt: seed.createdAt as string,
        updatedAt: seed.updatedAt as string,
      }).onConflictDoUpdate({ target: ProjectTable.id, set: { name: seed.name as string, summary: (seed.summary as string | undefined) ?? '', updatedAt: seed.updatedAt as string } });
      return;
    case 'node':
      {
      const values = {
        id: effect.target.id,
        title: seed.title as string,
        summary: (seed.summary as string | undefined) ?? '',
        bookOrder:
          seed.kind === 'chapter'
            ? ((seed.bookOrder as number | null | undefined) ?? 0)
            : null,
        narrativeOrder: (seed.narrativeOrder as number | null | undefined) ?? null,
        projectId: context.changeSet.projectId,
        writingStatus: (seed.writingStatus as string | undefined) ?? ((seed.kind === 'drift') ? 'drifting' : 'draft'),
        kind: seed.kind as string,
        driftGroupId: (seed.driftGroupId as string | null | undefined) ?? null,
        positionX: (seed.positionX as number | undefined) ?? 0,
        positionY: (seed.positionY as number | undefined) ?? 0,
        createdAt: seed.createdAt as string,
        updatedAt: seed.updatedAt as string,
        deletedAt: null,
      } satisfies typeof BookNodeTable.$inferInsert;
      await context.tx.insert(BookNodeTable).values(values).onConflictDoUpdate({
        target: BookNodeTable.id,
        set: {
          title: values.title,
          summary: values.summary,
          bookOrder: values.bookOrder,
          narrativeOrder: values.narrativeOrder,
          projectId: values.projectId,
          writingStatus: values.writingStatus,
          kind: values.kind,
          driftGroupId: values.driftGroupId,
          positionX: values.positionX,
          positionY: values.positionY,
          deletedAt: null,
          updatedAt: values.updatedAt,
        },
      });
      await context.tx.insert(NodeContentTable).values({
        nodeId: effect.target.id,
        contentJson: '{}',
        createdAt: seed.createdAt as string,
        updatedAt: seed.updatedAt as string,
      }).onConflictDoNothing();
      return;
      }
    case 'node-content':
      await context.tx.insert(NodeContentTable).values({ nodeId: effect.target.id, contentJson: (seed.contentJson as string | undefined) ?? '{}', createdAt: seed.createdAt as string, updatedAt: seed.updatedAt as string }).onConflictDoNothing();
      return;
    case 'storyline':
      await context.tx.insert(StorylineTable).values({ id: effect.target.id, projectId: context.changeSet.projectId, name: seed.name as string, color: seed.color as string, summary: (seed.summary as string | undefined) ?? '', orderKey: 0, contentJson: '{}', nodeContentTemplateJson: (seed.nodeContentTemplateJson as string | undefined) ?? '{}', deletedAt: null, createdAt: seed.createdAt as string, updatedAt: seed.updatedAt as string }).onConflictDoUpdate({ target: StorylineTable.id, set: { projectId: context.changeSet.projectId, name: seed.name as string, color: seed.color as string, summary: (seed.summary as string | undefined) ?? '', nodeContentTemplateJson: (seed.nodeContentTemplateJson as string | undefined) ?? '{}', deletedAt: null, updatedAt: seed.updatedAt as string } });
      return;
    case 'element':
      await context.tx.insert(BookElementTable).values({ id: effect.target.id, projectId: context.changeSet.projectId, categoryId: (seed.categoryId as string | null | undefined) ?? null, name: seed.name as string, summary: (seed.summary as string | undefined) ?? '', contentJson: '{}', groupName: (seed.groupName as string | null | undefined) ?? null, portraitAssetId: (seed.portraitAssetId as string | null | undefined) ?? null, deletedAt: null, createdAt: seed.createdAt as string, updatedAt: seed.updatedAt as string }).onConflictDoUpdate({ target: BookElementTable.id, set: { projectId: context.changeSet.projectId, categoryId: (seed.categoryId as string | null | undefined) ?? null, name: seed.name as string, summary: (seed.summary as string | undefined) ?? '', groupName: (seed.groupName as string | null | undefined) ?? null, portraitAssetId: (seed.portraitAssetId as string | null | undefined) ?? null, deletedAt: null, updatedAt: seed.updatedAt as string } });
      return;
    case 'element-category':
      await context.tx.insert(ElementCategoryTable).values({ id: effect.target.id, name: seed.name as string, contentJson: '{}', elementTemplateJson: (seed.elementTemplateJson as string | undefined) ?? '{}', color: seed.color as string, projectId: context.changeSet.projectId, layoutMode: (seed.layoutMode as string | undefined) ?? 'auto', gridX: (seed.gridX as number | null | undefined) ?? null, gridY: (seed.gridY as number | null | undefined) ?? null, deletedAt: null, createdAt: seed.createdAt as string, updatedAt: seed.updatedAt as string }).onConflictDoUpdate({ target: ElementCategoryTable.id, set: { name: seed.name as string, elementTemplateJson: (seed.elementTemplateJson as string | undefined) ?? '{}', color: seed.color as string, projectId: context.changeSet.projectId, layoutMode: (seed.layoutMode as string | undefined) ?? 'auto', gridX: (seed.gridX as number | null | undefined) ?? null, gridY: (seed.gridY as number | null | undefined) ?? null, deletedAt: null, updatedAt: seed.updatedAt as string } });
      return;
    case 'element-patch':
      await context.tx.insert(ElementPatchTable).values({ id: effect.target.id, projectId: context.changeSet.projectId, elementId: seed.elementId as string, sourceNodeId: (seed.sourceNodeId as string | null | undefined) ?? null, sourceBlockId: (seed.sourceBlockId as string | null | undefined) ?? null, sourceBlockText: (seed.sourceBlockText as string | null | undefined) ?? null, textAnchorJson: (seed.textAnchorJson as string | null | undefined) ?? null, invalidatedAt: (seed.invalidatedAt as string | null | undefined) ?? null, title: (seed.title as string | null | undefined) ?? null, contentJson: (seed.contentJson as string | undefined) ?? '{}', orderKey: 0, createdAt: seed.createdAt as string, updatedAt: seed.updatedAt as string }).onConflictDoNothing();
      return;
    case 'library-item': {
      // An existing row stays as it is. It is not re-inserted to be ignored:
      // SQLite checks an image's payload CHECK (asset required) before the
      // conflict clause, and seeds carry no asset id.
      const existing = await context.tx.select({ id: LibraryItemTable.id }).from(LibraryItemTable).where(eq(LibraryItemTable.id, effect.target.id)).limit(1);
      if (existing[0]) return;
      // Older builds and history still carry retired url seeds; they land as
      // the same note migration 0011 makes of a stored url row.
      const material = normalizeLegacyUrlRecord(seed);
      let assetId = (material.assetId as string | null | undefined) ?? null;
      if (assetId === null && (material.kind === 'image' || material.kind === 'pdf')) {
        // Imported on another device: the asset is bound in the creating
        // change set, and the row needs it at insert.
        const bind = libraryItemAssetBinds(context.effects).get(effect.target.id);
        if (bind) {
          await ensureProjectAsset(context, bind.assetId, bind.payload);
          assetId = bind.assetId;
        }
      }
      await context.tx.insert(LibraryItemTable).values({ id: effect.target.id, projectId: context.changeSet.projectId, title: material.title as string, kind: material.kind as string, assetId, externalUrl: (material.externalUrl as string | null | undefined) ?? null, bodyJson: (material.bodyJson as string | null | undefined) ?? null, notesJson: (material.notesJson as string | null | undefined) ?? null, provenanceJson: (material.provenanceJson as string | null | undefined) ?? null, folderId: (material.folderId as string | null | undefined) ?? null, taskTodos: (material.taskTodos as boolean | undefined) ?? true, orderKey: 0, createdAt: material.createdAt as string, updatedAt: material.updatedAt as string }).onConflictDoNothing();
      return;
    }
    case 'entity-relation':
      await context.tx.insert(EntityRelationTable).values({ id: effect.target.id, projectId: context.changeSet.projectId, fromKind: seed.fromKind as string, fromId: seed.fromId as string, toKind: seed.toKind as string, toId: seed.toId as string, relationTypeId: seed.relationTypeId as string, createdAt: seed.createdAt as string, updatedAt: seed.updatedAt as string }).onConflictDoNothing();
      return;
    case 'entity-relation-type': {
      await context.tx.insert(EntityRelationTypeTable).values({ id: effect.target.id, projectId: context.changeSet.projectId, name: seed.name as string, normalizedName: normalizeRelationTypeName(seed.name as string), description: (seed.description as string | undefined) ?? '', orientation: seed.orientation as string, systemKey: (seed.systemKey as string | null | undefined) ?? null, locked: seed.locked === true, sourceRole: (seed.sourceRole as string | undefined) ?? '', targetRole: (seed.targetRole as string | undefined) ?? '', createdAt: seed.createdAt as string, updatedAt: seed.updatedAt as string }).onConflictDoNothing();
      await replaceRelationTypeEndpoints(context, effect.target.id, seed.sourceKinds as string[], seed.targetKinds as string[]);
      return;
    }
    case 'comment':
      await context.tx.insert(CommentTable).values({ id: effect.target.id, projectId: context.changeSet.projectId, kind: seed.kind as string, targetKind: (seed.targetKind as string | null | undefined) ?? null, targetId: (seed.targetId as string | null | undefined) ?? null, targetBlockId: (seed.targetBlockId as string | null | undefined) ?? null, anchorJson: (seed.anchorJson as string | undefined) ?? '{}', authorKind: (seed.authorKind as string | undefined) ?? 'user', authorId: (seed.authorId as string | null | undefined) ?? null, authorName: (seed.authorName as string | null | undefined) ?? null, bodyJson: seed.bodyJson as string, status: (seed.status as string | undefined) ?? 'open', priority: (seed.priority as string | null | undefined) ?? null, source: (seed.source as string | undefined) ?? 'manual', metadataJson: (seed.metadataJson as string | null | undefined) ?? null, targetBlockIdsJson: (seed.targetBlockIdsJson as string | undefined) ?? '[]', resolvedAt: (seed.resolvedAt as string | null | undefined) ?? null, createdAt: seed.createdAt as string, updatedAt: seed.updatedAt as string }).onConflictDoNothing();
      return;
    case 'comment-action':
      await context.tx.insert(CommentActionTable).values({ id: effect.target.id, projectId: context.changeSet.projectId, commentId: seed.commentId as string, kind: seed.kind as string, label: (seed.label as string | null | undefined) ?? null, payloadJson: (seed.payloadJson as string | undefined) ?? '{}', status: (seed.status as string | undefined) ?? 'pending', resultJson: (seed.resultJson as string | null | undefined) ?? null, createdByKind: (seed.createdByKind as string | undefined) ?? 'user', createdById: (seed.createdById as string | null | undefined) ?? null, createdAt: seed.createdAt as string, updatedAt: seed.updatedAt as string, appliedAt: (seed.appliedAt as string | null | undefined) ?? null }).onConflictDoNothing();
      return;
    case 'agent-memory':
      await context.tx.insert(AgentMemoryTable).values({ id: effect.target.id, projectId: context.changeSet.projectId, kind: seed.kind as string, body: seed.body as string, targetKind: (seed.targetKind as string | null | undefined) ?? null, targetId: (seed.targetId as string | null | undefined) ?? null, targetBlockId: (seed.targetBlockId as string | null | undefined) ?? null, source: (seed.source as string | undefined) ?? 'agent', originRef: (seed.originRef as string | null | undefined) ?? null, status: (seed.status as string | undefined) ?? 'pending', supersedesId: (seed.supersedesId as string | null | undefined) ?? null, deletedAt: (seed.deletedAt as string | null | undefined) ?? null, createdAt: seed.createdAt as string, updatedAt: seed.updatedAt as string }).onConflictDoNothing();
      return;
    case 'book-act':
      await context.tx.insert(BookActTable).values({ id: effect.target.id, projectId: context.changeSet.projectId, name: seed.name as string, color: (seed.color as string | null | undefined) ?? null, startOrder: (seed.startOrder as number | null | undefined) ?? null, driftNodeId: (seed.driftNodeId as string | null | undefined) ?? null, createdAt: seed.createdAt as string, updatedAt: seed.updatedAt as string }).onConflictDoNothing();
      return;
    case 'material-folder':
      await context.tx.insert(MaterialFolderTable).values({ id: effect.target.id, projectId: context.changeSet.projectId, name: seed.name as string, parentFolderId: (seed.parentFolderId as string | null | undefined) ?? null, createdAt: seed.createdAt as string, updatedAt: seed.updatedAt as string }).onConflictDoNothing();
      return;
    case 'drift-group':
      await context.tx.insert(DriftGroupTable).values({ id: effect.target.id, projectId: context.changeSet.projectId, name: seed.name as string, parentGroupId: (seed.parentGroupId as string | null | undefined) ?? null, color: (seed.color as string | null | undefined) ?? null, createdAt: seed.createdAt as string, updatedAt: seed.updatedAt as string }).onConflictDoNothing();
      return;
    case 'timeline-marker':
      await context.tx.insert(TimelineMarkerTable).values({ id: effect.target.id, projectId: context.changeSet.projectId, narrativeOrder: seed.narrativeOrder as number, label: (seed.label as string | undefined) ?? '', driftNodeId: (seed.driftNodeId as string | null | undefined) ?? null, createdAt: seed.createdAt as string, updatedAt: seed.updatedAt as string }).onConflictDoNothing();
      return;
    case 'writing-day':
      await context.tx.insert(WritingDayTable).values({ id: effect.target.id, projectId: context.changeSet.projectId, day: seed.day as string, deviceKey: seed.deviceKey as string, words: seed.words as number, createdAt: seed.createdAt as string, updatedAt: seed.updatedAt as string }).onConflictDoNothing();
      return;
    case 'kv-entry':
      await context.tx.insert(EntityKvEntryTable).values({ id: effect.target.id, projectId: context.changeSet.projectId, ownerKind: seed.ownerKind as string, ownerId: seed.ownerId as string, namespace: seed.namespace as string, key: seed.key as string, value: seed.value as string }).onConflictDoNothing();
      return;
    case 'plot-grid-row':
      if (!(await plotGridParentsExist(context, 'plot-grid-row', seed))) return;
      await context.tx.insert(PlotGridRowTable).values({ id: effect.target.id, documentId: seed.documentId as string, positionKey: 'pending', label: (seed.label as string | undefined) ?? '' }).onConflictDoNothing();
      return;
    case 'plot-grid-column':
      if (!(await plotGridParentsExist(context, 'plot-grid-column', seed))) return;
      await context.tx.insert(PlotGridColumnTable).values({ id: effect.target.id, documentId: seed.documentId as string, positionKey: 'pending', label: (seed.label as string | undefined) ?? '' }).onConflictDoNothing();
      return;
    case 'plot-grid-cell':
      if (!(await plotGridParentsExist(context, 'plot-grid-cell', seed))) return;
      await context.tx.insert(PlotGridCellTable).values({ id: effect.target.id, documentId: seed.documentId as string, rowId: seed.rowId as string, columnId: seed.columnId as string, value: (seed.value as string | undefined) ?? '' }).onConflictDoNothing();
      return;
  }
}

/**
 * A removed grid takes its rows and columns along, and a removed row or column
 * its cells, as on the device that removed them. A concurrent edit on another
 * device does not bring them back.
 */
async function plotGridParentsExist(
  context: SyncDomainMaterializationContext,
  kind: 'plot-grid-row' | 'plot-grid-column' | 'plot-grid-cell',
  seed: Readonly<Record<string, unknown>>,
): Promise<boolean> {
  const documentId = seed.documentId as string;
  if (kind !== 'plot-grid-cell') {
    const documents = await context.tx.select({ id: PlotGridDocumentTable.id }).from(PlotGridDocumentTable).where(eq(PlotGridDocumentTable.id, documentId)).limit(1);
    return documents.length > 0;
  }
  const rows = await context.tx.select({ id: PlotGridRowTable.id }).from(PlotGridRowTable).where(and(eq(PlotGridRowTable.id, seed.rowId as string), eq(PlotGridRowTable.documentId, documentId))).limit(1);
  const columns = await context.tx.select({ id: PlotGridColumnTable.id }).from(PlotGridColumnTable).where(and(eq(PlotGridColumnTable.id, seed.columnId as string), eq(PlotGridColumnTable.documentId, documentId))).limit(1);
  return rows.length > 0 && columns.length > 0;
}

async function replaceRelationTypeEndpoints(
  context: SyncDomainMaterializationContext,
  relationTypeId: string,
  sourceKinds: readonly string[],
  targetKinds: readonly string[],
): Promise<void> {
  const values = [
    ...sourceKinds.map((entityKind) => ({ relationTypeId, side: 'source', entityKind })),
    ...targetKinds.map((entityKind) => ({ relationTypeId, side: 'target', entityKind })),
  ];
  const existing = await context.tx
    .select({
      side: EntityRelationTypeEndpointKindTable.side,
      entityKind: EntityRelationTypeEndpointKindTable.entityKind,
    })
    .from(EntityRelationTypeEndpointKindTable)
    .where(eq(EntityRelationTypeEndpointKindTable.relationTypeId, relationTypeId));
  const endpointKey = ({ side, entityKind }: { side: string; entityKind: string }) =>
    `${side}\u0000${entityKind}`;
  const existingKeys = existing.map(endpointKey).sort(compareUtf8Bytewise);
  const desiredKeys = values.map(endpointKey).sort(compareUtf8Bytewise);
  if (
    existingKeys.length === desiredKeys.length &&
    existingKeys.every((key, index) => key === desiredKeys[index])
  ) {
    // The reducer replays the complete canonical projection for every remote
    // change-set. Re-materializing an unchanged locked built-in must be a
    // genuine no-op: its SQLite protection trigger intentionally forbids the
    // delete-and-reinsert sequence used for editable relation types.
    return;
  }

  if (existing.length === 0) {
    // Initial creation (and safe repair of a wholly missing projection) only
    // inserts endpoints. The locked built-in trigger still validates every
    // inserted kind, while no protected row is deleted or updated.
    if (values.length > 0) {
      await context.tx.insert(EntityRelationTypeEndpointKindTable).values(values);
    }
    return;
  }

  const relationType = await context.tx
    .select({ locked: EntityRelationTypeTable.locked })
    .from(EntityRelationTypeTable)
    .where(eq(EntityRelationTypeTable.id, relationTypeId))
    .limit(1);
  if (relationType[0]?.locked) {
    throw new Error(`Locked relation type ${relationTypeId} has non-canonical endpoints`);
  }

  await context.tx.delete(EntityRelationTypeEndpointKindTable).where(eq(EntityRelationTypeEndpointKindTable.relationTypeId, relationTypeId));
  if (values.length > 0) await context.tx.insert(EntityRelationTypeEndpointKindTable).values(values);
}

async function materializeField(context: SyncDomainMaterializationContext, effect: FieldEffect): Promise<void> {
  const updatedAt = winningIso(effect);
  const value = await landedReference(context, effect.target.kind, effect.field, effect.value) as never;
  switch (effect.target.kind) {
    case 'project': await context.tx.update(ProjectTable).set({ [effect.field]: value, updatedAt }).where(and(eq(ProjectTable.id, effect.target.id), eq(ProjectTable.id, context.changeSet.projectId))); return;
    case 'node': await context.tx.update(BookNodeTable).set({ [effect.field]: value, updatedAt }).where(and(eq(BookNodeTable.id, effect.target.id), eq(BookNodeTable.projectId, context.changeSet.projectId))); return;
    case 'node-content': await context.tx.update(NodeContentTable).set({ [effect.field]: value, updatedAt }).where(eq(NodeContentTable.nodeId, effect.target.id)); return;
    case NODE_PRIMARY_STORYLINE_REGISTER_KIND:
      await context.tx
        .update(NodeStorylineLinkTable)
        .set({ isPrimary: false })
        .where(eq(NodeStorylineLinkTable.nodeId, effect.target.id));
      if (typeof effect.value === 'string') {
        await context.tx
          .update(NodeStorylineLinkTable)
          .set({ isPrimary: true })
          .where(
            and(
              eq(NodeStorylineLinkTable.nodeId, effect.target.id),
              eq(NodeStorylineLinkTable.storylineId, effect.value),
            ),
          );
      }
      return;
    case 'storyline': await context.tx.update(StorylineTable).set({ [effect.field]: value, updatedAt }).where(and(eq(StorylineTable.id, effect.target.id), eq(StorylineTable.projectId, context.changeSet.projectId))); return;
    case 'element': await context.tx.update(BookElementTable).set({ [effect.field]: value, updatedAt }).where(and(eq(BookElementTable.id, effect.target.id), eq(BookElementTable.projectId, context.changeSet.projectId))); return;
    case 'element-category': await context.tx.update(ElementCategoryTable).set({ [effect.field]: value, updatedAt }).where(and(eq(ElementCategoryTable.id, effect.target.id), eq(ElementCategoryTable.projectId, context.changeSet.projectId))); return;
    case 'element-patch': await context.tx.update(ElementPatchTable).set({ [effect.field]: value, updatedAt }).where(and(eq(ElementPatchTable.id, effect.target.id), eq(ElementPatchTable.projectId, context.changeSet.projectId))); return;
    case 'library-item':
      // A retired url kind or link can only arrive from an older build; the
      // row is already a note holding that link, so neither is materialized.
      if ((effect.field === 'kind' && value === 'url') || (effect.field === 'externalUrl' && value !== null)) return;
      await context.tx.update(LibraryItemTable).set({ [effect.field]: value, updatedAt }).where(and(eq(LibraryItemTable.id, effect.target.id), eq(LibraryItemTable.projectId, context.changeSet.projectId))); return;
    case 'entity-relation': await context.tx.update(EntityRelationTable).set({ [effect.field]: value, updatedAt }).where(and(eq(EntityRelationTable.id, effect.target.id), eq(EntityRelationTable.projectId, context.changeSet.projectId))); return;
    case 'entity-relation-type':
      if (effect.field === 'sourceKinds' || effect.field === 'targetKinds') {
        const sourceKinds = effect.field === 'sourceKinds' ? effect.value as string[] : await endpointKinds(context, effect.target.id, 'source');
        const targetKinds = effect.field === 'targetKinds' ? effect.value as string[] : await endpointKinds(context, effect.target.id, 'target');
        await replaceRelationTypeEndpoints(context, effect.target.id, sourceKinds, targetKinds);
      } else {
        const next = effect.field === 'name'
          ? { name: effect.value as string, normalizedName: normalizeRelationTypeName(effect.value as string), updatedAt }
          : { [effect.field]: value, updatedAt };
        await context.tx.update(EntityRelationTypeTable).set(next).where(and(eq(EntityRelationTypeTable.id, effect.target.id), eq(EntityRelationTypeTable.projectId, context.changeSet.projectId)));
      }
      return;
    case 'comment': await context.tx.update(CommentTable).set({ [effect.field]: value, updatedAt }).where(and(eq(CommentTable.id, effect.target.id), eq(CommentTable.projectId, context.changeSet.projectId))); return;
    case 'comment-action': await context.tx.update(CommentActionTable).set({ [effect.field]: value, updatedAt }).where(and(eq(CommentActionTable.id, effect.target.id), eq(CommentActionTable.projectId, context.changeSet.projectId))); return;
    case 'agent-memory': await context.tx.update(AgentMemoryTable).set({ [effect.field]: value, updatedAt }).where(and(eq(AgentMemoryTable.id, effect.target.id), eq(AgentMemoryTable.projectId, context.changeSet.projectId))); return;
    case 'book-act': await context.tx.update(BookActTable).set({ [effect.field]: value, updatedAt }).where(and(eq(BookActTable.id, effect.target.id), eq(BookActTable.projectId, context.changeSet.projectId))); return;
    case 'material-folder': await context.tx.update(MaterialFolderTable).set({ [effect.field]: value, updatedAt }).where(and(eq(MaterialFolderTable.id, effect.target.id), eq(MaterialFolderTable.projectId, context.changeSet.projectId))); return;
    case 'drift-group': await context.tx.update(DriftGroupTable).set({ [effect.field]: value, updatedAt }).where(and(eq(DriftGroupTable.id, effect.target.id), eq(DriftGroupTable.projectId, context.changeSet.projectId))); return;
    case 'timeline-marker': await context.tx.update(TimelineMarkerTable).set({ [effect.field]: value, updatedAt }).where(and(eq(TimelineMarkerTable.id, effect.target.id), eq(TimelineMarkerTable.projectId, context.changeSet.projectId))); return;
    case 'writing-day': await context.tx.update(WritingDayTable).set({ [effect.field]: value, updatedAt }).where(and(eq(WritingDayTable.id, effect.target.id), eq(WritingDayTable.projectId, context.changeSet.projectId))); return;
    case 'kv-entry': await context.tx.update(EntityKvEntryTable).set({ [effect.field]: value }).where(and(eq(EntityKvEntryTable.id, effect.target.id), eq(EntityKvEntryTable.projectId, context.changeSet.projectId))); return;
    case 'plot-grid-row': await context.tx.update(PlotGridRowTable).set({ [effect.field]: value }).where(eq(PlotGridRowTable.id, effect.target.id)); return;
    case 'plot-grid-column': await context.tx.update(PlotGridColumnTable).set({ [effect.field]: value }).where(eq(PlotGridColumnTable.id, effect.target.id)); return;
    case 'plot-grid-cell': await context.tx.update(PlotGridCellTable).set({ [effect.field]: value }).where(eq(PlotGridCellTable.id, effect.target.id)); return;
  }
}

async function endpointKinds(context: SyncDomainMaterializationContext, relationTypeId: string, side: 'source' | 'target'): Promise<string[]> {
  const rows = await context.tx.select({ entityKind: EntityRelationTypeEndpointKindTable.entityKind }).from(EntityRelationTypeEndpointKindTable).where(and(eq(EntityRelationTypeEndpointKindTable.relationTypeId, relationTypeId), eq(EntityRelationTypeEndpointKindTable.side, side)));
  return rows.map(({ entityKind }) => entityKind);
}

function isPlotGridSize(effect: ReducerEffect): effect is Extract<ReducerEffect, { type: 'tuple.set' }> {
  return effect.type === 'tuple.set' && effect.target.kind === 'node-content' && effect.tuple === 'plot-grid-size';
}

async function materializeTuple(context: SyncDomainMaterializationContext, effect: Extract<ReducerEffect, { type: 'tuple.set' }>): Promise<void> {
  const value = record(effect.value)!;
  if (effect.target.kind === 'node') {
    await context.tx.update(BookNodeTable).set({ positionX: value.x as number, positionY: value.y as number, updatedAt: winningIso(effect) }).where(and(eq(BookNodeTable.id, effect.target.id), eq(BookNodeTable.projectId, context.changeSet.projectId)));
    return;
  }
  const documentId = plotGridDocumentId(effect.target.id);
  await context.tx.insert(PlotGridDocumentTable).values({ id: documentId, nodeId: effect.target.id, cellWidth: value.cellW as number, cellHeight: value.cellH as number }).onConflictDoUpdate({ target: PlotGridDocumentTable.id, set: { cellWidth: value.cellW as number, cellHeight: value.cellH as number } });
}

async function rebuildNormalizedProjections(
  context: SyncDomainMaterializationContext,
  effects: readonly ReducerEffect[],
  selected: readonly ReducerEffect[],
  affectedGridNodeIds: ReadonlySet<string>,
  kvOwnerIds: ReadonlySet<string> | null,
): Promise<void> {
  const kvRows: (typeof EntityKvEntryTable.$inferSelect)[] = [];
  if (kvOwnerIds === null) {
    kvRows.push(...await context.tx.select().from(EntityKvEntryTable).where(eq(EntityKvEntryTable.projectId, context.changeSet.projectId)));
  } else {
    const owners = [...kvOwnerIds];
    for (let offset = 0; offset < owners.length; offset += 500) {
      for (const row of await context.tx.select().from(EntityKvEntryTable).where(and(
        eq(EntityKvEntryTable.projectId, context.changeSet.projectId),
        inArray(EntityKvEntryTable.ownerId, owners.slice(offset, offset + 500)),
      ))) kvRows.push(row);
    }
  }
  const positions = new Map(
    effects
      .filter((effect): effect is OrderEffect => effect.type === 'order.position' && effect.target.kind === 'kv-entry' && effect.materialize)
      .map((effect) => [effect.entityId, effect.positionKey]),
  );
  const owners = new Map<string, typeof kvRows>();
  for (const row of kvRows) {
    const key = JSON.stringify([row.ownerKind, row.ownerId, row.namespace]);
    const rows = owners.get(key) ?? [];
    rows.push(row);
    owners.set(key, rows);
  }
  for (const [scope, rows] of owners) {
    if (rows.some((row) => !positions.has(row.id))) continue;
    rows.sort((left, right) =>
      compareUtf8Bytewise(positions.get(left.id)!, positions.get(right.id)!) ||
      compareUtf8Bytewise(left.id, right.id),
    );
    const projection = stringifyKv(rows.map(({ key, value }) => ({ key, value })));
    const [ownerKind, ownerId, namespace] = JSON.parse(scope) as [string, string, string];
    if (ownerKind === 'project' && namespace === 'facts') {
      await context.tx.update(ProjectTable).set({ kvJson: projection }).where(eq(ProjectTable.id, ownerId));
    } else if (ownerKind === 'project' && namespace === 'storyline-template') {
      await context.tx.update(ProjectTable).set({ storylineTemplateKvJson: projection }).where(eq(ProjectTable.id, ownerId));
    } else if (ownerKind === 'storyline') {
      await context.tx.update(StorylineTable).set({ kvJson: projection }).where(eq(StorylineTable.id, ownerId));
    } else if (ownerKind === 'element-category') {
      await context.tx.update(ElementCategoryTable).set({ elementTemplateKvJson: projection }).where(eq(ElementCategoryTable.id, ownerId));
    } else if (ownerKind === 'element') {
      await context.tx.update(BookElementTable).set({ kvJson: projection }).where(eq(BookElementTable.id, ownerId));
    }
  }

  const gridNodeIds = new Set(affectedGridNodeIds);
  for (const effect of selected) {
    if (effect.type === 'tuple.set' && effect.target.kind === 'node-content' && effect.tuple === 'plot-grid-size') {
      gridNodeIds.add(effect.target.id);
    }
    if (effect.target.kind.startsWith('plot-grid-')) {
      const candidate = effect.type === 'entity.lifecycle' && effect.seed
        ? effect.seed.documentId
        : null;
      if (typeof candidate === 'string' && candidate.startsWith('plot-grid:')) {
        gridNodeIds.add(candidate.slice('plot-grid:'.length));
      }
    }
  }
  const repository = createPlotGridRepository(context.tx);
  for (const nodeId of gridNodeIds) {
    const projection = await repository.materializeProjection(nodeId);
    if (projection !== null) {
      await context.tx.update(NodeContentTable).set({ plotGridJson: projection, updatedAt: winningIso(effects[0]) }).where(eq(NodeContentTable.nodeId, nodeId));
    }
  }
}

async function collectAffectedGridNodeIds(
  context: SyncDomainMaterializationContext,
  effects: readonly ReducerEffect[],
): Promise<ReadonlySet<string>> {
  const nodeIds = new Set<string>();
  const documentIds = new Set<string>();
  for (const effect of effects) {
    if (effect.type === 'tuple.set' && effect.target.kind === 'node-content' && effect.tuple === 'plot-grid-size') {
      nodeIds.add(effect.target.id);
    }
    if (effect.type === 'order.position' && (effect.target.kind === 'plot-grid-row' || effect.target.kind === 'plot-grid-column')) {
      documentIds.add(effect.scope);
    }
    if (effect.type === 'entity.lifecycle' && effect.seed && typeof effect.seed.documentId === 'string') {
      documentIds.add(effect.seed.documentId);
    }
    if (effect.target.kind === 'plot-grid-row') {
      const rows = await context.tx.select({ documentId: PlotGridRowTable.documentId }).from(PlotGridRowTable).where(eq(PlotGridRowTable.id, effect.target.id)).limit(1);
      if (rows[0]) documentIds.add(rows[0].documentId);
    } else if (effect.target.kind === 'plot-grid-column') {
      const rows = await context.tx.select({ documentId: PlotGridColumnTable.documentId }).from(PlotGridColumnTable).where(eq(PlotGridColumnTable.id, effect.target.id)).limit(1);
      if (rows[0]) documentIds.add(rows[0].documentId);
    } else if (effect.target.kind === 'plot-grid-cell') {
      const rows = await context.tx.select({ documentId: PlotGridCellTable.documentId }).from(PlotGridCellTable).where(eq(PlotGridCellTable.id, effect.target.id)).limit(1);
      if (rows[0]) documentIds.add(rows[0].documentId);
    }
  }
  if (documentIds.size > 0) {
    const documents = await context.tx.select({ id: PlotGridDocumentTable.id, nodeId: PlotGridDocumentTable.nodeId }).from(PlotGridDocumentTable);
    for (const row of documents) if (documentIds.has(row.id)) nodeIds.add(row.nodeId);
  }
  return nodeIds;
}

async function materializeOrder(context: SyncDomainMaterializationContext, effect: OrderEffect): Promise<void> {
  const ordered = context.effects
    .filter(
      (candidate): candidate is OrderEffect =>
        candidate.type === 'order.position' &&
        candidate.materialize &&
        candidate.target.kind === effect.target.kind &&
        candidate.scope === effect.scope,
    )
    .sort(
      (left, right) =>
        compareUtf8Bytewise(left.positionKey, right.positionKey) ||
        compareUtf8Bytewise(left.entityId, right.entityId),
    );
  const rank = ordered.findIndex((candidate) => candidate.entityId === effect.entityId);
  if (rank < 0) throw new Error(`order projection rank is missing for ${effect.target.kind}:${effect.entityId}`);
  // Local authored writers already own their semantic `updatedAt`. Rebuilding a
  // numeric rank must not make an Agent receipt stale merely because the
  // derived projection changed after the receipt snapshot was captured. On a
  // remote apply, only entries actually authored by this change-set advance
  // `updatedAt`; siblings whose rank shifted are projection-only updates.
  const remoteAuthoredTimestamp =
    context.origin === 'remote' &&
    effect.source?.changeSetId === context.changeSet.changeSetId
      ? { updatedAt: winningIso(effect) }
      : {};
  switch (effect.target.kind) {
    case 'storyline': await context.tx.update(StorylineTable).set({ orderKey: rank, ...remoteAuthoredTimestamp }).where(and(eq(StorylineTable.id, effect.entityId), eq(StorylineTable.projectId, context.changeSet.projectId))); return;
    case 'drift-group': await context.tx.update(DriftGroupTable).set({ sortOrder: rank, ...remoteAuthoredTimestamp }).where(and(eq(DriftGroupTable.id, effect.entityId), eq(DriftGroupTable.projectId, context.changeSet.projectId))); return;
    case 'element-patch': await context.tx.update(ElementPatchTable).set({ orderKey: rank, ...remoteAuthoredTimestamp }).where(and(eq(ElementPatchTable.id, effect.entityId), eq(ElementPatchTable.projectId, context.changeSet.projectId))); return;
    case 'library-item': await context.tx.update(LibraryItemTable).set({ orderKey: rank, ...remoteAuthoredTimestamp }).where(and(eq(LibraryItemTable.id, effect.entityId), eq(LibraryItemTable.projectId, context.changeSet.projectId))); return;
    case 'plot-grid-row': await context.tx.update(PlotGridRowTable).set({ positionKey: effect.positionKey }).where(eq(PlotGridRowTable.id, effect.entityId)); return;
    case 'plot-grid-column': await context.tx.update(PlotGridColumnTable).set({ positionKey: effect.positionKey }).where(eq(PlotGridColumnTable.id, effect.entityId)); return;
    case 'kv-entry': return; // SyncOrderRegister is the direct authority consumed by the KV projection writer.
  }
}

async function materializeSet(context: SyncDomainMaterializationContext, effect: Extract<ReducerEffect, { type: 'set.member' }>): Promise<void> {
  if (effect.target.kind === 'alias') {
    const aliases = context.effects
      .filter((candidate): candidate is Extract<ReducerEffect, { type: 'set.member' }> =>
        candidate.type === 'set.member' &&
        candidate.target.kind === 'alias' &&
        candidate.target.id === effect.target.id &&
        candidate.present &&
        typeof candidate.value === 'string',
      )
      .map((candidate) => candidate.value as string)
      .sort(compareUtf8Bytewise);
    await context.tx.update(BookElementTable).set({ aliasesJson: JSON.stringify(aliases) }).where(and(
      eq(BookElementTable.id, effect.target.id),
      eq(BookElementTable.projectId, context.changeSet.projectId),
    ));
    return;
  }
  const storylineId = effect.target.id;
  const nodeId = effect.memberId;
  if (!effect.present) {
    await context.tx.delete(NodeStorylineLinkTable).where(and(eq(NodeStorylineLinkTable.nodeId, nodeId), eq(NodeStorylineLinkTable.storylineId, storylineId)));
    return;
  }
  // Primary storyline authority is a separate LWW register. Until that writer
  // lands, an OR-set membership is materialized only as non-primary.
  await context.tx.insert(NodeStorylineLinkTable).values({ nodeId, storylineId, isPrimary: false }).onConflictDoNothing();
}

async function purgeEntity(context: SyncDomainMaterializationContext, effect: LifecycleEffect): Promise<void> {
  switch (effect.target.kind) {
    case 'project': await context.tx.delete(ProjectTable).where(eq(ProjectTable.id, effect.target.id)); return;
    case 'node': await context.tx.delete(BookNodeTable).where(and(eq(BookNodeTable.id, effect.target.id), eq(BookNodeTable.projectId, context.changeSet.projectId))); return;
    case 'node-content': await context.tx.delete(NodeContentTable).where(eq(NodeContentTable.nodeId, effect.target.id)); return;
    case 'storyline': await context.tx.delete(StorylineTable).where(and(eq(StorylineTable.id, effect.target.id), eq(StorylineTable.projectId, context.changeSet.projectId))); return;
    case 'element': await context.tx.delete(BookElementTable).where(and(eq(BookElementTable.id, effect.target.id), eq(BookElementTable.projectId, context.changeSet.projectId))); return;
    case 'element-category': await context.tx.delete(ElementCategoryTable).where(and(eq(ElementCategoryTable.id, effect.target.id), eq(ElementCategoryTable.projectId, context.changeSet.projectId))); return;
    case 'element-patch': await context.tx.delete(ElementPatchTable).where(and(eq(ElementPatchTable.id, effect.target.id), eq(ElementPatchTable.projectId, context.changeSet.projectId))); return;
    case 'library-item': await context.tx.delete(LibraryItemTable).where(and(eq(LibraryItemTable.id, effect.target.id), eq(LibraryItemTable.projectId, context.changeSet.projectId))); return;
    case 'entity-relation': await context.tx.delete(EntityRelationTable).where(and(eq(EntityRelationTable.id, effect.target.id), eq(EntityRelationTable.projectId, context.changeSet.projectId))); return;
    case 'entity-relation-type': await context.tx.delete(EntityRelationTypeTable).where(and(eq(EntityRelationTypeTable.id, effect.target.id), eq(EntityRelationTypeTable.projectId, context.changeSet.projectId))); return;
    case 'comment': await context.tx.delete(CommentTable).where(and(eq(CommentTable.id, effect.target.id), eq(CommentTable.projectId, context.changeSet.projectId))); return;
    case 'comment-action': await context.tx.delete(CommentActionTable).where(and(eq(CommentActionTable.id, effect.target.id), eq(CommentActionTable.projectId, context.changeSet.projectId))); return;
    case 'agent-memory': await context.tx.delete(AgentMemoryTable).where(and(eq(AgentMemoryTable.id, effect.target.id), eq(AgentMemoryTable.projectId, context.changeSet.projectId))); return;
    case 'book-act': await context.tx.delete(BookActTable).where(and(eq(BookActTable.id, effect.target.id), eq(BookActTable.projectId, context.changeSet.projectId))); return;
    case 'material-folder': await context.tx.delete(MaterialFolderTable).where(and(eq(MaterialFolderTable.id, effect.target.id), eq(MaterialFolderTable.projectId, context.changeSet.projectId))); return;
    case 'drift-group': await context.tx.delete(DriftGroupTable).where(and(eq(DriftGroupTable.id, effect.target.id), eq(DriftGroupTable.projectId, context.changeSet.projectId))); return;
    case 'timeline-marker': await context.tx.delete(TimelineMarkerTable).where(and(eq(TimelineMarkerTable.id, effect.target.id), eq(TimelineMarkerTable.projectId, context.changeSet.projectId))); return;
    case 'writing-day': await context.tx.delete(WritingDayTable).where(and(eq(WritingDayTable.id, effect.target.id), eq(WritingDayTable.projectId, context.changeSet.projectId))); return;
    case 'kv-entry': await context.tx.delete(EntityKvEntryTable).where(and(eq(EntityKvEntryTable.id, effect.target.id), eq(EntityKvEntryTable.projectId, context.changeSet.projectId))); return;
    case 'plot-grid-row': await context.tx.delete(PlotGridRowTable).where(eq(PlotGridRowTable.id, effect.target.id)); return;
    case 'plot-grid-column': await context.tx.delete(PlotGridColumnTable).where(eq(PlotGridColumnTable.id, effect.target.id)); return;
    case 'plot-grid-cell': await context.tx.delete(PlotGridCellTable).where(eq(PlotGridCellTable.id, effect.target.id)); return;
  }
}

async function ensureProjectAsset(context: SyncDomainMaterializationContext, assetId: string, payload: ProjectAssetBindPayloadV1): Promise<void> {
  const sourceSha256 = payload.sourceSha256.slice('sha256:'.length);
  const repository = createProjectAssetSqliteRepository(context.changeSet.projectId, context.tx);
  if (!(await repository.findById(assetId))) {
    await repository.create({ id: assetId, projectId: context.changeSet.projectId, kind: payload.kind, sourceMime: payload.sourceMime, sourceSizeBytes: payload.sourceSizeBytes, sourceSha256, width: payload.width, height: payload.height, createdAt: payload.createdAt });
  }
}

async function materializeAssetBind(context: SyncDomainMaterializationContext, effect: AssetEffect, payload: ProjectAssetBindPayloadV1): Promise<void> {
  await ensureProjectAsset(context, effect.target.id, payload);
  await bindAssetOwner(context, effect.target.id, payload.owner);
}

/**
 * The admissible binds that give library items their assets, by item id. The
 * asset id is not a wire field of a material: it travels as this bind, in the
 * change set that creates the material.
 */
function libraryItemAssetBinds(
  effects: readonly ReducerEffect[],
  blocked: ReadonlySet<string> = new Set(),
): Map<string, { assetId: string; payload: ProjectAssetBindPayloadV1 }> {
  const binds = new Map<string, { assetId: string; payload: ProjectAssetBindPayloadV1 }>();
  for (const effect of effects) {
    if (effect.type !== 'asset.bind' || !effect.materialize || blocked.has(effect.effectId)) continue;
    const parsed = parseProjectAssetMutationV1({ action: effect.type, target: effect.target, payload: effect.payload });
    if (!parsed.ok || parsed.value.action !== 'asset.bind') continue;
    const { owner } = parsed.value.payload;
    if (owner.kind === 'library-item') binds.set(owner.id, { assetId: effect.target.id, payload: parsed.value.payload });
  }
  return binds;
}

async function bindAssetOwner(context: SyncDomainMaterializationContext, assetId: string, owner: ProjectAssetOwnerV1): Promise<void> {
  if (owner.kind === 'element-portrait') {
    await context.tx.update(BookElementTable).set({ portraitAssetId: assetId }).where(and(eq(BookElementTable.id, owner.id), eq(BookElementTable.projectId, context.changeSet.projectId)));
  } else {
    await context.tx.update(LibraryItemTable).set({ assetId }).where(and(eq(LibraryItemTable.id, owner.id), eq(LibraryItemTable.projectId, context.changeSet.projectId)));
  }
}

async function unbindAssetOwner(context: SyncDomainMaterializationContext, assetId: string, owner: ProjectAssetOwnerV1): Promise<void> {
  if (owner.kind === 'element-portrait') {
    await context.tx.update(BookElementTable).set({ portraitAssetId: null }).where(and(eq(BookElementTable.id, owner.id), eq(BookElementTable.projectId, context.changeSet.projectId), eq(BookElementTable.portraitAssetId, assetId)));
  } else {
    await context.tx.update(LibraryItemTable).set({ assetId: null }).where(and(eq(LibraryItemTable.id, owner.id), eq(LibraryItemTable.projectId, context.changeSet.projectId), eq(LibraryItemTable.assetId, assetId)));
  }
  await createProjectAssetSqliteRepository(context.changeSet.projectId, context.tx).delete(assetId);
}

async function materializeYjsUpdate(
  context: SyncDomainMaterializationContext,
  effect: Extract<ReducerEffect, { type: 'yjs.update' }>,
): Promise<void> {
  const parsed = parseDocId(effect.target.id);
  const update = parseYjsPayload(effect);
  if (!parsed || !update) {
    throw new Error(`Validated Yjs effect ${effect.effectId} lost its canonical payload`);
  }
  const repository = createYjsRepository(context.tx);
  const document = new Y.Doc();
  try {
    const snapshot = await repository.getSnapshot(effect.target.id);
    if (snapshot) Y.applyUpdate(document, snapshot.stateBlob, 'remote-sync');
    for (const existing of await repository.listUpdates(effect.target.id)) {
      Y.applyUpdate(document, existing.updateBlob, 'remote-sync');
    }
    Y.applyUpdate(document, update, 'remote-sync');
    const contentJson = JSON.stringify(yDocToProsemirrorJSON(document, 'default'));
    const binding = {
      kind: 'remote' as const,
      changeSetId: effect.source.changeSetId,
      mutationIndex: effect.source.mutationIndex,
    };
    const appended = await repository.appendMaterializedUpdate(effect.target.id, update, binding, {
      kind: 'remote',
    });
    await insertYjsMaterializationReceiptInTransaction(context.tx, {
      changeSetId: binding.changeSetId,
      mutationIndex: binding.mutationIndex,
      token: appended.token,
      binding,
      createdAt: winningIso(effect),
    });
    await writeProseProjection(context.tx, context.changeSet.projectId, parsed, contentJson, winningIso(effect));
  } finally {
    document.destroy();
  }
}

async function writeProseProjection(
  tx: DbTransaction,
  projectId: string,
  parsed: NonNullable<ReturnType<typeof parseDocId>>,
  contentJson: string,
  updatedAt: string,
): Promise<void> {
  switch (parsed.kind) {
    case 'node-content':
      await tx.insert(NodeContentTable).values({
        nodeId: parsed.entityId,
        contentJson,
        createdAt: updatedAt,
        updatedAt,
      }).onConflictDoUpdate({
        target: NodeContentTable.nodeId,
        set: { contentJson, updatedAt },
      });
      return;
    case 'element':
      await tx.update(BookElementTable).set({ contentJson, updatedAt }).where(and(
        eq(BookElementTable.id, parsed.entityId),
        eq(BookElementTable.projectId, projectId),
      ));
      return;
    case 'storyline':
      await tx.update(StorylineTable).set({ contentJson, updatedAt }).where(and(
        eq(StorylineTable.id, parsed.entityId),
        eq(StorylineTable.projectId, projectId),
      ));
      return;
    case 'category':
      await tx.update(ElementCategoryTable).set({ contentJson, updatedAt }).where(and(
        eq(ElementCategoryTable.id, parsed.entityId),
        eq(ElementCategoryTable.projectId, projectId),
      ));
      return;
    case 'library-item':
      await tx.update(LibraryItemTable).set({ bodyJson: contentJson, updatedAt }).where(and(
        eq(LibraryItemTable.id, parsed.entityId),
        eq(LibraryItemTable.projectId, projectId),
        eq(LibraryItemTable.kind, 'text'),
      ));
      return;
  }
}

async function proseOwnerExists(
  tx: DbTransaction,
  projectId: string,
  parsed: NonNullable<ReturnType<typeof parseDocId>>,
): Promise<boolean> {
  const exists = async (table: typeof BookNodeTable | typeof BookElementTable | typeof StorylineTable | typeof ElementCategoryTable | typeof LibraryItemTable) =>
    (await tx.select({ id: table.id }).from(table).where(and(eq(table.id, parsed.entityId), eq(table.projectId, projectId))).limit(1)).length === 1;
  switch (parsed.kind) {
    case 'node-content': return exists(BookNodeTable);
    case 'element': return exists(BookElementTable);
    case 'storyline': return exists(StorylineTable);
    case 'category': return exists(ElementCategoryTable);
    case 'library-item': return exists(LibraryItemTable);
  }
}

/**
 * Merges a checkpoint's full Yjs state into the local document. Only the
 * difference from the local state vector is appended, as an ordinary update
 * row, so open editors reconcile from the update tail. Deleted text that the
 * checkpoint garbage-collected merges as a deletion, never a resurrection.
 * Returns whether the document changed.
 */
export async function mergeCheckpointProseInTransaction(
  tx: DbTransaction,
  input: { readonly projectId: string; readonly documentId: string; readonly state: Uint8Array; readonly nowIso: string },
): Promise<boolean> {
  // The fast-forward may have purged the owner (for example a chapter this
  // replica emptied from trash); its prose must not come back as an orphan.
  const parsed = parseDocId(input.documentId);
  if (!parsed || !(await proseOwnerExists(tx, input.projectId, parsed))) return false;
  const repository = createYjsRepository(tx);
  const document = new Y.Doc();
  try {
    const snapshot = await repository.getSnapshot(input.documentId);
    if (snapshot) Y.applyUpdate(document, snapshot.stateBlob, 'remote-sync');
    for (const existing of await repository.listUpdates(input.documentId)) {
      Y.applyUpdate(document, existing.updateBlob, 'remote-sync');
    }
    const before = Y.encodeStateAsUpdate(document);
    const stateVector = Y.encodeStateVector(document);
    Y.applyUpdate(document, input.state, 'remote-sync');
    const after = Y.encodeStateAsUpdate(document);
    if (before.byteLength === after.byteLength && before.every((byte, index) => byte === after[index])) {
      return false;
    }
    await repository.appendUpdate(input.documentId, Y.diffUpdate(input.state, stateVector), { kind: 'remote' });
    const contentJson = JSON.stringify(yDocToProsemirrorJSON(document, 'default'));
    await writeProseProjection(tx, input.projectId, parsed, contentJson, input.nowIso);
    return true;
  } finally {
    document.destroy();
  }
}

async function validateNamedInvariants(context: SyncDomainMaterializationContext): Promise<SemanticConflictDraft[]> {
  const issues: SemanticConflictDraft[] = [];
  const assetFacts = await loadAssetBindFacts(context);
  for (const effect of context.effects) {
    if (!effect.materialize && effect.type !== 'entity.lifecycle') continue;
    if (effect.type === 'field.set') {
      const own = ownIssues(effect, () => single(validateFieldEffect(effect)));
      if (own.length) issues.push(...own);
      // Most effects are ordinary fields. Awaiting the async invariant for
      // each of them costs more than the whole field check.
      else if (isPrimaryStorylineAssignment(effect)) issues.push(...await validatePrimaryStorylineInvariant(context, effect));
    } else if (effect.type === 'tuple.set') {
      issues.push(...ownIssues(effect, () => single(validateTupleEffect(effect))));
    } else if (effect.type === 'order.position') {
      // Retired pre-release chapter order registers can remain in an older
      // reducer history until the next checkpoint. They are inert history,
      // not part of the transaction currently being admitted. Validate only
      // a newly authored order effect so new chapter fractional-order writes
      // still fail closed without poisoning unrelated current field writes.
      if (effect.source?.changeSetId === context.changeSet.changeSetId) {
        issues.push(...ownIssues(effect, () => single(validateOrderEffect(effect))));
      }
    } else if (effect.type === 'set.member') {
      const own = ownIssues(effect, () => single(validateSetEffect(effect)));
      if (own.length) issues.push(...own);
      else if (effect.target.kind === STORYLINE_MEMBERSHIP_SET_KIND && effect.present) {
        issues.push(...await validateStorylineMembershipInvariant(context, effect));
      }
    } else if (effect.type === 'entity.lifecycle') {
      issues.push(...ownIssues(effect, () => validateLifecycleEffect(effect)));
    } else {
      issues.push(...await validateExternalEffect(context, effect, assetFacts));
    }
  }

  for (const effect of context.effects) {
    if (
      effect.type !== 'entity.lifecycle' ||
      effect.status !== 'live' ||
      !effect.seed ||
      effect.source?.changeSetId !== context.changeSet.changeSetId
    ) {
      continue;
    }
    const entityType = lifecycleProseEntityType(effect.target.kind);
    if (!entityType) continue;
    const docId = proseDocId(entityType, effect.target.id);
    const stateUpdates = context.effects.filter((candidate) =>
      candidate.type === 'yjs.update' &&
      candidate.source.changeSetId === context.changeSet.changeSetId &&
      candidate.target.id === docId &&
      candidate.target.incarnation === effect.target.incarnation,
    );
    if (stateUpdates.length !== 1) {
      const currentChangeSetEffectIds = context.effects
        .filter((candidate) =>
          'source' in candidate &&
          candidate.source?.changeSetId === context.changeSet.changeSetId,
        )
        .map(({ effectId }) => effectId);
      issues.push({
        ...conflict(
          effect,
          'yjs.lifecycle-state-count',
          `${effect.target.kind} create/restore requires exactly one full Yjs state update in the same change-set`,
          { docId, updateCount: stateUpdates.length },
        ),
        blockedEffectIds: currentChangeSetEffectIds,
      });
    }
  }

  // An image or PDF is created together with the bind of its asset. Until an
  // admissible one exists the material stays blocked, rather than failing its
  // payload CHECK while materializing; it is checked on every apply, so it
  // lands once the bind becomes admissible.
  const blocked = new Set(issues.flatMap((issue) => issue.blockedEffectIds ?? []));
  const binds = libraryItemAssetBinds(context.effects, blocked);
  for (const effect of context.effects) {
    if (
      effect.type !== 'entity.lifecycle' ||
      effect.status !== 'live' ||
      effect.target.kind !== 'library-item' ||
      binds.has(effect.target.id)
    ) {
      continue;
    }
    const kind = candidateRecord(context.effects, 'library-item', effect.target.id)?.kind;
    if (kind !== 'image' && kind !== 'pdf') continue;
    const existing = await context.tx.select({ id: LibraryItemTable.id }).from(LibraryItemTable).where(eq(LibraryItemTable.id, effect.target.id)).limit(1);
    if (existing[0]) continue;
    issues.push(entityConflict(
      context.effects,
      effect,
      'library-item.missing-asset',
      `${kind} materials require an admissible asset bind to be created`,
    ));
  }

  const relationTypeIds = new Set(
    context.effects
      .filter((effect) => effect.target.kind === 'entity-relation-type')
      .map((effect) => effect.target.id),
  );
  for (const id of relationTypeIds) {
    const existing = await context.tx.select({ locked: EntityRelationTypeTable.locked }).from(EntityRelationTypeTable).where(and(eq(EntityRelationTypeTable.id, id), eq(EntityRelationTypeTable.projectId, context.changeSet.projectId))).limit(1);
    if (!existing[0]?.locked) continue;
    for (const effect of effectsForEntity(context.effects, 'entity-relation-type', id)) {
      if (effect.type === 'field.set' || (effect.type === 'entity.lifecycle' && effect.status === 'purged')) {
        issues.push(entityConflict(context.effects, effect, 'relation-type.locked-builtin', 'Built-in relation types cannot be updated or purged'));
      }
    }
  }

  for (const effect of context.effects) {
    if (effect.type !== 'entity.lifecycle' || effect.status !== 'live' || !effect.seed) continue;
    const candidate = candidateRecord(context.effects, effect.target.kind, effect.target.id);
    if (!candidate) continue;
    const currentEntityEffects = effectsForEntity(
      context.effects,
      effect.target.kind,
      effect.target.id,
    ).filter((candidateEffect) =>
      'source' in candidateEffect &&
      candidateEffect.source?.changeSetId === context.changeSet.changeSetId,
    );
    const currentLifecycleChanged = currentEntityEffects.some(
      (candidateEffect) => candidateEffect.type === 'entity.lifecycle',
    );
    const currentFields = new Set(
      currentEntityEffects
        .filter((candidateEffect): candidateEffect is FieldEffect =>
          candidateEffect.type === 'field.set',
        )
        .map((candidateEffect) => candidateEffect.field),
    );
    if (effect.target.kind === 'entity-relation-type') {
      try {
        const normalized = normalizeRelationTypeDefinition({
          name: candidate.name as string,
          description: candidate.description as string | undefined,
          orientation: candidate.orientation as 'directed' | 'symmetric',
          sourceRole: candidate.sourceRole as string | undefined,
          targetRole: candidate.targetRole as string | undefined,
          sourceKinds: candidate.sourceKinds as string[] as never,
          targetKinds: candidate.targetKinds as string[] as never,
        });
        if (candidate.normalizedName !== undefined && candidate.normalizedName !== normalized.normalizedName) {
          throw new Error('normalizedName does not match portable name normalization');
        }
      } catch (error) {
        issues.push(entityConflict(context.effects, effect, 'relation-type.invalid-definition', error instanceof Error ? error.message : String(error)));
      }
    }
    if (effect.target.kind === 'entity-relation') {
      if (candidate.fromKind === candidate.toKind && candidate.fromId === candidate.toId) {
        issues.push(entityConflict(context.effects, effect, 'relation.self-edge', 'A relation cannot connect an entity to itself'));
        continue;
      }
      const endpointExists = async (kind: string, id: string): Promise<boolean> => {
        const wireKind = kind === 'patch'
          ? 'element-patch'
          : kind === 'category'
            ? 'element-category'
            : kind === 'library_item'
              ? 'library-item'
              : kind;
        if (candidateRecord(context.effects, wireKind, id)) return true;
        if (wireKind === 'node') return (await context.tx.select({ id: BookNodeTable.id }).from(BookNodeTable).where(and(eq(BookNodeTable.id, id), eq(BookNodeTable.projectId, context.changeSet.projectId))).limit(1)).length === 1;
        if (wireKind === 'element') return (await context.tx.select({ id: BookElementTable.id }).from(BookElementTable).where(and(eq(BookElementTable.id, id), eq(BookElementTable.projectId, context.changeSet.projectId))).limit(1)).length === 1;
        if (wireKind === 'element-patch') return (await context.tx.select({ id: ElementPatchTable.id }).from(ElementPatchTable).where(and(eq(ElementPatchTable.id, id), eq(ElementPatchTable.projectId, context.changeSet.projectId))).limit(1)).length === 1;
        if (wireKind === 'element-category') return (await context.tx.select({ id: ElementCategoryTable.id }).from(ElementCategoryTable).where(and(eq(ElementCategoryTable.id, id), eq(ElementCategoryTable.projectId, context.changeSet.projectId))).limit(1)).length === 1;
        if (wireKind === 'storyline') return (await context.tx.select({ id: StorylineTable.id }).from(StorylineTable).where(and(eq(StorylineTable.id, id), eq(StorylineTable.projectId, context.changeSet.projectId))).limit(1)).length === 1;
        if (wireKind === 'comment') return (await context.tx.select({ id: CommentTable.id }).from(CommentTable).where(and(eq(CommentTable.id, id), eq(CommentTable.projectId, context.changeSet.projectId))).limit(1)).length === 1;
        if (wireKind === 'library-item') return (await context.tx.select({ id: LibraryItemTable.id }).from(LibraryItemTable).where(and(eq(LibraryItemTable.id, id), eq(LibraryItemTable.projectId, context.changeSet.projectId))).limit(1)).length === 1;
        return false;
      };
      if (
        !(await endpointExists(candidate.fromKind as string, candidate.fromId as string)) ||
        !(await endpointExists(candidate.toKind as string, candidate.toId as string))
      ) {
        issues.push(entityConflict(context.effects, effect, 'relation.missing-endpoint', 'Relation endpoints must exist in the same project'));
        continue;
      }
      const typeId = candidate.relationTypeId as string;
      const localCandidate = candidateRecord(context.effects, 'entity-relation-type', typeId);
      let type: EntityRelationType | null = null;
      if (localCandidate) {
        type = {
          id: typeId,
          projectId: context.changeSet.projectId,
          name: localCandidate.name as string,
          normalizedName: normalizeRelationTypeName(localCandidate.name as string),
          description: (localCandidate.description as string | undefined) ?? '',
          orientation: localCandidate.orientation as EntityRelationType['orientation'],
          systemKey: (localCandidate.systemKey as EntityRelationType['systemKey'] | undefined) ?? null,
          locked: localCandidate.locked === true,
          sourceRole: (localCandidate.sourceRole as string | undefined) ?? '',
          targetRole: (localCandidate.targetRole as string | undefined) ?? '',
          sourceKinds: localCandidate.sourceKinds as EntityRelationType['sourceKinds'],
          targetKinds: localCandidate.targetKinds as EntityRelationType['targetKinds'],
          createdAt: '', updatedAt: '',
        };
      } else {
        const rows = await context.tx.select().from(EntityRelationTypeTable).where(and(eq(EntityRelationTypeTable.id, typeId), eq(EntityRelationTypeTable.projectId, context.changeSet.projectId))).limit(1);
        if (rows[0]) {
          type = {
            ...rows[0],
            orientation: rows[0].orientation as EntityRelationType['orientation'],
            systemKey: rows[0].systemKey as EntityRelationType['systemKey'],
            sourceKinds: await endpointKinds(context, typeId, 'source') as EntityRelationType['sourceKinds'],
            targetKinds: await endpointKinds(context, typeId, 'target') as EntityRelationType['targetKinds'],
          };
        }
      }
      if (!type) {
        issues.push(entityConflict(context.effects, effect, 'relation.missing-type', 'Relation type does not exist in this project'));
      } else {
        const result = validateRelationAgainstType(type, {
          fromKind: candidate.fromKind as never,
          fromId: candidate.fromId as string,
          toKind: candidate.toKind as never,
          toId: candidate.toId as string,
        });
        if (!result.ok || result.relation.fromKind !== candidate.fromKind || result.relation.fromId !== candidate.fromId) {
          issues.push(entityConflict(context.effects, effect, 'relation.invalid-endpoints', result.ok ? 'Symmetric relation endpoints are not in canonical order' : result.message));
        }
      }
    }
    if (effect.target.kind === 'element-patch' && candidate.sourceNodeId === null && candidate.sourceBlockId !== null && candidate.sourceBlockId !== undefined) {
      issues.push(entityConflict(context.effects, effect, 'element-patch.invalid-anchor', 'sourceBlockId requires sourceNodeId'));
    }
    if (effect.target.kind === 'comment') {
      const noTarget = candidate.targetKind === null && candidate.targetId === null && candidate.targetBlockId === null;
      const anchored = typeof candidate.targetKind === 'string' && typeof candidate.targetId === 'string';
      if (!noTarget && !anchored) issues.push(entityConflict(context.effects, effect, 'comment.invalid-anchor', 'Comment target fields must be all absent or identify a structural entity or material'));
    }
    if (effect.target.kind === 'kv-entry') {
      const key = `${candidate.ownerKind}:${candidate.namespace}`;
      if (!['project:facts', 'project:storyline-template', 'storyline:facts', 'element-category:element-template', 'element:facts'].includes(key)) {
        issues.push(entityConflict(context.effects, effect, 'kv.invalid-owner', `Unsupported KV owner namespace ${key}`));
      }
    }
    if (effect.target.kind === 'node') {
      const validatesBookOrder =
        currentLifecycleChanged ||
        currentFields.has('kind') ||
        currentFields.has('bookOrder');
      const validatesDriftGroup =
        currentLifecycleChanged ||
        currentFields.has('kind') ||
        currentFields.has('driftGroupId');
      if (
        validatesBookOrder &&
        candidate.kind === 'chapter' &&
        !FINITE_NUMBER(candidate.bookOrder)
      ) {
        issues.push(entityConflict(context.effects, effect, 'node.chapter-missing-book-order', 'Chapter nodes require a finite authored bookOrder'));
      }
      if (
        validatesBookOrder &&
        candidate.kind === 'drift' &&
        candidate.bookOrder !== null &&
        candidate.bookOrder !== undefined
      ) {
        issues.push(entityConflict(context.effects, effect, 'node.drift-has-book-order', 'Drift nodes cannot have a bookOrder'));
      }
      if (
        validatesDriftGroup &&
        candidate.kind === 'chapter' &&
        candidate.driftGroupId !== null &&
        candidate.driftGroupId !== undefined
      ) {
        issues.push(entityConflict(context.effects, effect, 'node.chapter-has-drift-group', 'Chapter nodes cannot belong to drift groups'));
      }
      if (validatesDriftGroup && typeof candidate.driftGroupId === 'string') {
        const groupExists = Boolean(candidateRecord(context.effects, 'drift-group', candidate.driftGroupId)) ||
          (await context.tx.select({ id: DriftGroupTable.id }).from(DriftGroupTable).where(and(eq(DriftGroupTable.id, candidate.driftGroupId), eq(DriftGroupTable.projectId, context.changeSet.projectId))).limit(1)).length === 1;
        if (!groupExists) issues.push(entityConflict(context.effects, effect, 'node.missing-drift-group', 'Drift group does not exist in this project'));
      }
    }
    if (effect.target.kind === 'drift-group' && candidate.parentGroupId === effect.target.id) {
      issues.push(entityConflict(context.effects, effect, 'drift-group.self-parent', 'A drift group cannot parent itself'));
    }
    if (effect.target.kind === 'material-folder' && candidate.parentFolderId === effect.target.id) {
      issues.push(entityConflict(context.effects, effect, 'material-folder.self-parent', 'A material folder cannot parent itself'));
    }
    if ((effect.target.kind === 'book-act' || effect.target.kind === 'timeline-marker') && typeof candidate.driftNodeId === 'string') {
      const local = candidateRecord(context.effects, 'node', candidate.driftNodeId);
      const stored = await context.tx.select({ kind: BookNodeTable.kind }).from(BookNodeTable).where(and(eq(BookNodeTable.id, candidate.driftNodeId), eq(BookNodeTable.projectId, context.changeSet.projectId))).limit(1);
      if ((local?.kind ?? stored[0]?.kind) !== 'drift') {
        issues.push(entityConflict(context.effects, effect, `${effect.target.kind}.invalid-drift-binding`, 'Binding must reference a drift node in this project'));
      }
    }
  }

  const relationEffects = context.effects.filter((effect): effect is LifecycleEffect => effect.type === 'entity.lifecycle' && effect.target.kind === 'entity-relation' && effect.status === 'live');
  const semanticGroups = new Map<string, LifecycleEffect[]>();
  for (const effect of relationEffects) {
    const candidate = candidateRecord(context.effects, 'entity-relation', effect.target.id);
    if (!candidate) continue;
    const key = JSON.stringify([candidate.fromKind, candidate.fromId, candidate.toKind, candidate.toId, candidate.relationTypeId]);
    const group = semanticGroups.get(key) ?? [];
    group.push(effect);
    semanticGroups.set(key, group);
  }
  for (const group of semanticGroups.values()) {
    group.sort((left, right) => compareUtf8Bytewise(left.target.id, right.target.id));
    for (const loser of group.slice(1)) {
      issues.push(conflict(loser, 'relation.semantic-duplicate', `Relation ${group[0].target.id} is the canonical semantic edge winner`, { winnerId: group[0].target.id }));
    }
  }
  const hasCurrentProseLifecycle = context.effects.some((effect) =>
    effect.type === 'entity.lifecycle' &&
    effect.status === 'live' &&
    !!effect.seed &&
    effect.source?.changeSetId === context.changeSet.changeSetId &&
    lifecycleProseEntityType(effect.target.kind) !== null,
  );
  if (!hasCurrentProseLifecycle) return issues;
  const currentEffectIds = new Set(
    context.effects
      .filter((effect) =>
        'source' in effect &&
        effect.source?.changeSetId === context.changeSet.changeSetId,
      )
      .map(({ effectId }) => effectId),
  );
  return issues.map((issue) =>
    issue.blockedEffectIds?.some((effectId) => currentEffectIds.has(effectId))
      ? { ...issue, blockedEffectIds: [...currentEffectIds] }
      : issue,
  );
}

/** Every entity whose domain rows an effect writes or depends on. */
function effectEntityIds(effect: ReducerEffect): readonly string[] {
  if (effect.type === 'set.member') return [effect.target.id, effect.memberId];
  if (effect.type === 'order.position') return [effect.target.id, effect.entityId];
  if (effect.type === 'asset.bind' || effect.type === 'asset.unbind') {
    const parsed = parseProjectAssetMutationV1({ action: effect.type, target: effect.target, payload: effect.payload });
    return parsed.ok ? [effect.target.id, parsed.value.payload.owner.id] : [effect.target.id];
  }
  return [effect.target.id];
}

interface MaterializationScope {
  readonly includes: (effect: ReducerEffect) => boolean;
  readonly kvOwnerIds: ReadonlySet<string>;
}

/**
 * Which effects must be re-materialized after `changed` effects. Rows are
 * converged per entity: a lifecycle upsert resets an entity row from its seed,
 * so every effect of a dirty entity is re-applied in the usual phase order.
 * Dependent rows share the entity ID (node content, primary storyline,
 * aliases, chapter order) or are covered explicitly: order ranks per list and
 * KV projections per owner. Effects of other entities are unchanged since
 * they were last materialized, so their rows already hold this projection.
 */
async function materializationScope(
  context: SyncDomainMaterializationContext,
  changed: ReadonlySet<string>,
): Promise<MaterializationScope> {
  const dirty = new Set<string>();
  for (const effect of context.effects) {
    if (changed.has(effect.effectId)) for (const id of effectEntityIds(effect)) dirty.add(id);
  }
  // A cascade child that did not land while its parent row was absent lands
  // once the parent does (a comment restored from the trash, or a parent that
  // arrives after its child), as on a full re-materialization. Children whose
  // row is present are left as they are.
  const waiting = new Map<string, string[]>();
  for (const effect of context.effects) {
    const parentId = cascadeParentId(effect);
    if (parentId === null || !dirty.has(parentId) || dirty.has(effect.target.id)) continue;
    const ids = waiting.get(effect.target.kind);
    if (ids) ids.push(effect.target.id);
    else waiting.set(effect.target.kind, [effect.target.id]);
  }
  for (const [kind, ids] of waiting) {
    for (let offset = 0; offset < ids.length; offset += 500) {
      const batch = ids.slice(offset, offset + 500);
      const rows = kind === 'comment-action'
        ? await context.tx.select({ id: CommentActionTable.id }).from(CommentActionTable).where(inArray(CommentActionTable.id, batch))
        : await context.tx.select({ id: ElementPatchTable.id }).from(ElementPatchTable).where(inArray(ElementPatchTable.id, batch));
      const present = new Set(rows.map(({ id }) => id));
      for (const id of batch) if (!present.has(id)) dirty.add(id);
    }
  }
  const touches = (effect: ReducerEffect) => effectEntityIds(effect).some((id) => dirty.has(id));
  const listKey = (effect: OrderEffect) => JSON.stringify([effect.target.kind, effect.scope]);
  const lists = new Set<string>();
  const kvEntryIds = new Set<string>();
  for (const effect of context.effects) {
    if (!touches(effect)) continue;
    if (effect.type === 'order.position') lists.add(listKey(effect));
    if (effect.target.kind === 'kv-entry') kvEntryIds.add(effect.target.id);
  }
  // A recreated owner row needs its projection; a changed entry changes its
  // owner's. Stored rows name the owner even after a purge removes the seed.
  const kvOwnerIds = new Set(dirty);
  for (const id of kvEntryIds) {
    const owner = candidateRecord(context.effects, 'kv-entry', id)?.ownerId;
    if (typeof owner === 'string') kvOwnerIds.add(owner);
  }
  const entries = [...kvEntryIds];
  for (let offset = 0; offset < entries.length; offset += 500) {
    const rows = await context.tx
      .select({ ownerId: EntityKvEntryTable.ownerId })
      .from(EntityKvEntryTable)
      .where(inArray(EntityKvEntryTable.id, entries.slice(offset, offset + 500)));
    for (const row of rows) kvOwnerIds.add(row.ownerId);
  }
  return {
    includes: (effect) => touches(effect) || (effect.type === 'order.position' && lists.has(listKey(effect))),
    kvOwnerIds,
  };
}

export function createProductionSyncDomainMaterializationKernel(): SyncDomainMaterializationKernel {
  return {
    externallyMaterializedActions: EXTERNAL_ACTIONS,
    validate: validateNamedInvariants,
    async materializeDerived(context) {
      if (context.origin !== 'local') return;
      const orderEffects = context.effects.filter(
        (effect): effect is OrderEffect => effect.type === 'order.position',
      );
      const currentOrderChanged =
        orderEffects.some(
          (effect) => effect.source?.changeSetId === context.changeSet.changeSetId,
        ) ||
        context.effects.some((lifecycle) => {
          if (
            lifecycle.type !== 'entity.lifecycle' ||
            lifecycle.source?.changeSetId !== context.changeSet.changeSetId
          ) return false;
          const orderKind = lifecycle.target.kind;
          return orderEffects.some(
            (effect) =>
              effect.target.kind === orderKind &&
              effect.entityId === lifecycle.target.id,
          );
        });
      if (!currentOrderChanged) return;
      // A move can change scope, so the reduced state no longer contains its
      // old ownerId. Rebuild every live order projection instead of trying to
      // infer the departed scope from numeric columns. This is deterministic,
      // local-only work and never emits another change-set.
      for (const effect of orderEffects) {
        if (effect.materialize) await materializeOrder(context, effect);
      }
    },
    async materialize(context) {
      if (context.origin !== 'remote') return;
      const materializable = context.effects.filter((effect) => effect.materialize);
      // Without a previous projection, converge every row to the full one.
      const scope = context.changedEffectIds
        ? await materializationScope(context, context.changedEffectIds)
        : null;
      const effects = scope ? materializable.filter(scope.includes) : materializable;
      const affectedGridNodeIds = await collectAffectedGridNodeIds(
        context,
        scope ? context.effects.filter(scope.includes) : context.effects,
      );
      const lifecycles = effects.filter(
        (effect): effect is LifecycleEffect => effect.type === 'entity.lifecycle' && effect.status === 'live',
      );
      // Effect-id order puts an element before its category and a patch before
      // its source node; a target must land first for the reference to stay,
      // and a parent first for its cascade children to land at all.
      const live = [0, 1, 2].flatMap((rank) =>
        lifecycles.filter((effect) => lifecycleLandingRank(effect.target.kind) === rank),
      );
      for (const effect of live) {
        if (!effect.target.kind.startsWith('plot-grid-')) await upsertLifecycleLive(context, effect);
      }
      // A plot grid's document arrives as its size tuple, and effect-id order
      // puts cells before their columns and rows: each parent lands first.
      for (const effect of effects) {
        if (isPlotGridSize(effect)) await materializeTuple(context, effect);
      }
      for (const effect of live) {
        if (effect.target.kind === 'plot-grid-row' || effect.target.kind === 'plot-grid-column') await upsertLifecycleLive(context, effect);
      }
      for (const effect of live) {
        if (effect.target.kind === 'plot-grid-cell') await upsertLifecycleLive(context, effect);
      }
      for (const effect of effects) {
        if (effect.type === 'set.member') await materializeSet(context, effect);
      }
      // Membership rows must exist before the independent primary register is
      // projected, regardless of deterministic effect-id ordering.
      for (const effect of effects) {
        if (effect.type === 'field.set') await materializeField(context, effect);
        else if (effect.type === 'tuple.set' && !isPlotGridSize(effect)) await materializeTuple(context, effect);
        else if (effect.type === 'order.position') await materializeOrder(context, effect);
        else if (effect.type === 'yjs.update') await materializeYjsUpdate(context, effect);
        else if (effect.type === 'asset.bind') {
          const parsed = parseProjectAssetMutationV1({ action: effect.type, target: effect.target, payload: effect.payload });
          if (parsed.ok && parsed.value.action === 'asset.bind') await materializeAssetBind(context, effect, parsed.value.payload);
        } else if (effect.type === 'sync-generation.purge') {
          await deleteProjectDataInTransaction(context.tx, context.changeSet.projectId);
          await context.tx.update(SyncProviderBindingTable).set({ state: 'purged', updatedAt: winningIso(effect) }).where(eq(SyncProviderBindingTable.syncGenerationId, context.changeSet.syncGenerationId));
          await context.tx.update(SyncGenerationTable).set({ projectId: null, status: 'purged', purgedAt: winningIso(effect), updatedAt: winningIso(effect) }).where(eq(SyncGenerationTable.syncGenerationId, context.changeSet.syncGenerationId));
        }
      }
      for (const effect of effects) {
        if (effect.type !== 'entity.lifecycle') continue;
        if (effect.status === 'purged') await purgeEntity(context, effect);
        else if (effect.status === 'trashed') {
          const synthetic: FieldEffect = { ...effect, type: 'field.set', field: 'deletedAt', value: winningIso(effect), order: effect.order!, source: effect.source! };
          if (FIELD_POLICY[effect.target.kind]?.deletedAt) {
            await materializeField(context, synthetic);
          } else {
            // Some authored rows (including comments/actions, element patches,
            // relations and relation types) do not carry a domain deletedAt
            // projection. Their reducer
            // lifecycle still remains `trashed`, so a later incarnation can
            // restore the same logical ID from its full seed; only the SQLite
            // domain projection is removed here.
            await purgeEntity(context, effect);
          }
        }
      }
      // An unbind also materializes for an owner trashed or purged at its
      // incarnation. An image or PDF material row cannot drop its asset
      // (library_item_payload_check), so the owner row goes before the asset
      // metadata, matching the local deletion order.
      for (const effect of effects) {
        if (effect.type !== 'asset.unbind') continue;
        const parsed = parseProjectAssetMutationV1({ action: effect.type, target: effect.target, payload: effect.payload });
        if (parsed.ok && parsed.value.action === 'asset.unbind') await unbindAssetOwner(context, effect.target.id, parsed.value.payload.owner);
      }
      if (effects.length > 0 || (scope?.kvOwnerIds.size ?? 0) > 0) {
        await rebuildNormalizedProjections(context, materializable, effects, affectedGridNodeIds, scope?.kvOwnerIds ?? null);
      }
    },
  };
}

export const productionSyncDomainMaterializationKernel =
  createProductionSyncDomainMaterializationKernel();

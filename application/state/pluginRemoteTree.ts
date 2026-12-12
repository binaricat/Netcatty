import { RemoteReceiver } from '@remote-dom/core/receivers';
import { validatePluginMutationBatch, validatePluginRemoteTree } from '@/domain/pluginRemoteTreePolicy.cjs';

type WireNode = { id: string; type: 3 | 8; data: string } | {
  id: string; type: 1; element: string; attributes: Record<string, string>; children: WireNode[];
};
type WireTree = { children: WireNode[] };

const validatedTrees = new WeakSet<object>();

export function isValidatedPluginRemoteTree(tree: unknown): boolean {
  return Boolean(tree && typeof tree === 'object' && validatedTrees.has(tree));
}

export function isDuplicatePluginViewNodeError(error: unknown): error is TypeError {
  return error instanceof TypeError && error.message === 'Duplicate view node';
}

function withUniqueViewIds(tree: WireTree): WireTree {
  let n = 0;
  const rewrite = (node: WireNode): WireNode => {
    const id = `n${n++}`;
    if (node.type === 3 || node.type === 8) return { id, type: node.type, data: node.data };
    return { id, type: 1, element: node.element, attributes: node.attributes, children: node.children.map(rewrite) };
  };
  return { children: tree.children.map(rewrite) };
}

/** If a projected tree has duplicate IDs, still hard-fail when other policy violations exist. */
export function assertDuplicateOnlyPluginRemoteTree(tree: WireTree): void {
  validatePluginRemoteTree(withUniqueViewIds(tree));
}

type WorkingNode = {
  id: string;
  parentId: string | null;
  children: WorkingNode[];
};

type RewriteDetach = {
  parentId: string;
  index: number;
  id: string;
};

function collectSubtreeIds(node: WireNode, out: string[] = []): string[] {
  out.push(node.id);
  if (node.type === 1) {
    for (const child of node.children) collectSubtreeIds(child, out);
  }
  return out;
}

function buildWorkingNode(node: WireNode, parentId: string, nodes: Map<string, WorkingNode>): WorkingNode {
  const working: WorkingNode = { id: node.id, parentId, children: [] };
  nodes.set(node.id, working);
  if (node.type === 1) {
    for (const child of node.children) {
      working.children.push(buildWorkingNode(child, node.id, nodes));
    }
  }
  return working;
}

function detachWorkingSubtree(node: WorkingNode, nodes: Map<string, WorkingNode>): void {
  nodes.delete(node.id);
  node.parentId = null;
  for (const child of node.children) detachWorkingSubtree(child, nodes);
}

function hasAncestorInSet(startId: string, ids: Set<string>, nodes: Map<string, WorkingNode>): boolean {
  let cursor: string | null = startId;
  while (cursor !== null) {
    if (ids.has(cursor)) return true;
    cursor = nodes.get(cursor)?.parentId ?? null;
  }
  return false;
}

/**
 * Normalizes a duplicate-only mutation batch so inserts referencing IDs already
 * attached in the tree first emit explicit removals from their previous parents.
 * Returns null if an insert would detach its own destination parent (cycle).
 */
function rewriteDuplicateInsertBatch(current: WireTree, batch: unknown[][]): unknown[][] | null {
  const root: WorkingNode = { id: '~', parentId: null, children: [] };
  const nodes = new Map<string, WorkingNode>([['~', root]]);
  for (const child of current.children) {
    root.children.push(buildWorkingNode(child, '~', nodes));
  }

  const rewritten: unknown[][] = [];
  const rewriteDetaches: RewriteDetach[] = [];
  for (const record of batch) {
    const type = record[0];
    if (type === 0) {
      const parentId = record[1] as string;
      const node = record[2] as WireNode;
      let insertIndex = record[3] as number;
      const parent = nodes.get(parentId);
      if (!parent) {
        // Detached parent: RemoteReceiver drops this insert as a no-op.
        rewritten.push(record);
        continue;
      }

      const subtreeIds = collectSubtreeIds(node);
      if (hasAncestorInSet(parentId, new Set(subtreeIds), nodes)) {
        return null;
      }

      for (const existingId of subtreeIds) {
        const existing = nodes.get(existingId);
        if (!existing || existing.parentId === null) continue;
        const oldParent = nodes.get(existing.parentId);
        if (!oldParent) continue;
        const oldIndex = oldParent.children.indexOf(existing);
        if (oldIndex < 0) continue;

        rewritten.push([1, oldParent.id, oldIndex]);
        rewriteDetaches.push({ parentId: oldParent.id, index: oldIndex, id: existing.id });
        oldParent.children.splice(oldIndex, 1);
        detachWorkingSubtree(existing, nodes);

        if (oldParent.id === parentId) {
          if (oldIndex < insertIndex) {
            insertIndex -= 1;
          } else if (existing.id !== node.id && oldIndex > insertIndex) {
            insertIndex = oldIndex;
          }
        }
      }

      rewritten.push(insertIndex === record[3] ? record : [0, parentId, node, insertIndex]);
      const inserted = buildWorkingNode(node, parentId, nodes);
      if (insertIndex >= parent.children.length) {
        parent.children.push(inserted);
      } else {
        parent.children.splice(insertIndex, 0, inserted);
      }
    } else if (type === 1) {
      const parentId = record[1] as string;
      const removeIndex = record[2] as number;
      const exactMatchIndex = rewriteDetaches.findIndex(
        (detach) => detach.parentId === parentId && detach.index === removeIndex,
      );
      if (exactMatchIndex !== -1) {
        rewriteDetaches.splice(exactMatchIndex, 1);
        continue;
      }

      let smallerCount = 0;
      for (const detach of rewriteDetaches) {
        if (detach.parentId === parentId && detach.index < removeIndex) {
          smallerCount += 1;
        }
      }
      const remappedIndex = removeIndex - smallerCount;
      const parent = nodes.get(parentId);
      if (!parent) {
        if (smallerCount === 0) rewritten.push(record);
        continue;
      }
      if (remappedIndex < 0 || remappedIndex >= parent.children.length) {
        continue;
      }
      rewritten.push(remappedIndex === removeIndex ? record : [1, parentId, remappedIndex]);
      const [removed] = parent.children.splice(remappedIndex, 1);
      if (removed) detachWorkingSubtree(removed, nodes);
      for (const detach of rewriteDetaches) {
        if (detach.parentId === parentId && detach.index > removeIndex) {
          detach.index -= 1;
        }
      }
    } else {
      rewritten.push(record);
    }
  }

  return rewritten;
}

/** Data-only staging area: untrusted changes are never applied directly to the host DOM. */
export function createPluginRemoteTree() {
  const receiver = new RemoteReceiver();
  let current: WireTree = { children: [] };
  validatedTrees.add(current);
  let failed = false;
  const project = (node: unknown): WireNode => {
    const value = node as { id: string; type: number; data?: string; element?: string; attributes?: Record<string, string>; children?: unknown[] };
    if (value.type === 3 || value.type === 8) return { id: value.id, type: value.type, data: value.data ?? '' };
    return { id: value.id, type: 1, element: value.element ?? '', attributes: Object.fromEntries(Object.entries(value.attributes ?? {}).filter(([, attribute]) => attribute !== null)), children: (value.children ?? []).map(project) };
  };
  const applyToScratch = (records: unknown[][]): WireTree => {
    const scratch = new RemoteReceiver();
    if (current.children.length > 0) {
      scratch.connection.mutate(
        current.children.map((child, index) => [0, '~', child, index]) as unknown as Parameters<typeof scratch.connection.mutate>[0],
      );
    }
    scratch.connection.mutate(records as unknown as Parameters<typeof scratch.connection.mutate>[0]);
    return { children: scratch.root.children.map(project) };
  };
  return {
    apply(input: unknown): WireTree {
      if (failed) throw new Error('Plugin view has been closed after an invalid update');
      try {
        validatePluginMutationBatch(input);
        // Ordinary DOM attribute mutations do not specify a channel. RemoteReceiver
        // defaults those to properties, so explicitly mark them as attributes.
        const batch = (input as unknown[][]).map((record) => record[0] === 3 && record.length === 4 ? [...record, 2] : record);
        let appliedBatch = batch;
        let next = applyToScratch(batch);
        try {
          validatePluginRemoteTree(next);
        } catch (error) {
          if (!isDuplicatePluginViewNodeError(error)) throw error;
          assertDuplicateOnlyPluginRemoteTree(next);
          const rewritten = rewriteDuplicateInsertBatch(current, batch);
          if (!rewritten) throw error;
          const rewrittenNext = applyToScratch(rewritten);
          try {
            validatePluginRemoteTree(rewrittenNext);
          } catch (rewrittenError) {
            if (isDuplicatePluginViewNodeError(rewrittenError)) assertDuplicateOnlyPluginRemoteTree(rewrittenNext);
            throw rewrittenError;
          }
          appliedBatch = rewritten;
          next = rewrittenNext;
        }
        receiver.connection.mutate(appliedBatch as unknown as Parameters<typeof receiver.connection.mutate>[0]);
        validatedTrees.add(next);
        current = next;
        return next;
      } catch (error) {
        if (!isDuplicatePluginViewNodeError(error)) {
          failed = true;
          current = { children: [] };
          validatedTrees.add(current);
        }
        throw error;
      }
    },
    snapshot(): WireTree { return current; },
    isFailed(): boolean { return failed; },
  };
}

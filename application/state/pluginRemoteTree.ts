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
  return {
    apply(input: unknown): WireTree {
      if (failed) throw new Error('Plugin view has been closed after an invalid update');
      try {
        validatePluginMutationBatch(input);
        // Ordinary DOM attribute mutations do not specify a channel. RemoteReceiver
        // defaults those to properties, so explicitly mark them as attributes.
        const batch = (input as unknown[][]).map((record) => record[0] === 3 && record.length === 4 ? [...record, 2] : record);
        const scratch = new RemoteReceiver();
        if (current.children.length > 0) {
          scratch.connection.mutate(
            current.children.map((child, index) => [0, '~', child, index]) as unknown as Parameters<typeof scratch.connection.mutate>[0],
          );
        }
        scratch.connection.mutate(batch as unknown as Parameters<typeof scratch.connection.mutate>[0]);
        const next = { children: scratch.root.children.map(project) };
        try {
          validatePluginRemoteTree(next);
        } catch (error) {
          if (isDuplicatePluginViewNodeError(error)) assertDuplicateOnlyPluginRemoteTree(next);
          throw error;
        }
        receiver.connection.mutate(batch as unknown as Parameters<typeof receiver.connection.mutate>[0]);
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

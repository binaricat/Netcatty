export type TerminalFileDropTarget = {
  /** Call it inside the drop event. authorize runs at once, and nothing is sent before it resolves. */
  drop(dataTransfer: DataTransfer, authorize: () => Promise<void>): void;
};

const targets = new Map<string, TerminalFileDropTarget>();

/** Let other host surfaces hand dropped files to a visible terminal. */
export function registerTerminalFileDropTarget(sessionId: string, target: TerminalFileDropTarget): () => void {
  targets.set(sessionId, target);
  return () => {
    if (targets.get(sessionId) === target) targets.delete(sessionId);
  };
}

export function getTerminalFileDropTarget(sessionId: string): TerminalFileDropTarget | undefined {
  return targets.get(sessionId);
}

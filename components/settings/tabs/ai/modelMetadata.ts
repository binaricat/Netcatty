import { sanitizeContextWindow } from "../../../../domain/aiContextWindow";

export { parseFetchedModels } from "../../../../infrastructure/ai/discoveredModelMetadata";

export function mergeModelContextWindow(
  current: Record<string, number> | undefined,
  modelId: string,
  contextWindow: number | undefined,
): Record<string, number> | undefined {
  const sanitized = sanitizeContextWindow(contextWindow);
  if (!modelId || sanitized == null) return current;
  return { ...(current ?? {}), [modelId]: sanitized };
}

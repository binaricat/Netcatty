import { asSchema, type Tool } from 'ai';

/**
 * Resolve the descriptions and JSON schemas the AI SDK sends to the model.
 * Context estimates must include these definitions, not only the tool names.
 */
export async function resolveToolDefinitionsForBudget(
  tools: Record<string, Tool>,
): Promise<unknown[]> {
  const definitions = await Promise.all(Object.entries(tools).map(async ([name, entry]) => {
    if (entry.type === 'provider') {
      return {
        type: entry.type,
        name,
        id: entry.id,
        args: entry.args,
      };
    }

    return {
      type: 'function',
      name,
      description: typeof entry.description === 'string' ? entry.description : undefined,
      inputSchema: await asSchema(entry.inputSchema).jsonSchema,
      ...(entry.inputExamples != null ? { inputExamples: entry.inputExamples } : {}),
      ...(entry.strict != null ? { strict: entry.strict } : {}),
      ...(entry.providerOptions != null ? { providerOptions: entry.providerOptions } : {}),
    };
  }));

  return definitions;
}

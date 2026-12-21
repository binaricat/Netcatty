export interface TitleModelObservation {
  phase: 'provider-sync' | 'prepare' | 'no-input' | 'model' | 'response' | 'apply';
  finishReason?: string;
  hasVisibleText?: boolean;
  usableTitle?: boolean;
  attempt?: number;
  maxOutputTokens?: number;
  estimatedInputTokens?: number;
  inputTokens?: number;
  prepareMs?: number;
  modelMs?: number;
}

export type ObserveTitleModel = (observation: TitleModelObservation) => void;

export type TitleDiagnosticEvent = { batchId: string } & (
  | { event: 'batch-start'; total: number; concurrency: number }
  | { event: 'item-start'; index: number; active: number }
  | ({ event: 'item-result'; index: number; active: number; durationMs: number;
       state: 'updated' | 'unchanged' | 'skipped' | 'failed'; reason?: string; statusCode?: number } & Partial<TitleModelObservation>)
  | { event: 'batch-end'; total: number; durationMs: number }
);

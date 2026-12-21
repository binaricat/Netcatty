export const TOOL_OUTPUT_READ_MAX_CHARS: number;

export interface ToolOutputReadOptions {
  mode?: 'head' | 'tail' | 'full' | 'range' | 'search';
  maxChars?: number;
  offset?: number;
  query?: string;
}

export interface ToolOutputChunk {
  mode: NonNullable<ToolOutputReadOptions['mode']>;
  content: string;
  totalChars: number;
  startOffset: number;
  endOffset: number;
  nextOffset: number;
  hasMore: boolean;
  error?: string;
  matchOffsets?: number[];
}

export function readToolOutputChunk(content: string, request: ToolOutputReadOptions): ToolOutputChunk;

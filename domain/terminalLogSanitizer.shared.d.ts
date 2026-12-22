interface ReplayAnsiSegment {
  text: string;
  screenBoundary: boolean;
}

interface SharedTerminalTextRendererOptions {
  alternateScreenActive?: boolean;
  preserveClearedScreens?: boolean;
  maxBufferedLines?: number;
  maxBufferedCells?: number;
}

interface ReplaySgrTracker {
  apply(params: string): void;
  hasActiveStyle(): boolean;
  toAnsiSgr(): string;
  reset(): void;
}

interface SharedTerminalTextRenderer {
  feed(input: string, timestamp?: number): void;
  finish(): string;
  getBufferedCellCount(): number;
  getBufferedLineCount(): number;
  drainReplayAnsi(options?: {
    maxBufferedLines?: number;
    maxBufferedCells?: number;
  }): ReplayAnsiSegment[];
  finishReplayAnsi(): string;
  toString(options?: {
    includePendingClearedScreen?: boolean;
    formatLine?: (line: string, timestamp?: number) => string;
  }): string;
  toHtmlContent(options?: {
    includePendingClearedScreen?: boolean;
    formatLine?: (line: string, timestamp?: number) => string;
  }): string;
}

declare module "./terminalLogSanitizer.shared.cjs" {
  export function createTerminalTextRenderer(
    options?: SharedTerminalTextRendererOptions,
  ): SharedTerminalTextRenderer;
  export function createReplaySgrTracker(): ReplaySgrTracker;
  export function terminalDataToPlainText(terminalData: string): string;
  export function terminalDataToHtmlContent(terminalData: string): string;
}

declare module "@/domain/terminalLogSanitizer.shared.cjs" {
  export function createTerminalTextRenderer(
    options?: SharedTerminalTextRendererOptions,
  ): SharedTerminalTextRenderer;
  export function createReplaySgrTracker(): ReplaySgrTracker;
  export function terminalDataToPlainText(terminalData: string): string;
  export function terminalDataToHtmlContent(terminalData: string): string;
}

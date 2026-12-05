interface ReplayAnsiSegment {
  text: string;
  screenBoundary: boolean;
}

interface SharedTerminalTextRendererOptions {
  alternateScreenActive?: boolean;
}

interface SharedTerminalTextRenderer {
  feed(input: string, timestamp?: number): void;
  finish(): string;
  drainReplayAnsi(options?: { maxBufferedLines?: number }): ReplayAnsiSegment[];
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
  export function terminalDataToPlainText(terminalData: string): string;
  export function terminalDataToHtmlContent(terminalData: string): string;
}

declare module "@/domain/terminalLogSanitizer.shared.cjs" {
  export function createTerminalTextRenderer(
    options?: SharedTerminalTextRendererOptions,
  ): SharedTerminalTextRenderer;
  export function terminalDataToPlainText(terminalData: string): string;
  export function terminalDataToHtmlContent(terminalData: string): string;
}

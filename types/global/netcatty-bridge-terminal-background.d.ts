declare global {
  interface NetcattyTerminalBackgroundSelection {
    dataUrl: string;
  }

  interface NetcattyTerminalBackgroundLoadResult {
    status: "ready" | "missing" | "error";
    dataUrl?: string;
    error?: string;
  }

  interface NetcattyBridge {
    terminalBackgroundSelectImage?(title?: string): Promise<NetcattyTerminalBackgroundSelection | null>;
    terminalBackgroundSaveImage?(payload: {
      dataUrl: string;
      previousFileName?: string | null;
    }): Promise<{ fileName: string } | null>;
    terminalBackgroundLoadImage?(fileName: string): Promise<NetcattyTerminalBackgroundLoadResult>;
    terminalBackgroundClearImage?(fileName: string): Promise<{ success: boolean }>;
  }
}

export {};

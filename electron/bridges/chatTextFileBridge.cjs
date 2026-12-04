"use strict";

const { writeFile } = require("node:fs/promises");
const { extname } = require("node:path");

function makeSaveChatTextFileHandler({ dialog, BrowserWindow, writeFile: write = writeFile }) {
  return async (event, input) => {
    if (!event?.senderFrame || event.senderFrame !== event.sender?.mainFrame) return { status: "invalid" };
    const { validateChatTextFile, chatTextFileExtension } = await import("../../domain/chatTextFile.shared.mjs");
    const file = validateChatTextFile(input);
    const owner = BrowserWindow?.fromWebContents?.(event.sender);
    if (!file || !owner || !dialog?.showSaveDialog) return { status: "invalid" };
    try {
      const extension = chatTextFileExtension(file.name);
      const { filePath, canceled } = await dialog.showSaveDialog(owner, {
        defaultPath: file.name,
        filters: [{ name: extension.toUpperCase(), extensions: [extension] }],
      });
      if (canceled || !filePath) return { status: "cancelled" };
      if (extname(filePath).slice(1).toLowerCase() !== extension) return { status: "invalid" };
      await write(filePath, file.content, { encoding: "utf8", flag: "wx" });
      return { status: "saved" };
    } catch (error) {
      return { status: error?.code === "EEXIST" ? "exists" : "failed" };
    }
  };
}

function registerChatTextFileHandlers(ipcMain, electronModule) {
  ipcMain.handle("netcatty:ai:save-chat-text-file", makeSaveChatTextFileHandler(electronModule));
}

module.exports = { makeSaveChatTextFileHandler, registerChatTextFileHandlers };

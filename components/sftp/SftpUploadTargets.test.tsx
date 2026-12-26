import assert from "node:assert/strict";
import test, { type TestContext } from "node:test";
import { createDomRenderer, dispatchDomEvent, installDomEnvironment } from "../test-support/renderReactDom";
import { act, type ComponentProps, type DragEvent, type ReactNode } from "react";
import { createEmptyPane } from "../../application/state/sftp/types";
import type { SftpFileEntry } from "../../types";
import en from "../../application/i18n/locales/en";
import es from "../../application/i18n/locales/es";
import ru from "../../application/i18n/locales/ru";
import zhCN from "../../application/i18n/locales/zh-CN";
import zhTW from "../../application/i18n/locales/zh-TW";
import ar from "../../application/i18n/locales/ar";

function installDom() {
  const env = installDomEnvironment();
  const win = env.window;
  const previous = new Map<string, PropertyDescriptor | undefined>();
  const set = (key: string, value: unknown) => {
    previous.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, {
      configurable: true,
      writable: true,
      value,
    });
  };

  class ResizeObserverStub {
    observe() {}
    unobserve() {}
    disconnect() {}
  }

  if (!win.HTMLElement.prototype.scrollIntoView) {
    Object.defineProperty(win.HTMLElement.prototype, "scrollIntoView", {
      configurable: true,
      writable: true,
      value: () => {},
    });
  }

  set("HTMLInputElement", win.HTMLInputElement);
  set("HTMLTextAreaElement", win.HTMLTextAreaElement);
  set("Element", win.Element);
  set("SVGElement", win.SVGElement);
  set("DOMRect", win.DOMRect);
  set("NodeFilter", win.NodeFilter);
  set("MutationObserver", win.MutationObserver);
  set("StorageEvent", win.StorageEvent);
  set("localStorage", win.localStorage);
  set("sessionStorage", win.sessionStorage);
  win.requestAnimationFrame = (callback) => win.setTimeout(() => callback(performance.now()), 0);
  win.cancelAnimationFrame = win.clearTimeout.bind(win);
  set("requestAnimationFrame", win.requestAnimationFrame);
  set("cancelAnimationFrame", win.cancelAnimationFrame);
  set("ResizeObserver", ResizeObserverStub);

  return {
    ...env,
    cleanup() {
      for (const [key, desc] of previous) {
        if (desc) Object.defineProperty(globalThis, key, desc);
        else Reflect.deleteProperty(globalThis, key);
      }
      env.cleanup();
    },
  };
}

const makeEntry = (name: string, type: SftpFileEntry["type"]): SftpFileEntry => ({
  name,
  type,
  size: type === "file" ? 12 : 0,
  sizeFormatted: type === "file" ? "12 B" : "--",
  lastModified: 0,
  lastModifiedFormatted: "--",
});

const baseSorting = {
  sortField: "name" as const,
  sortOrder: "asc" as const,
  directoriesFirst: true,
  columnWidths: { name: 50, modified: 24, size: 7, type: 9, owner: 10 },
  visibleColumns: { name: true, modified: false, size: false, type: false, owner: false },
  handleSort: () => {},
  handleResizeStart: () => {},
  toggleColumnVisibility: () => {},
  toggleDirectoriesFirst: () => {},
};

const translateEn = (key: string, params?: Record<string, unknown>) => {
  const template = (en as Record<string, string>)[key] ?? key;
  if (!params) return template;
  return template.replace(/\{(\w+)\}/g, (_, k) => String(params[k] ?? ""));
};
const noop = () => {};

async function setupUploadPane(t: TestContext) {
  const env = installDom();
  const renderer = await createDomRenderer(env.document);
  t.after(async () => {
    await renderer.unmount();
    await new Promise(resolve => setTimeout(resolve, 0));
    env.cleanup();
  });
  const { I18nProvider } = await import("../../application/i18n/I18nProvider.tsx");
  const { TooltipProvider } = await import("../ui/tooltip.tsx");
  const render = (node: ReactNode) => renderer.render(
    <I18nProvider locale="en"><TooltipProvider>{node}</TooltipProvider></I18nProvider>,
  );
  const openMenu = (row: Element) => dispatchDomEvent(row,
    new env.window.MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2 }),
  );
  const closeMenu = () => dispatchDomEvent(env.document,
    new env.window.KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
  );
  const items = () => Array.from(env.document.querySelectorAll<HTMLElement>('[role="menuitem"]'));
  const menuLabels = () => items().map(item => item.textContent?.trim() ?? "");
  const menuItem = (label: string) => {
    const item = items().find(element => element.textContent?.trim() === label);
    assert.ok(item, `菜单中缺少 ${label}，实际为 ${menuLabels().join(", ")}`);
    return item;
  };
  const clickItem = (label: string) => act(async () => menuItem(label).click());
  const chooseFile = async () => {
    const input = env.document.querySelector<HTMLInputElement>('input[type="file"]');
    assert.ok(input);
    Object.defineProperty(input, "files", {
      configurable: true,
      value: [new env.window.File(["content"], "upload.txt")],
    });
    await dispatchDomEvent(input, new env.window.Event("change", { bubbles: true }));
  };
  return { env, render, openMenu, closeMenu, menuItem, menuLabels, clickItem, chooseFile };
}

function makePane(id: string, files: SftpFileEntry[], currentPath = "/", isLocal = false) {
  return {
    ...createEmptyPane(id),
    connection: {
      id: "conn-1", hostId: "host-1", hostLabel: "Linux", isLocal,
      status: "connected" as const, currentPath, homeDir: "/root",
    },
    files,
    selectedFiles: new Set<string>(),
  };
}

test("root '/' list view right-click on directory row offers unambiguous current-dir upload and explicit subfolder upload, and '..' opens current-dir menu", async (t) => {
  const { env, render, openMenu, closeMenu, menuItem, menuLabels, clickItem, chooseFile } = await setupUploadPane(t);
  const { SftpPaneFileList } = await import("./SftpPaneFileList.tsx");

  const folderUploadTargets: Array<string | undefined> = [];
  const fileUploadTargets: Array<string | undefined> = [];

  const renderList = async (
    currentPath: string,
    entries: SftpFileEntry[],
    extra?: Partial<ComponentProps<typeof SftpPaneFileList>>,
  ) => {
    const pane = makePane("pane-list-upload", entries, currentPath);
    await render(
      <SftpPaneFileList
        t={translateEn}
        pane={pane}
        side="left"
        isPaneFocused
        sorting={baseSorting}
        fileListRef={{ current: null }}
        handleFileListScroll={noop}
        shouldVirtualize={false}
        totalHeight={0}
        sortedDisplayFiles={entries}
        isDragOverPane={false}
        draggedFiles={null}
        onRefresh={noop}
        onNavigateTo={noop}
        onClearSelection={noop}
        setShowNewFolderDialog={noop}
        setShowNewFileDialog={noop}
        getNextUntitledName={() => "untitled"}
        setNewFileName={noop}
        setFileNameError={noop}
        dragOverEntry={null}
        handleRowSelect={noop}
        handleRowOpen={noop}
        handleFileDragStart={noop}
        onDragEnd={noop}
        handleEntryDragOver={noop}
        handleRowDragLeave={noop}
        handleEntryDrop={noop}
        onCopyToOtherPane={noop}
        onMoveEntriesToPath={async () => {}}
        onUploadExternalFileList={(_files, targetPath) => {
          fileUploadTargets.push(targetPath);
        }}
        onUploadExternalFolder={(targetPath) => {
          folderUploadTargets.push(targetPath);
        }}
        isLocal={false}
        openRenameDialog={noop}
        openDeleteConfirm={noop}
        rowHeight={28}
        visibleRows={[]}
        {...extra}
      />
    );
  };

  await renderList("/", [makeEntry("bin", "directory"), makeEntry("etc", "directory"), makeEntry("var", "directory")]);
  const etcRow = env.document.querySelector('[data-entry-name="etc"]');
  assert.ok(etcRow, "etc directory row should render");

  await openMenu(etcRow);
  assert.ok(!menuLabels().includes("Upload File(s) Here..."));
  assert.ok(menuLabels().includes('Upload to "etc"'));
  await clickItem("Upload File(s) to Current Directory...");
  await chooseFile();
  assert.deepEqual(fileUploadTargets, [undefined]);

  await openMenu(etcRow);
  await clickItem("Upload Folder to Current Directory...");
  assert.deepEqual(folderUploadTargets, [undefined]);

  await openMenu(etcRow);
  const subTrigger = menuItem('Upload to "etc"');
  await act(async () => {
    subTrigger.focus();
    subTrigger.dispatchEvent(new env.window.KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }));
  });
  await clickItem("Upload Folder...");
  assert.deepEqual(folderUploadTargets, [undefined, "/etc"]);

  await renderList("/", [makeEntry("swapfile", "file")]);
  const fileRow = env.document.querySelector('[data-entry-name="swapfile"]');
  assert.ok(fileRow);
  await openMenu(fileRow);
  const fileRowLabels = menuLabels();
  assert.ok(fileRowLabels.includes("Upload File(s)..."));
  assert.ok(fileRowLabels.includes("Upload Folder..."));
  assert.equal(fileRowLabels.some((l) => l.includes('Upload to "')), false);
  await closeMenu();

  await renderList("/var", [makeEntry("..", "directory"), makeEntry("log", "directory")]);
  const parentRow = env.document.querySelector('[data-entry-name=".."]');
  assert.ok(parentRow, ".. row should render");

  await openMenu(parentRow);
  await clickItem("Upload Folder...");
  assert.deepEqual(folderUploadTargets, [undefined, "/etc", undefined]);

  await renderList("/", [makeEntry("etc", "directory")], {
    isDragOverPane: true,
    draggedFiles: null,
    dragOverEntry: null,
  });
  let overlay = env.document.querySelector('[data-sftp-drop-overlay="true"]');
  assert.ok(overlay, "external OS drag should show drop overlay");
  assert.equal(overlay.getAttribute("data-drop-target-path"), "/");
  assert.match(overlay.textContent ?? "", /Drop files into \//);

  await renderList("/", [makeEntry("etc", "directory")], {
    isDragOverPane: true,
    draggedFiles: null,
    dragOverEntry: "etc",
  });
  overlay = env.document.querySelector('[data-sftp-drop-overlay="true"]');
  assert.ok(overlay, "hovering over directory during OS drag should show target pill");
  assert.equal(overlay.getAttribute("data-drop-target-path"), "/etc");
  assert.match(overlay.textContent ?? "", /Drop files into \/etc/);
});

test("SftpPaneToolbar exposes Upload action for remote panes targeting currentPath and hides it for local panes", async (t) => {
  const { env, render, chooseFile } = await setupUploadPane(t);
  const { SftpPaneToolbar } = await import("./SftpPaneToolbar.tsx");

  const folderUploadCalls: Array<string | undefined> = [];
  const fileUploadCalls: Array<{ count: number; targetPath: string | undefined }> = [];

  const renderToolbar = async (isLocal: boolean) => {
    const pane = makePane("pane-toolbar-upload", [makeEntry("etc", "directory")], "/", isLocal);
    await render(
      <SftpPaneToolbar
        t={translateEn}
        pane={pane}
        onNavigateTo={noop}
        onSetFilter={noop}
        onSetFilenameEncoding={noop}
        onRefresh={noop}
        showFilterBar={false}
        setShowFilterBar={noop}
        filterInputRef={{ current: null }}
        isEditingPath={false}
        editingPathValue=""
        setEditingPathValue={noop}
        setShowPathSuggestions={noop}
        showPathSuggestions={false}
        setPathSuggestionIndex={noop}
        pathSuggestions={[]}
        pathSuggestionIndex={-1}
        pathInputRef={{ current: null }}
        pathDropdownRef={{ current: null }}
        handlePathBlur={noop}
        handlePathKeyDown={noop}
        handlePathDoubleClick={noop}
        handlePathSubmit={noop}
        getNextUntitledName={() => "untitled"}
        setNewFileName={noop}
        setFileNameError={noop}
        setShowNewFileDialog={noop}
        setShowNewFolderDialog={noop}
        setNewFolderName={noop}
        bookmarks={[]}
        isCurrentPathBookmarked={false}
        onToggleBookmark={noop}
        onAddGlobalBookmark={noop}
        isCurrentPathGlobalBookmarked={false}
        onNavigateToBookmark={noop}
        onDeleteBookmark={noop}
        showHiddenFiles={false}
        onToggleShowHiddenFiles={noop}
        viewMode="list"
        onSetViewMode={noop}
        onUploadExternalFileList={(files, targetPath) => {
          fileUploadCalls.push({ count: files.length, targetPath });
        }}
        onUploadExternalFolder={(targetPath) => {
          folderUploadCalls.push(targetPath);
        }}
      />
    );
  };

  await renderToolbar(false);
  const uploadButton = env.document.querySelector<HTMLButtonElement>('button[aria-label="Upload"]');
  assert.ok(uploadButton, "remote SFTP toolbar should render an Upload button");

  const selectAction = async (label: string) => {
    await act(async () => uploadButton.click());
    const button = Array.from(env.document.querySelectorAll("button"))
      .find(item => item.textContent?.trim() === label);
    assert.ok(button, label);
    await act(async () => button.click());
  };

  await selectAction("Upload Folder...");
  assert.deepEqual(folderUploadCalls, [undefined]);

  const input = env.document.querySelector<HTMLInputElement>('input[type="file"]');
  assert.ok(input);
  const picker = t.mock.method(input, "click");
  await selectAction("Upload File(s)...");
  assert.equal(picker.mock.callCount(), 1);
  await chooseFile();
  assert.deepEqual(fileUploadCalls, [{ count: 1, targetPath: undefined }]);

  await renderToolbar(true);
  assert.equal(
    env.document.querySelector('button[aria-label="Upload"]'),
    null,
    "local pane toolbar must not show remote Upload button",
  );
});

test("TreeView empty-space right-click clears stale contextTarget, uploads to currentPath '/', and shows external OS drop overlay", async (t) => {
  const { env, render, openMenu, closeMenu, menuLabels, clickItem } = await setupUploadPane(t);
  const { SftpPaneTreeView } = await import("./SftpPaneTreeView.tsx");
  const { sftpTreeSelectionStore } = await import("../../application/state/sftp/sftpTreeSelectionStore.ts");

  const paneId = "pane-tree-upload";
  t.after(() => sftpTreeSelectionStore.clearPane(paneId));
  const folderUploadTargets: Array<string | undefined> = [];
  const externalDropTargets: Array<string | undefined> = [];
  const newFolderTargets: string[] = [];
  let clearDragCalls = 0;

  const renderTree = async (extra?: Partial<ComponentProps<typeof SftpPaneTreeView>>) => {
    const pane = makePane(paneId, [makeEntry("etc", "directory"), makeEntry("var", "directory")]);
    await render(
      <SftpPaneTreeView
        pane={pane}
        side="left"
        isPaneFocused
        onPrepareSelection={noop}
        onLoadChildren={async () => []}
        onMoveEntriesToPath={async () => {}}
        onNavigateUp={noop}
        onNavigateTo={noop}
        onRefresh={noop}
        onOpenEntry={noop}
        onDragStart={noop}
        onDragEnd={noop}
        openRenameDialog={noop}
        openDeleteConfirm={noop}
        onCopyToOtherPane={noop}
        onReceiveFromOtherPane={noop}
        draggedFiles={null}
        isDragOverPane={false}
        onClearPaneDragState={() => {
          clearDragCalls += 1;
        }}
        openNewFolderDialog={(targetPath) => {
          newFolderTargets.push(targetPath);
        }}
        openNewFileDialog={noop}
        onUploadExternalFiles={async (_dt, targetPath) => {
          externalDropTargets.push(targetPath);
        }}
        onUploadExternalFileList={async () => {}}
        onUploadExternalFolder={async (targetPath) => {
          folderUploadTargets.push(targetPath);
        }}
        sorting={baseSorting}
        reloadRequest={{ token: 0 }}
        {...extra}
      />
    );
  };

  await renderTree();

  const scrollContainer = env.document.querySelector<HTMLElement>('[tabindex="0"].overflow-y-auto');
  assert.ok(scrollContainer, "tree scroll container should exist");

  await openMenu(scrollContainer);
  assert.ok(menuLabels().includes("Upload Folder..."));
  assert.ok(!menuLabels().includes("Delete"));
  await clickItem("New Folder");
  assert.deepEqual(newFolderTargets, ["/"]);

  const etcRow = env.document.querySelector('[data-entry-name="etc"]');
  assert.ok(etcRow);
  await openMenu(etcRow);
  assert.ok(menuLabels().includes('Upload to "etc"'));
  assert.ok(menuLabels().includes("Upload Folder to Current Directory..."));
  await closeMenu();

  await openMenu(scrollContainer);
  assert.ok(!menuLabels().includes('Upload to "etc"'));
  assert.ok(!menuLabels().some(label => label.includes("Rename")));
  await clickItem("Upload Folder...");
  assert.deepEqual(folderUploadTargets, [undefined]);

  await renderTree({ isDragOverPane: true, draggedFiles: null });
  let overlay = env.document.querySelector('[data-sftp-drop-overlay="true"]');
  assert.ok(overlay, "TreeView should render drop overlay for external OS drag");
  assert.equal(overlay.getAttribute("data-drop-target-path"), "/");
  assert.match(overlay.textContent ?? "", /Drop files into \//);

  const etcTreeRow = env.document.querySelector('[data-entry-name="etc"]')!;
  const mockDropEvent = (type: "dragover" | "drop") => {
    const ev = new env.window.Event(type, { bubbles: true, cancelable: true });
    Object.defineProperty(ev, "dataTransfer", {
      value: {
        types: ["Files"],
        items: [],
        files: [new env.window.File(["x"], "x.txt")],
        dropEffect: "",
      },
    });
    return ev;
  };

  await act(async () => {
    etcTreeRow.dispatchEvent(mockDropEvent("dragover"));
  });
  overlay = env.document.querySelector('[data-sftp-drop-overlay="true"]');
  assert.ok(overlay, "hovering directory node during OS drag should show target pill");
  assert.equal(overlay.getAttribute("data-drop-target-path"), "/etc");
  assert.match(overlay.textContent ?? "", /Drop files into \/etc/);

  await act(async () => {
    etcTreeRow.dispatchEvent(mockDropEvent("drop"));
  });
  assert.deepEqual(externalDropTargets, ["/etc"]);
  assert.equal(clearDragCalls, 1, "dropping on a tree directory node must clear pane drag state");
});

test("useSftpPaneDragAndSelect accepts dataTransfer.files-only OS drops and tracks directory drag state", async (t) => {
  const { env, render } = await setupUploadPane(t);
  const { useSftpPaneDragAndSelect } = await import("./hooks/useSftpPaneDragAndSelect.ts");

  const uploaded: Array<{ fileCount: number; targetPath: string | undefined }> = [];
  const entries = [makeEntry("etc", "directory"), makeEntry("readme.txt", "file")];
  let hook!: ReturnType<typeof useSftpPaneDragAndSelect>;

  function Harness() {
    hook = useSftpPaneDragAndSelect({
      side: "left",
      pane: {
        id: "pane-dnd",
        selectedFiles: new Set<string>(),
        connection: { id: "conn-1", currentPath: "/", isLocal: false },
      },
      sortedDisplayFiles: entries,
      draggedFiles: null,
      onDragStart: () => {},
      onReceiveFromOtherPane: () => {},
      onMoveEntriesToPath: async () => {},
      onUploadExternalFiles: async (dt, targetPath) => {
        uploaded.push({ fileCount: dt.files.length, targetPath });
      },
      onOpenEntry: () => {},
      onRangeSelect: () => {},
      onToggleSelection: () => {},
    });
    return null;
  }

  await render(<Harness />);

  const mockFile = new env.window.File(["content"], "test.txt");
  const dropEvent = (types: string[]) => ({
    preventDefault() {},
    stopPropagation() {},
    dataTransfer: {
      types,
      items: [],
      files: [mockFile],
      dropEffect: "",
    },
  }) as unknown as DragEvent;
  const filesOnlyDropEvent = dropEvent(["Files"]);

  await act(async () => {
    hook.handlePaneDragOver(filesOnlyDropEvent);
  });
  assert.equal(hook.isDragOverPane, true);

  await act(async () => {
    await hook.handlePaneDrop(filesOnlyDropEvent);
  });
  assert.equal(hook.isDragOverPane, false);
  assert.deepEqual(uploaded, [{ fileCount: 1, targetPath: undefined }]);

  await act(async () => hook.handlePaneDrop(dropEvent([])));
  assert.deepEqual(uploaded, [
    { fileCount: 1, targetPath: undefined },
    { fileCount: 1, targetPath: undefined },
  ]);

  await act(async () => {
    hook.handleEntryDragOver(entries[0], filesOnlyDropEvent);
  });
  assert.equal(hook.isDragOverPane, true);
  assert.equal(hook.dragOverEntry, "etc");

  await act(async () => {
    await hook.handleEntryDrop(entries[0], filesOnlyDropEvent);
  });
  assert.equal(hook.isDragOverPane, false);
  assert.equal(hook.dragOverEntry, null);
  assert.deepEqual(uploaded.at(-1), { fileCount: 1, targetPath: "/etc" });
});

test("all 6 locales define translated labels and placeholders for new SFTP upload and drop-target keys", () => {
  const keys = [
    "sftp.context.uploadFilesToCurrentDir",
    "sftp.context.uploadFolderToCurrentDir",
    "sftp.context.uploadToFolder",
    "sftp.dropFilesToTarget",
  ] as const;
  const locales = { en, es, ru, "zh-CN": zhCN, "zh-TW": zhTW, ar } as Record<string, Record<string, string>>;

  for (const [locale, messages] of Object.entries(locales)) {
    for (const key of keys) {
      assert.ok(messages[key]?.trim(), `${locale} is missing ${key}`);
      if (locale !== "en") {
        assert.notEqual(messages[key], en[key], `${locale} left ${key} untranslated`);
      }
    }
    assert.match(messages["sftp.context.uploadToFolder"], /\{name\}/, `${locale} missing {name}`);
    assert.match(messages["sftp.dropFilesToTarget"], /\{path\}/, `${locale} missing {path}`);
  }
});

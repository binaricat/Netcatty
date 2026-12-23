import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test, { after } from "node:test";
import React from "react";
import { act, create, type ReactTestRenderer } from "react-test-renderer";
import type { SftpSnippetMenu, SftpSnippetTarget } from "../../domain/sftpSnippetMenu";
import type { SftpFileEntry } from "../../types";
import { ContextMenuSubTrigger } from "../ui/context-menu";
import { SftpSnippetMenuItems } from "./SftpSnippetMenuItems";
import { useSftpPaneTreeContextMenu } from "./useSftpPaneTreeContextMenu";

const environment = globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean };
const previous = environment.IS_REACT_ACT_ENVIRONMENT;
environment.IS_REACT_ACT_ENVIRONMENT = true;
after(() => { environment.IS_REACT_ACT_ENVIRONMENT = previous; });

type ItemsElement = React.ReactElement<React.ComponentProps<typeof SftpSnippetMenuItems>>;

function findItems(node: React.ReactNode): ItemsElement | undefined {
  for (const child of React.Children.toArray(node)) {
    if (!React.isValidElement<{ children?: React.ReactNode }>(child)) continue;
    if (child.type === SftpSnippetMenuItems) return child as ItemsElement;
    const nested = findItems(child.props.children);
    if (nested) return nested;
  }
  return undefined;
}

const file: SftpFileEntry = {
  name: "a.zip",
  type: "file",
  size: 1,
  sizeFormatted: "1 B",
  lastModified: 0,
  lastModifiedFormatted: "",
};

test("renders nothing without a paired terminal or enabled scripts", () => {
  const getTarget = (): SftpSnippetTarget => ({ path: "/a", paths: ["/a"] });
  assert.equal(SftpSnippetMenuItems({ label: "Scripts", getTarget }), null);
  assert.equal(SftpSnippetMenuItems({ label: "Scripts", getTarget, menu: { snippets: [], onRun: () => {} } }), null);
});

test("opening the submenu does not bubble a click that clears the selection", () => {
  const sub = SftpSnippetMenuItems({
    label: "Scripts",
    getTarget: () => ({ path: "/a", paths: ["/a"] }),
    menu: { snippets: [{ id: "s", label: "S", command: "ls" }], onRun: () => {} },
  }) as React.ReactElement<{ children: React.ReactNode }>;
  const trigger = React.Children.toArray(sub.props.children)
    .find((child) => React.isValidElement(child) && child.type === ContextMenuSubTrigger) as
      React.ReactElement<{ onClick: (event: unknown) => void }>;
  let stopped = false;
  trigger.props.onClick({ stopPropagation: () => { stopped = true; } });
  assert.equal(stopped, true);
});

test("tree menu passes the clicked entry and the whole selection, but not the parent row", async (t) => {
  const emptyRef = { current: undefined };
  const menu: SftpSnippetMenu = { snippets: [{ id: "s", label: "Unzip", command: "unzip {{name}}" }], onRun: () => {} };
  let props: Parameters<typeof useSftpPaneTreeContextMenu>[0] = {
    contextTarget: { entry: file, entryPath: "/srv/a.zip" },
    pane: { connection: { id: "conn", isLocal: false } },
    tRef: { current: (key: string) => key },
    onOpenFileWithSystemDefaultRef: emptyRef,
    onOpenFileWithRef: emptyRef,
    onEditFileRef: emptyRef,
    onDownloadFileRef: emptyRef,
    onExtractArchiveRef: emptyRef,
    onEditPermissionsRef: emptyRef,
    onDuplicateEntriesRef: emptyRef,
    onCreateArchiveRef: emptyRef,
    entryByPathRef: { current: new Map([["/", { ...file, name: ".." }], ["/srv/a.zip", file]]) },
    getActionPaths: () => ["/", "/srv/a.zip", "/srv/b.zip"],
    snippetMenu: menu,
  };
  let content: React.ReactNode;
  const Probe = () => { content = useSftpPaneTreeContextMenu(props); return null; };
  let renderer!: ReactTestRenderer;
  await act(async () => { renderer = create(React.createElement(Probe)); });
  t.after(async () => { await act(async () => { renderer.unmount(); }); });

  const items = findItems(content);
  assert.equal(items?.props.menu, menu);
  assert.deepEqual(items?.props.getTarget(), { path: "/srv/a.zip", paths: ["/srv/a.zip", "/srv/b.zip"] });

  props = { ...props, contextTarget: { entry: { ...file, name: ".." }, entryPath: "/" } };
  await act(async () => { renderer.update(React.createElement(Probe)); });
  assert.equal(findItems(content), undefined);
});

test("SftpSidePanel rechecks the terminal after the variable dialog and never broadcasts", () => {
  const panel = readFileSync(new URL("../SftpSidePanel.tsx", import.meta.url), "utf8");
  const layer = readFileSync(new URL("../TerminalLayer.tsx", import.meta.url), "utf8");
  assert.match(panel, /const terminal = readIdlePrompt\(\);[\s\S]*?await resolveSnippetVariableValues\(snippet, resolved\.values\);[\s\S]*?buildSftpSnippetCommand\(snippet\.command, values, terminal\.shellKind\);[\s\S]*?const current = readIdlePrompt\(\);[\s\S]*?current\?\.sessionId !== terminal\.sessionId/);
  assert.match(layer, /const sendCommandSnippetToSession = useCallback\([\s\S]*?broadcast: false,/);
});

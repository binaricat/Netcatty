import type {
  HostDrawnViewEvent, HostUiOpV2, HostUiUpdateV2, JsonValue, SemanticNode, SemanticPrimitiveKind,
} from "@netcatty/plugin-contract";
import type { PluginWorkbenchShortcut } from "./hostReact.js";

type Handler = (arg?: unknown) => void;
type Props = Record<string, unknown>;
type Element = Exclude<SemanticNode, { kind: "text" }>;

function attributes(input: Props) {
  const props: Element["props"] = Object.create(null);
  const handlers = new Map<string, Handler>();
  for (const [key, value] of Object.entries(input)) {
    if (key === "children" || key === "ref" || value === undefined) continue;
    if (/^on[A-Z]/.test(key) && typeof value === "function") {
      handlers.set(key[2].toLowerCase() + key.slice(3), value as Handler);
    } else {
      if (["style", "className", "css", "dangerouslySetInnerHTML"].includes(key) || typeof value === "function")
        throw new TypeError("Unsupported semantic property " + key);
      props[key] = value as JsonValue;
    }
  }
  return { props, handlers };
}

export class Surface {
  readonly id = "~";
  readonly children: Item[] = [];
  readonly nodes = new Map<string, Item>();
  readonly shortcuts = new Set<(shortcut: PluginWorkbenchShortcut) => void>();
  ops: HostUiOpV2[] = [];
  nextId = 0;
  acknowledged = 0;
  private sent = 0;
  private sequence = 0;
  closed = false;

  constructor(readonly instanceId: string, private readonly post: (update: HostUiUpdateV2) => void) {}

  flush() {
    if (this.closed || (this.sequence && !this.ops.length && this.acknowledged === this.sent)) return;
    const ops = this.ops;
    this.ops = [];
    this.sent = this.acknowledged;
    this.post({ kind: "host-ui.v2.update", instanceId: this.instanceId, sequence: ++this.sequence,
      acknowledgedEvent: this.sent, ops });
  }

  dispatch(event: HostDrawnViewEvent) {
    if (event.eventId !== undefined) {
      if (event.eventId <= this.acknowledged) return;
      this.acknowledged = event.eventId;
    }
    if (event.type === "widget" && event.widgetEvent === "workbenchShortcut") {
      const detail = event.detail;
      if (detail && typeof detail === "object" && !Array.isArray(detail) && typeof detail.shortcut === "string")
        for (const fn of this.shortcuts) fn(detail.shortcut as PluginWorkbenchShortcut);
      return;
    }
    const item = this.nodes.get(event.nodeId);
    if (!item || item.props.disabled || item.props.loading) return;
    const name = event.type === "widget" ? event.widgetEvent :
      event.type === "dismiss" ? "close" : event.type === "input" ? "change" : event.type;
    if (!name) return;
    const arg = event.type === "widget" ? event.detail : event.type === "scroll"
      ? { scrollTop: event.scrollTop ?? 0, scrollLeft: event.scrollLeft ?? 0 }
      : event.checked ?? event.value;
    item.handlers.get(name)?.(arg);
  }
}

export class Item {
  readonly id: string;
  readonly children: Item[] = [];
  parent?: Parent;
  hidden = false;
  props: Element["props"] = {};
  handlers = new Map<string, Handler>();

  constructor(readonly root: Surface, readonly kind: SemanticPrimitiveKind | "text",
              input: Props, public text = "") {
    this.id = "n" + ++root.nextId;
    if (kind !== "text") Object.assign(this, attributes(input));
  }

  update(input: Props) {
    const { props, handlers } = attributes(input);
    const changed = this.handlers.size !== handlers.size ||
      [...handlers.keys()].some(k => !this.handlers.has(k)) ||
      Object.keys(props).length !== Object.keys(this.props).length ||
      Object.keys(props).some(k => !Object.is(this.props[k], props[k]));
    this.handlers = handlers;
    this.props = props;
    if (changed && this.root.nodes.has(this.id)) this.root.ops.push({ op: "replaceProps", nodeId: this.id, props, events: [...handlers.keys()] });
  }

  attach(): SemanticNode {
    this.root.nodes.set(this.id, this);
    if (this.kind === "text") return { id: this.id, kind: "text", text: this.text };
    return { id: this.id, kind: this.kind, props: this.props,
      events: [...this.handlers.keys()], children: this.children.filter(child => !child.hidden).map(child => child.attach()) };
  }

  detach() {
    this.root.nodes.delete(this.id);
    for (const child of this.children) child.detach();
  }
}

type Parent = Surface | Item;

// Suspense keeps the previous content mounted while displaying a fallback.
// Only visible children occupy indexes on the wire.
export function setHidden(child: Item, hidden: boolean) {
  if (child.hidden === hidden) return;
  child.hidden = hidden;
  const parent = child.parent;
  if (!parent || (parent instanceof Item && !child.root.nodes.has(parent.id))) return;
  let index = 0;
  for (const sibling of parent.children) {
    if (sibling === child) break;
    if (!sibling.hidden) index++;
  }
  if (hidden) {
    child.detach();
    child.root.ops.push({ op: "remove", parentId: parent.id, index });
  } else {
    child.root.ops.push({ op: "insert", parentId: parent.id, index, node: child.attach() });
  }
}

export function remove(parent: Parent, child: Item) {
  const index = parent.children.indexOf(child);
  if (index < 0) throw new Error("Missing semantic child");
  const hidden = child.hidden;
  setHidden(child, true);
  child.hidden = hidden;
  child.parent = undefined;
  parent.children.splice(index, 1);
}

export function insert(parent: Parent, child: Item, before?: Item) {
  if (child.parent) remove(child.parent, child);
  const index = before ? parent.children.indexOf(before) : parent.children.length;
  if (index < 0) throw new Error("Missing semantic sibling");
  child.parent = parent;
  parent.children.splice(index, 0, child);
  if (!child.hidden) {
    child.hidden = true;
    setHidden(child, false);
  }
}

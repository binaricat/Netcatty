import type {
  HostDrawnViewEvent, HostUiOpV2, HostUiUpdateV2, JsonValue, SemanticNode, SemanticPrimitiveKind,
} from "@netcatty/plugin-contract";
import { DrawingBudget, hasHorizontalLayout } from "./drawingBudget.js";
import type { PluginWorkbenchShortcut } from "./hostReact.js";

type Handler = (arg?: unknown, event?: HostDrawnViewEvent) => unknown;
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
  budget?: DrawingBudget;
  closed = false;

  constructor(readonly instanceId: string, private post: ((update: HostUiUpdateV2) => void) | undefined) {}

  // Called after React has detached the children. Even if the reconciler
  // still references its container, it must not retain the host or payloads.
  release() {
    this.closed = true;
    this.post = undefined;
    this.ops = [];
    this.children.length = 0;
    this.nodes.clear();
    this.budget = undefined;
    this.shortcuts.clear();
  }

  flush() {
    if (!this.post || this.closed || (this.sequence && !this.ops.length && this.acknowledged === this.sent)) return;
    const ops = this.ops;
    this.ops = [];
    this.sent = this.acknowledged;
    if (this.budget?.empty) this.budget = undefined;
    else this.budget?.finish(ops, this.nodes);
    this.post({ kind: "host-ui.v2.update", instanceId: this.instanceId, sequence: ++this.sequence,
      acknowledgedEvent: this.sent, ops });
  }

  dispatch(event: HostDrawnViewEvent) {
    if (event.eventId !== undefined) {
      if (event.eventId <= this.acknowledged) return;
      this.acknowledged = event.eventId;
    }
    // One layout pass can update several refs, including disabled controls.
    // Removed nodes have already left this surface's map.
    if (event.type === "measure") {
      const boxes = event.measurements;
      if (!Array.isArray(boxes) || boxes.length > 256) return;
      for (const box of boxes) {
        if (!box || ![box.left, box.top, box.width, box.height].every(Number.isFinite)
            || box.width < 0 || box.height < 0) continue;
        this.nodes.get(box.nodeId)?.handlers.get("measure")?.(box);
      }
      return;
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
    const result = item.handlers.get(name)?.(arg, event);
    // A focused key handler and the page share one Escape. Decide after
    // propagation, before flushing React, so the next layer never sees it.
    if (event.type === "keydown" && event.key === "Escape" && !event.ctrlKey && !event.metaKey && !event.altKey) {
      if (result && typeof result === "object" &&
          (("defaultPrevented" in result && result.defaultPrevented) || ("cancelBubble" in result && result.cancelBubble))) return;
      for (const fn of this.shortcuts) fn("escape");
    }
  }
}

// Compare layout scalars and bounded structured values without
// interning user values or retaining old declarations.
function sameProperty(key: string, a: unknown, b: unknown) {
  if (Object.is(a, b)) return true;
  return (key === "layout" || key === "scrollTo") && sameFields(a, b, key === "layout");
}

function sameFields(a: unknown, b: unknown, layout: boolean): boolean {
  if (!a || !b || typeof a !== "object" || typeof b !== "object"
    || Array.isArray(a) || Array.isArray(b)) return false;
  const fields = Object.keys(a);
  return fields.length === Object.keys(b).length && fields.every(k =>
    Object.hasOwn(b, k) && sameField(k, (a as Props)[k], (b as Props)[k], layout));
}

function sameField(k: string, a: unknown, b: unknown, layout: boolean) {
  if (Object.is(a, b)) return true;
  if (layout && (k === "shadow" || k === "polygon")) return sameFields(a, b, false);
  if (layout && k === "drawing" && Array.isArray(a) && Array.isArray(b))
    return a.length === b.length && a.every((command, i) =>
      Object.is(command, b[i]) || sameFields(command, b[i], false));
  return !layout && (k === "points" || k === "dash") && Array.isArray(a) && Array.isArray(b) &&
    a.length === b.length && a.every((n, i) => Object.is(n, b[i]));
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
      Object.keys(props).some(k => !sameProperty(k, this.props[k], props[k]));
    this.handlers = handlers;
    this.props = props;
    if (changed && this.root.nodes.has(this.id)) {
      const op = { op: "replaceProps" as const, nodeId: this.id, props, events: [...handlers.keys()] };
      this.track(op);
      this.root.ops.push(op);
    }
  }

  private track(target: Pick<Element, "props">) {
    if (this.props.textRotationDeg || (this.props.layout as Props | undefined)?.drawing ||
        hasHorizontalLayout(this.props.layout)) {
      (this.root.budget ??= new DrawingBudget()).track(this, target);
    } else this.root.budget?.forget(this.id);
  }

  attach(): SemanticNode {
    this.root.nodes.set(this.id, this);
    if (this.kind === "text") return { id: this.id, kind: "text", text: this.text };
    const node = { id: this.id, kind: this.kind, props: this.props,
      events: [...this.handlers.keys()], children: this.children.filter(child => !child.hidden).map(child => child.attach()) };
    this.track(node);
    return node;
  }

  detach() {
    this.root.nodes.delete(this.id);
    this.root.budget?.forget(this.id);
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

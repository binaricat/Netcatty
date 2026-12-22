// Match the retained-view limits, not just a single drawing or React commit.
// Keep the author's props intact for the next measurement or text edit.
import type { HostUiOpV2, LayoutProps } from "@netcatty/plugin-contract";
import type { Item } from "./semanticTree.js";

const MAX_DASHES = 16_384;
const MAX_GLYPHS = 4096;

// A rotated caption and its decoration share a fallback. Keep the alternate
// layout local to the SDK, out of the payload and tied to the original layout.
const horizontalLayouts = new WeakMap<LayoutProps, LayoutProps>();

export function withHorizontalLayout(layout: LayoutProps, alternate: LayoutProps) {
  horizontalLayouts.set(layout, alternate);
  return layout;
}

export function hasHorizontalLayout(layout: unknown) {
  return horizontalLayouts.has(layout as LayoutProps);
}

type Target = Pick<Item, "props">;
type Entry = {
  dashes: number;
  glyphs: number;
  solid: boolean;
  horizontal: boolean;
  target?: Target;
};

function pieces(commands: LayoutProps["drawing"]) {
  let total = 0;
  if (Array.isArray(commands)) for (const command of commands) {
    if (!command?.dash) continue;
    const [x, y, x2, y2] = command.points;
    const count = Math.ceil(Math.hypot(x2 - x, y2 - y) / (command.dash[0] + command.dash[1]));
    if (count > 2048) return Infinity;
    total += count;
  }
  return total;
}

function glyphs(item: Item) {
  if (item.props.noWrap !== true) return Infinity;
  let count = 0;
  for (const child of item.children) {
    if (child.hidden) continue;
    if (child.kind !== "text" || /[\r\n\t]/.test(child.text)) return Infinity;
    for (const _ of child.text) if (++count > 128) return Infinity;
  }
  return count;
}

function fallback(props: Item["props"], solid: boolean, horizontal: boolean) {
  if (!solid && !horizontal) return props;
  const next = { ...props };
  if (horizontal) {
    delete next.textRotationDeg;
    const alternate = horizontalLayouts.get(props.layout as LayoutProps);
    if (alternate) next.layout = alternate;
  }
  if (solid) {
    const layout = props.layout as LayoutProps;
    next.layout = { ...layout, drawing: layout.drawing!.map(command => {
      if (!command.dash) return command;
      const { dash, ...stroke } = command;
      return stroke;
    }) };
  }
  return next;
}

export class DrawingBudget {
  // Only IDs and counts survive a commit. No tree, paths or labels are cached.
  private entries = new Map<string, Entry>();
  private dirty = false;

  get empty() { return this.entries.size === 0; }

  forget(id: string) {
    if (this.entries.delete(id)) this.dirty = true;
  }

  track(item: Item, target: Target) {
    const dashes = pieces((item.props.layout as LayoutProps | undefined)?.drawing);
    if (!dashes && !item.props.textRotationDeg && !hasHorizontalLayout(item.props.layout)) return this.forget(item.id);
    const entry = this.entries.get(item.id) ??
      { dashes: 0, glyphs: 0, solid: false, horizontal: false };
    entry.dashes = dashes;
    entry.glyphs = item.props.textRotationDeg ? glyphs(item) : 0;
    entry.target = target;
    this.entries.set(item.id, entry);
    this.dirty = true;
  }

  finish(ops: HostUiOpV2[], nodes: Map<string, Item>) {
    // A text-only commit need not update its parent. Check the final children
    // after inserts, moves, Suspense visibility changes and removals.
    for (const op of ops) {
      if (op.op === "replaceProps") continue;
      const id = op.op === "setText" ? nodes.get(op.nodeId)?.parent?.id : op.parentId;
      if (!id || !this.entries.has(id)) continue;
      const item = nodes.get(id);
      if (!item?.props.textRotationDeg) continue;
      this.entries.get(id)!.glyphs = glyphs(item);
      this.dirty = true;
    }
    if (!this.dirty) return;
    this.dirty = false;
    let dashes = MAX_DASHES, letters = MAX_GLYPHS;
    // Resolve rotation first: a parent can be committed before its text,
    // and the available space can change without either receiving new props.
    let flat: Set<string> | undefined;
    for (const [id, entry] of this.entries) {
      if (entry.glyphs <= letters) {
        letters -= entry.glyphs;
        continue;
      }
      (flat ??= new Set()).add(id);
      const parent = nodes.get(id)?.parent;
      if (parent && "props" in parent && hasHorizontalLayout(parent.props.layout)) flat.add(parent.id);
    }
    for (const [id, entry] of this.entries) {
      const solid = entry.dashes > dashes;
      const horizontal = flat?.has(id) ?? false;
      if (!solid) dashes -= entry.dashes;
      if (!entry.target && solid === entry.solid && horizontal === entry.horizontal) continue;
      const item = nodes.get(id)!;
      const props = fallback(item.props, solid, horizontal);
      if (entry.target) entry.target.props = props;
      else ops.push({ op: "replaceProps", nodeId: id, props, events: [...item.handlers.keys()] });
      entry.target = undefined;
      entry.solid = solid;
      entry.horizontal = horizontal;
    }
  }
}

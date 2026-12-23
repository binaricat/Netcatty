// Values stay in the plugin runtime. Only visible previews and the current
// editing draft leave it. Preserve original indices across hidden columns.
export function display(value) {
  if (value == null) return 'NULL';
  if (typeof value !== 'object') return String(value);
  try { return JSON.stringify(value) ?? String(value); }
  catch { return String(value); }
}

export function preview(value, limit = 256) {
  const text = display(value);
  if (text.length <= limit) return text;
  const end = /[\uD800-\uDBFF]/.test(text[limit - 1]) ? limit - 1 : limit;
  return text.slice(0, end) + '…';
}

export function numeric(col, value) {
  return typeof value === 'number' || /\b(int|bigint|smallint|tinyint|decimal|numeric|float|double|real|number|serial)\b/i.test(col.type ?? '');
}

export function width(value) {
  return Number.isFinite(value) ? Math.max(68, Math.min(640, Math.round(value))) : 156;
}

export function visibleColumns(columns, hidden) {
  const excluded = new Set(hidden);
  return columns.map((col, index) => ({ ...col, index })).filter(col => !excluded.has(col.name));
}

// Refreshes may recreate the column definitions while retaining the same
// records. Never recycle object IDs when that happens.
const keyReferences = new WeakMap();
let nextReference = 0;

// Key columns are relative to the source row, including hidden fields.
// Pending edits must not change the identity of a persisted record.
export function rowIdentity(columns, field) {
  const keys = field == null
    ? columns.flatMap((col, index) => col.primaryKey ? [{ name: col.name, index }] : [])
    : [{ name: field, index: columns.findIndex(col => col.name === field) }];
  if (!keys.length) return null;
  // Avoid expanding large binary keys or serializing arbitrary driver objects.
  return row => JSON.stringify(keys.map(({ name, index }) => {
    const value = Array.isArray(row) ? row[index] :
      row != null && Object.hasOwn(row, name) ? row[name] : undefined;
    if (value instanceof Uint8Array && value.length <= 1024) return [name, 'bytes', value.join(',')];
    if (value !== null && typeof value === 'object') {
      if (!keyReferences.has(value)) keyReferences.set(value, ++nextReference);
      return [name, 'reference', keyReferences.get(value)];
    }
    return [name, typeof value, String(value)];
  }));
}

export function cell(props, row, col) {
  const index = row - props.rows.length;
  const entry = index < 0 ? props.rows[row] : props.insertedRows?.[index];
  const id = row + ':' + col.name;
  const dirty = !!props.dirtyCells && Object.hasOwn(props.dirtyCells, id);
  const value = dirty ? props.dirtyCells[id] : Array.isArray(entry) ? entry[col.index] :
    entry && Object.hasOwn(entry, col.name) ? entry[col.name] : null;
  return { value: value ?? null, dirty };
}

export function copied(props, columns, selected, active, limit = Infinity) {
  if (!columns.length || (!selected.size && !active)) return;
  const rowIndices = selected.size ? [...selected].sort((a, b) => a - b) : [active.row];
  const targets = selected.size ? columns : [columns[active.column]];
  const lines = [];
  let length = 0;
  for (const row of rowIndices) {
    const fields = [];
    for (const col of targets) {
      const value = display(cell(props, row, col).value);
      length += value.length + (fields.length || lines.length ? 1 : 0);
      if (length > limit) return;
      fields.push(value);
    }
    lines.push(fields.join('\t'));
  }
  const text = lines.join('\n');
  return { text, rowIndex: active?.row ?? rowIndices[0], colName: columns[active?.column]?.name ?? null, rowIndices };
}

export function shortcut(e, editing) {
  const mod = e.metaKey || e.ctrlKey;
  if (!mod && !e.altKey && e.key === 'Escape' && !editing) return 'escape';
  if (!mod || e.altKey) return;
  const key = e.key?.toLowerCase();
  if (!e.shiftKey && ['k', 's'].includes(key)) return 'mod+' + key;
  if (editing) return;
  if (!e.shiftKey && ['w', 't'].includes(key)) return 'mod+' + key;
  if (key === 'z') return e.shiftKey ? 'mod+shift+z' : 'mod+z';
  if (!e.shiftKey && key === 'y' && e.ctrlKey && !e.metaKey) return 'mod+shift+z';
}

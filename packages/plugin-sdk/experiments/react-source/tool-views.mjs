// Source compatibility belongs to the authoring kit. Only passive view nodes
// and action requests cross the runtime boundary, never React objects.
import { chartModel } from './bi-model.mjs';
import { chartScene } from './bi-scene.mjs';
import { themeVariables } from './styles-values.mjs';

// V1 describes actions by slot. Only the plugin knows the names and arguments
// of its tools. Keep the SDK adapter scoped to a single registerTools call;
// the host separately checks the live registration and prompts on every click.
function actionsFor(card, candidates, tools, viewId) {
  const actions = [];
  for (const action of candidates) {
    if (!action || typeof action.toolName !== 'string') continue;
    const { toolName, args } = action;
    const target = tools.find((tool) => tool.name === toolName);
    if (!target || (target.viewId && target.viewId !== viewId)) continue;
    if (!args || typeof args !== 'object' || Array.isArray(args)) continue;
    const schema = target.inputSchema;
    if (!schema || typeof schema !== 'object' || Array.isArray(schema)) continue;
    const { required = [], properties = {}, additionalProperties } = schema;
    if (!Array.isArray(required) || !properties || typeof properties !== 'object') continue;
    // Preflight the declared argument shape, without compiling plugin schemas
    // into code. A required value shown by the card must match the request.
    if (
      required.some(
        (key) =>
          !Object.hasOwn(args, key) ||
          (Object.hasOwn(card, key) && typeof card[key] === 'string' && args[key] !== card[key]),
      )
    )
      continue;
    if (
      Object.entries(args).some(([key, value]) => {
        if (!Object.hasOwn(properties, key)) return additionalProperties === false;
        const type = properties[key]?.type;
        if (typeof type !== 'string') return false;
        if (type === 'integer') return !Number.isInteger(value);
        return type !== (value === null ? 'null' : Array.isArray(value) ? 'array' : typeof value);
      })
    )
      continue;
    const label = typeof action.label === 'string' ? action.label.trim() : '';
    actions.push({ toolName, args, label: label || toolName });
  }
  return actions;
}

// The Electron preview shows ten rows and eight columns. Keep cell widths
// consistent across rows so a narrow sidebar can scroll them as one surface.
function tablePreview(card, stack, text) {
  const columns = Array.isArray(card.columns) ? card.columns.slice(0, 32) : [];
  const rows = Array.isArray(card.rows) ? card.rows.slice(0, 10) : [];
  const count = Number.isFinite(card.rowCount) ? Math.max(0, Math.floor(card.rowCount)) : rows.length;
  const total = Number.isFinite(card.totalRows) ? Math.max(count, Math.floor(card.totalRows)) : count;
  const duration = Number.isFinite(card.durationMs)
    ? ' · ' + Math.max(0, Math.round(card.durationMs)) + 'ms'
    : '';
  const caption = (s) => text(s, { variant: 'caption', tone: 'muted' });
  const body = [caption(count + (count === 1 ? ' row' : ' rows') + duration)];
  if (!columns.length || !rows.length) return [...body, caption('Query returned 0 rows.')];
  const format = (v) => {
    if (v == null) return 'NULL';
    const s = typeof v === 'object' ? JSON.stringify(v) : String(v);
    return s.length > 64 ? s.slice(0, 61) + '...' : s;
  };
  const visible = columns.slice(0, 8);
  const hidden = columns.length - visible.length;
  const lines = [
    visible,
    ...rows.map((row) => {
      const cells = Array.isArray(row) ? row : [row];
      return visible.map((_, i) => cells[i]);
    }),
  ];
  const values = lines.map((row, i) => [...row.map(format), ...(hidden ? [i ? '…' : '+' + hidden] : [])]);
  const widths = values[0].map((_, col) =>
    Math.max(
      40,
      ...values.map((row) => Array.from(row[col]).reduce((n, c) => n + (c.charCodeAt(0) > 255 ? 12 : 7), 20)),
    ),
  );
  body.push(
    stack(
      { layout: { minWidth: widths.reduce((a, b) => a + b, 0) } },
      values.map((row, i) =>
        stack(
          { direction: 'row', layout: { py: i ? 4 : 6, border: 'bottom' } },
          row.map((cell, j) => {
            const empty = i > 0 && j < visible.length && lines[i][j] == null;
            return text(cell, {
              variant: i ? 'mono' : 'caption',
              fontSize: 11,
              noWrap: true,
              weight: i ? 'normal' : 'medium',
              tone: !i || empty || j === visible.length ? 'muted' : 'default',
              italic: empty,
              layout: { width: widths[j], flexGrow: 1, flexShrink: 0, px: 8 },
            });
          }),
        ),
      ),
    ),
  );
  if (count > rows.length || card.truncated)
    body.push(
      caption('Showing ' + rows.length + ' of ' + total + ' rows' + (card.truncated ? ' (capped)' : '')),
    );
  return body;
}

export function toolView(card, theme, tools = [], viewId) {
  if (card?.kind === 'view' && Array.isArray(card.actions) && card.actions.length) {
    return { ...card, actions: actionsFor({}, card.actions, tools, viewId) };
  }
  if (!['bi-chart', 'sql-result'].includes(card?.kind)) return card;
  let sequence = 0;
  const id = () => 'v' + ++sequence;
  const stack = (props, children) => ({ id: id(), kind: 'Stack', props, children });
  const text = (s, props = {}, max = 2048) => ({
    id: id(),
    kind: 'Text',
    props,
    children: [{ id: id(), kind: 'text', text: String(s).slice(0, max) }],
  });
  const title = card.title ?? card.chartSpec?.title ?? (card.kind === 'bi-chart' ? 'BI Chart' : 'SQL Result');
  const body = [text(title, { variant: 'h3' })];
  const subtitle = card.subtitle ?? card.chartSpec?.subtitle;
  if (subtitle) body.push(text(subtitle, { variant: 'caption' }));
  for (const item of card.kpis?.slice(0, 5) ?? []) {
    body.push(
      stack({ direction: 'row', gap: 8 }, [text(item.label), text(item.value, { weight: 'semibold' })]),
    );
  }
  if (card.chartSpec) {
    const model = chartModel({ ...card.chartSpec, height: 200 });
    const { commands, labels, width, height } = chartScene(model, 312, themeVariables(theme ?? 'light'));
    const paths = [];
    let count = 0;
    for (const c of commands) {
      if ((count += c.points.length) > 16384) break;
      if (!paths.length || paths.at(-1).length === 128) paths.push([]);
      paths.at(-1).push(c);
    }
    // Never silently drop data or return an oversized preview.
    if (count <= 16384 && labels.length <= 160) {
      body.push(
        stack({ layout: { width, height, clip: true } }, [
          ...paths.map((drawing) =>
            stack({ layout: { absolute: true, top: 0, left: 0, width, height, drawing } }, []),
          ),
          ...labels.map(({ x, y, width, text: s, ...style }) =>
            text(s, { ...style, noWrap: true, layout: { absolute: true, left: x, top: y, width } }),
          ),
        ]),
      );
      for (const s of model.series) body.push(text(s.name, { variant: 'caption' }));
    } else body.push(text(card.chartSpec.title ?? card.title ?? '', { variant: 'caption' }));
  }
  if (card.kind === 'sql-result') body.push(...tablePreview(card, stack, text));
  const details = card.sql
    ? { label: 'SQL', content: text(card.sql, { variant: 'code', preWrap: true, breakWord: true }, 8000) }
    : undefined;
  const slots = [card.kind === 'bi-chart' ? card.pinAction : card.chartAction, card.openAction];
  const actions = actionsFor(card, slots, tools, viewId);
  return { kind: 'view', content: stack({ gap: 6 }, body), actions, ...(details ? { details } : {}) };
}

export function withToolViews(context) {
  const { ai } = context;
  if (!ai?.registerTools) return context;
  // Preserve own enumerable properties for authors using context spread.
  const adapted = Object.create(Object.getPrototypeOf(ai), {
    ...Object.getOwnPropertyDescriptors(ai),
    registerTools: {
      enumerable: true,
      value(tools, execute, options) {
        const viewId = options?.viewId;
        const registered = JSON.parse(JSON.stringify(tools));
        return ai.registerTools(
          tools,
          async (...params) => {
            const result = await execute(...params);
            if (!result?._netcattyArtifact) return result;
            const view = params[2]?.viewId ?? viewId;
            return {
              ...result,
              _netcattyArtifact: toolView(
                result._netcattyArtifact,
                context.environment?.theme,
                viewId && view !== viewId ? [] : registered,
                view,
              ),
            };
          },
          options,
        );
      },
    },
  });
  return Object.create(Object.getPrototypeOf(context), {
    ...Object.getOwnPropertyDescriptors(context),
    ai: { value: adapted, enumerable: true },
  });
}

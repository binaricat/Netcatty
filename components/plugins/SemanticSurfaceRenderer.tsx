import React, { useEffect, useLayoutEffect, useRef, useState, type CSSProperties } from 'react';
import type { HostDrawnViewEvent, JsonValue, LayoutProps, SemanticNode, SemanticPropsByKind } from '@netcatty/plugin-contract';
import { Badge } from '../ui/badge';
import { Button } from '../ui/button';
import { Input } from '../ui/input';
import { Switch } from '../ui/switch';
import { Textarea } from '../ui/textarea';
import { PluginViewPopover } from './PluginViewPopover';
import { PluginContributionIcon } from './PluginContributionIcon';
import { PluginSplitPane } from './primitives/PluginSplitPane';
import { PluginSlottedWidget } from './primitives/PluginWidgetRenderer';
import { matchWorkbenchShortcut } from './primitives/shortcuts';

type Surface = {
  nodes: SemanticNode[];
  settled: boolean;
  loadImage(path: string): Promise<string>;
  onEvent(event: HostDrawnViewEvent): void;
};
type Props = Required<SemanticPropsByKind>;
type ElementNode = { [K in keyof Props]: {
  id: string; kind: K; props: Props[K]; events?: string[]; children?: SemanticNode[];
} }[keyof Props];

const tones = { default: '', muted: 'text-muted-foreground', primary: 'text-primary',
  success: 'text-emerald-600 dark:text-emerald-400', warning: 'text-amber-600 dark:text-amber-400', danger: 'text-destructive' };
const colors = { transparent: 'transparent', background: 'hsl(var(--background))', card: 'hsl(var(--card))',
  muted: 'hsl(var(--muted))', subtle: 'hsl(var(--muted) / 0.34)', accent: 'hsl(var(--accent))',
  primary: 'hsl(var(--primary))', success: '#10b981', warning: '#f59e0b', danger: 'hsl(var(--destructive))',
  'primary-soft': 'hsl(var(--primary) / 0.12)', 'danger-soft': 'hsl(var(--destructive) / 0.12)',
  'warning-soft': 'rgb(245 158 11 / 0.12)', 'success-soft': 'rgb(16 185 129 / 0.12)' };

function layout(p: LayoutProps = {}): CSSProperties {
  const side = p.border && p.border !== 'none' ? '1px solid hsl(var(--border) / 0.55)' : undefined;
  return {
    width: p.width, minWidth: p.minWidth ?? 0, height: p.height, minHeight: p.minHeight ?? 0,
    maxWidth: p.maxWidth, maxHeight: p.maxHeight, // Assign longhands only. React clears flex-grow when an undefined longhand follows flex.
    flexBasis: p.flex != null ? 0 : undefined, flexGrow: p.flexGrow ?? p.flex,
    flexShrink: p.flexShrink ?? (p.flex != null ? 1 : undefined),
    paddingTop: p.pt ?? p.py ?? p.p, paddingBottom: p.pb ?? p.py ?? p.p,
    paddingLeft: p.pl ?? p.px ?? p.p, paddingRight: p.pr ?? p.px ?? p.p,
    marginBlock: p.my ?? p.m, marginInline: p.mx ?? p.m, gap: p.gap,
    background: p.surface && colors[p.surface], opacity: p.opacity, cursor: p.cursor,
    borderRadius: p.radius && { none: 0, sm: 4, md: 6, lg: 10, full: 9999 }[p.radius],
    borderTop: p.border === 'all' || p.border === 'top' ? side : undefined,
    borderBottom: p.border === 'all' || p.border === 'bottom' ? side : undefined,
    borderLeft: p.border === 'all' || p.border === 'left' ? side : undefined,
    borderRight: p.border === 'all' || p.border === 'right' ? side : undefined,
  } as CSSProperties;
}

function PackageImage({ src, load, ...props }: React.ImgHTMLAttributes<HTMLImageElement> & { src: string; load: Surface['loadImage'] }) {
  const [url, setUrl] = useState<string>();
  useEffect(() => {
    let active = true;
    setUrl(undefined);
    void load(src.slice(6)).then(v => { if (active) setUrl(v); }, () => {});
    return () => { active = false; };
  }, [src, load]);
  return <img {...props} src={url} />;
}

function Field({ node, surface, style, sharp }: { node: ElementNode; surface: Surface; style: CSSProperties; sharp: boolean }) {
  const p = node.props as Props['Input'] & Props['Textarea'];
  const [draft, setDraft] = useState(p.value ?? '');
  const composing = useRef(false);
  const send = (value: string) => surface.onEvent({ type: 'input', nodeId: node.id, value });
  useLayoutEffect(() => {
    if (surface.settled && !composing.current) setDraft(p.value ?? '');
  }, [surface.settled, p.value, node]);
  const fieldStyle: CSSProperties = sharp && p.layout?.radius === undefined
    ? { ...style, borderRadius: 0 }
    : style;
  const attrs = {
    style: fieldStyle, disabled: p.disabled, readOnly: p.readOnly || !node.events?.includes('change'),
    placeholder: p.placeholder, value: draft,
    onChange: (e: React.ChangeEvent<HTMLInputElement | HTMLTextAreaElement>) => {
      setDraft(e.currentTarget.value);
      if (!composing.current) send(e.currentTarget.value);
    },
    onCompositionStart: () => { composing.current = true; },
    onCompositionEnd: (e: React.CompositionEvent<HTMLInputElement | HTMLTextAreaElement>) => {
      composing.current = false;
      setDraft(e.currentTarget.value);
      send(e.currentTarget.value);
    },
    onKeyDown: (e: React.KeyboardEvent) => {
      if (e.key === 'Enter' && !composing.current && !e.nativeEvent.isComposing && node.events?.includes('submit')) {
        e.preventDefault();
        surface.onEvent({ type: 'submit', nodeId: node.id, value: draft });
      }
    },
  };
  const inputSize = p.size === 'xs' ? 'h-6 px-2 text-xs' : p.size === 'md' ? 'h-9 px-3 text-sm' : 'h-7 px-2.5 text-xs';
  const sharpClass = sharp && p.layout?.radius === undefined ? 'rounded-none' : '';
  return node.kind === 'Textarea'
    ? <Textarea {...attrs} rows={p.rows} className={['text-xs leading-relaxed border-border/60', sharpClass].filter(Boolean).join(' ')} />
    : <Input {...attrs} type={p.type ?? 'text'} className={[inputSize, 'border-border/60', sharpClass].filter(Boolean).join(' ')} />;
}

function icon(name?: string) {
  return name && <PluginContributionIcon icon={{ kind: 'theme', name }} />;
}

const widgets = { CodeEditor: 'code-editor', DataGrid: 'data-grid', ErCanvas: 'er-canvas',
  MetricChart: 'metric-chart', BiChart: 'bi-chart' } as const;

function NodeView({ node, surface, sharp }: { node: ElementNode; surface: Surface; sharp: boolean }) {
  const ownRadius = node.kind === 'Box' ? (node.props.radius ?? node.props.layout?.radius) : node.props.layout?.radius;
  const childSharp = sharp || ownRadius === 'none';
  const sharpSelf = childSharp && ownRadius === undefined;
  const baseStyle = layout(node.props.layout);
  const style: CSSProperties = sharpSelf ? { ...baseStyle, borderRadius: 0 } : baseStyle;
  const sharpRootVars = !sharp && childSharp ? ({ '--radius': '0px' } as CSSProperties) : undefined;
  const children = node.children?.map(child => render(child, surface, childSharp));
  const emit = (type: HostDrawnViewEvent['type'], data: Partial<HostDrawnViewEvent> = {}) =>
    surface.onEvent({ nodeId: node.id, type, ...data });
  const widget = (widgetEvent: string, detail?: Record<string, unknown>) => {
    if (node.events?.includes(widgetEvent)) emit('widget', { widgetEvent, ...(detail && { detail: detail as JsonValue }) });
  };
  const click = node.events?.includes('click') ? () => emit('click') : undefined;
  const choose = (value: string) => emit('change', { value });
  switch (node.kind) {
    case 'Box': {
      const { anchorId, overflow, layout: base, ...visual } = node.props;
      return <div data-semantic-anchor={anchorId} style={{ ...sharpRootVars, ...layout({ ...base, ...visual }), overflow }}>{children}</div>;
    }
    case 'Stack': {
      const p = node.props;
      return <div style={{ ...sharpRootVars, ...style, display: 'flex', flexDirection: p.direction === 'row' ? 'row' : 'column',
        flexWrap: p.wrap ? 'wrap' : 'nowrap', gap: p.gap ?? style.gap, alignItems: p.align,
        justifyContent: p.justify && ['between','around','evenly'].includes(p.justify) ? 'space-' + p.justify : p.justify }}>{children}</div>;
    }
    case 'Grid': {
      const { columns, gap } = node.props;
      return <div style={{ ...style, display: 'grid', gap: gap ?? style.gap, gridTemplateColumns:
        Array.isArray(columns) ? columns.map(n => n + 'px').join(' ') : 'repeat(' + columns + ', minmax(0, 1fr))' }}>{children}</div>;
    }
    case 'ScrollArea':
      return <div style={{ ...style, overflowY: node.props.axis === 'x' ? 'hidden' : 'auto',
        overflowX: !node.props.axis || node.props.axis === 'y' ? 'hidden' : 'auto' }}
        onScroll={node.events?.includes('scroll') ? e => emit('scroll', { scrollTop: e.currentTarget.scrollTop,
          scrollLeft: e.currentTarget.scrollLeft }) : undefined}>{children}</div>;
    case 'Divider':
      return <div role="separator" aria-orientation={node.props.orientation ?? 'horizontal'} style={style}
        className={node.props.orientation === 'vertical' ? 'w-px self-stretch bg-border' : 'h-px w-full bg-border'} />;
    case 'Text': {
      const { variant = 'body', tone = 'default', weight, truncate, selectable, size } = node.props;
      const Tag = variant === 'h1' || variant === 'h2' || variant === 'h3' || variant === 'code' ? variant : 'span';
      const sizeClass = size && {
        xs: 'text-[11px] leading-4', sm: 'text-xs leading-4', md: 'text-[13px] leading-5',
        lg: 'text-base leading-6', xl: 'text-lg leading-7',
      }[size];
      return <Tag style={{ ...style, fontWeight: weight && { normal: 400, medium: 500, semibold: 600, bold: 700 }[weight] }}
        className={[tones[tone], truncate && 'truncate', selectable && 'select-text', {
          h1: 'text-xl font-bold tracking-tight', h2: 'text-base font-semibold tracking-tight', h3: 'text-sm font-semibold',
          body: 'text-[13px] leading-5', caption: 'text-xs leading-4',
          mono: 'font-mono text-xs tabular-nums', code: 'rounded bg-muted/70 px-1.5 py-0.5 font-mono text-[11px]',
        }[variant], sizeClass].filter(Boolean).join(' ')}>{children}</Tag>;
    }
    case 'Badge': {
      const { tone = 'default', size = 'sm', variant = 'soft' } = node.props;
      const badgeTone = variant === 'solid'
        ? { default: 'bg-secondary text-secondary-foreground', muted: 'bg-muted text-muted-foreground',
            primary: 'bg-primary text-primary-foreground', success: 'bg-emerald-600 text-white',
            warning: 'bg-amber-500 text-white', danger: 'bg-destructive text-destructive-foreground' }[tone]
        : variant === 'outline'
          ? 'border border-border/70 bg-transparent ' + tones[tone]
          : { default: 'bg-muted/70 text-foreground', muted: 'bg-muted/50 text-muted-foreground',
              primary: 'bg-primary/15 text-primary', success: 'bg-emerald-500/15 text-emerald-600 dark:text-emerald-400',
              warning: 'bg-amber-500/15 text-amber-600 dark:text-amber-400', danger: 'bg-destructive/15 text-destructive' }[tone];
      return <Badge style={style} variant={variant === 'outline' ? 'outline' : 'secondary'}
        className={['font-medium border-transparent', badgeTone, {
          xs: 'h-4 px-1.5 text-[10px] leading-none', sm: 'h-5 px-2 text-[11px] leading-none', md: 'h-6 px-2.5 text-xs',
        }[size]].join(' ')}>{children}</Badge>;
    }
    case 'Card': {
      const p = node.props;
      const cardTone = {
        default: 'bg-card border-border/55',
        muted: 'bg-muted/30 border-border/45',
        primary: 'bg-primary/5 border-primary/30',
        success: 'bg-emerald-500/5 border-emerald-500/30',
        warning: 'bg-amber-500/8 border-amber-500/35',
        danger: 'bg-destructive/8 border-destructive/35',
      }[p.tone ?? 'default'];
      return <div style={{ ...style, padding: p.padding }} className={['rounded-md border transition-colors', cardTone,
        p.interactive && 'cursor-pointer hover:bg-accent/60 hover:border-border', p.selected && 'ring-1 ring-primary border-primary/60'].filter(Boolean).join(' ')}
        role={click && 'button'} tabIndex={click && 0} onClick={click}
        onKeyDown={e => { if (e.key === 'Enter' && e.currentTarget === e.target) click?.(); }}>{children}</div>;
    }
    case 'Image': {
      const p = node.props;
      return <PackageImage load={surface.loadImage} src={p.src} alt={p.alt ?? ''} width={p.width} height={p.height}
        style={{ ...style, objectFit: p.fit }} />;
    }
    case 'EmptyState':
      return <div style={style} className="flex flex-col items-center justify-center gap-2 p-8 text-center">{icon(node.props.icon)}
        <strong className="text-sm font-semibold">{node.props.title}</strong>
        {node.props.description && <span className="max-w-md text-xs text-muted-foreground">{node.props.description}</span>}
        {node.props.action && <Button size="sm" className="mt-1 h-7 px-3 text-xs" onClick={() => widget('action')}>{node.props.action}</Button>}</div>;
    case 'Table': {
      const { rows, columns, compact, striped } = node.props;
      return <table className="w-full border-collapse text-left text-xs" style={style}>
        <thead><tr className="border-b border-border/55 text-[11px] font-medium text-muted-foreground">{columns.map(c =>
          <th key={c.key} className={compact ? 'px-2 py-1 font-medium' : 'px-3 py-1.5 font-medium'}>{c.label}</th>)}</tr></thead>
        <tbody>{rows.map((row,i) =>
          <tr key={i} className={['border-b border-border/35 last:border-b-0', striped && i%2 ? 'bg-muted/25' : ''].filter(Boolean).join(' ')}>{columns.map(c =>
            <td key={c.key} className={compact ? 'px-2 py-1 align-middle' : 'px-3 py-1.5 align-middle'}>{String(Object.hasOwn(row,c.key) ? row[c.key] ?? '' : '')}</td>)}</tr>)}</tbody></table>;
    }
    case 'Button': {
      const p = node.props;
      const sizeClass = p.size === 'xs'
        ? 'h-6 gap-1 px-2 text-[11px]'
        : p.size === 'md'
          ? 'h-8.5 gap-2 px-3.5 text-xs'
          : 'h-7 gap-1.5 px-2.5 text-xs';
      const activeClass = p.active ? 'bg-primary/14 text-primary hover:bg-primary/20 border-primary/30' : '';
      return <Button type="button" style={style} title={p.title} data-semantic-anchor={p.anchorId}
        variant={p.variant === 'primary' ? 'default' : (p.variant ?? 'secondary')} size="sm"
        className={[sizeClass, activeClass].filter(Boolean).join(' ')} disabled={p.disabled || p.loading}
        aria-busy={p.loading} aria-pressed={p.active || undefined} onClick={click}>{p.loading ? '…' : icon(p.icon)}{children}</Button>;
    }
    case 'Input': case 'Textarea':
      return <Field node={node} style={style} surface={surface} sharp={childSharp} />;
    case 'Select': {
      const p = node.props;
      const selectSize = p.size === 'xs' ? 'h-6 px-2 text-[11px]' : p.size === 'md' ? 'h-9 px-3 text-sm' : 'h-7 px-2.5 text-xs';
      return <select style={style} className={selectSize + ' rounded-md border border-border/60 bg-background text-foreground'} disabled={p.disabled}
        value={p.value ?? ''} onChange={e => choose(e.currentTarget.value)}>
        {p.placeholder && <option disabled value="">{p.placeholder}</option>}
        {p.options.map(o => <option disabled={o.disabled} key={o.value} value={o.value}>{o.group ? o.group + ' · ' : ''}{o.label}</option>)}</select>;
    }
    case 'Checkbox': case 'Switch': {
      const p = node.props;
      const check = (checked: boolean) => emit('change', { checked });
      return <label className="inline-flex items-center gap-2 text-xs select-none" style={style}>
        {node.kind === 'Switch' ? <Switch checked={!!p.checked} disabled={p.disabled} onCheckedChange={check} /> :
          <input type="checkbox" disabled={p.disabled} checked={!!p.checked} onChange={e => check(e.currentTarget.checked)} />}{p.label}</label>;
    }
    case 'Tabs': {
      const sharpTabs = ownRadius === 'none' || sharpSelf;
      return <div role="tablist"
        className={node.props.variant === 'pill'
          ? ['inline-flex items-center gap-1 bg-muted/45 p-0.5 border border-border/45', sharpTabs ? 'rounded-none' : 'rounded-md'].join(' ')
          : 'flex items-center gap-1 border-b border-border/55'}
        style={style}>{node.props.items.map(item =>
        <button key={item.id} type="button" disabled={item.disabled} role="tab" aria-selected={item.id === node.props.value}
          className={node.props.variant === 'pill'
            ? ['inline-flex items-center gap-1.5 px-2.5 py-1 text-xs font-medium text-muted-foreground transition-colors hover:text-foreground aria-selected:bg-background aria-selected:text-foreground aria-selected:shadow-xs disabled:opacity-40', sharpTabs ? 'rounded-none' : 'rounded'].join(' ')
            : 'inline-flex items-center gap-1.5 border-b-2 border-transparent px-2.5 py-1.5 text-xs font-medium text-muted-foreground transition-colors hover:text-foreground aria-selected:border-primary aria-selected:text-foreground disabled:opacity-40'}
          onClick={() => choose(item.id)}>{icon(item.icon)}{item.label}
          {item.badge !== undefined && <span className={[sharpTabs ? 'rounded-none' : 'rounded', 'bg-muted/80 px-1.5 py-0.5 text-[10px] leading-none text-muted-foreground'].join(' ')}>{item.badge}</span>}</button>)}</div>;
    }
    case 'Collapsible':
      return <div style={style} className="rounded-md border border-border/50 bg-card/50">
        <button type="button" aria-expanded={!!node.props.open}
          className="flex w-full items-center justify-between gap-2 px-3 py-1.5 text-left text-xs font-medium hover:bg-accent/50"
          onClick={() => emit('widget', { widgetEvent: 'openChange', detail: !node.props.open })}>
          <span>{node.props.open ? '▾ ' : '▸ '}{node.props.title}</span>
          {node.props.summary && <span className="text-[11px] font-normal text-muted-foreground">{node.props.summary}</span>}</button>
        {node.props.open && <div className="border-t border-border/40 p-2.5">{children}</div>}</div>;
    case 'Popover': {
      const { anchor, anchorX, anchorY, width, maxHeight, open } = node.props;
      return <PluginViewPopover {...{ anchor, anchorX, anchorY, width, maxHeight, open }} dismiss={() => emit('dismiss')}>
        <div style={style}>{children}</div></PluginViewPopover>;
    }
    case 'SplitPane':
      return <div style={style}><PluginSplitPane {...node.props} nodeId={node.id} firstChild={children?.[0]}
        secondChild={children?.[1]} onWidgetEvent={widget} /></div>;
    default:
      return <div style={style}><PluginSlottedWidget kind={widgets[node.kind]} props={node.props} onWidgetEvent={widget} /></div>;
  }
}

function render(node: SemanticNode, surface: Surface, sharp = false): React.ReactNode {
  if (node.kind === 'text') return node.text;
  // The main process validates each element against the schema for its kind.
  return <NodeView key={node.id} node={node as ElementNode} surface={surface} sharp={sharp} />;
}

export function SemanticSurfaceRenderer(surface: Surface) {
  return <div data-plugin-remote-surface="" data-plugin-semantic="" className="h-full w-full overflow-auto bg-background text-sm text-foreground"
    onKeyDown={e => {
      if (e.defaultPrevented || e.nativeEvent.isComposing) return;
      const shortcut = matchWorkbenchShortcut(e, { includeUndoRedo: !(e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) });
      if (shortcut) surface.onEvent({ nodeId: 'root', type: 'widget', widgetEvent: 'workbenchShortcut', detail: { shortcut } });
    }}>{surface.nodes.map(node => render(node, surface))}</div>;
}

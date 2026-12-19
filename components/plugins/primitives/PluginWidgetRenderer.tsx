import React, { useMemo } from 'react';
import { LazyLoadBoundary } from '../../ui/lazy-load-boundary';
import { PluginBiChart } from './PluginBiChart';
import { PluginCodeEditor } from './PluginCodeEditor';
import { PluginDataGrid } from './PluginDataGrid';
import { PluginErCanvas } from './PluginErCanvas';
import { PluginMetricChart } from './PluginMetricChart';
import type {
  PluginBiChartWidgetProps,
  PluginCodeEditorWidgetProps,
  PluginDataGridWidgetProps,
  PluginErCanvasWidgetProps,
  PluginMetricChartWidgetProps,
  PluginWidgetEventCallback,
} from './types';

export type SlottedWidgetKind = 'code-editor' | 'data-grid' | 'er-canvas' | 'metric-chart' | 'bi-chart';

export function parseWidgetPropsJson<T extends object>(raw: string | undefined): T {
  if (!raw) return {} as T;
  try {
    const parsed = JSON.parse(raw);
    if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) {
      return parsed as T;
    }
  } catch {
    // Policy already validates widget props; fall back to empty props defensively.
  }
  return {} as T;
}

export function PluginSlottedWidget({
  kind,
  rawProps,
  props,
  onWidgetEvent,
}: {
  kind: SlottedWidgetKind;
  rawProps?: string;
  props?: Record<string, unknown>;
  onWidgetEvent: PluginWidgetEventCallback;
}) {
  const parsedProps = useMemo(() => props ?? parseWidgetPropsJson<Record<string, unknown>>(rawProps), [props, rawProps]);

  return (
    <LazyLoadBoundary
      name={`Plugin ${kind}`}
      fallback={<div className="flex h-full w-full items-center justify-center p-4 text-xs text-destructive">Unable to render plugin widget.</div>}
    >
      {kind === 'code-editor' && (
        <PluginCodeEditor {...(parsedProps as PluginCodeEditorWidgetProps)} onWidgetEvent={onWidgetEvent} />
      )}
      {kind === 'data-grid' && (
        <PluginDataGrid {...(parsedProps as PluginDataGridWidgetProps)} onWidgetEvent={onWidgetEvent} />
      )}
      {kind === 'er-canvas' && (
        <PluginErCanvas {...(parsedProps as PluginErCanvasWidgetProps)} onWidgetEvent={onWidgetEvent} />
      )}
      {kind === 'metric-chart' && (
        <PluginMetricChart {...(parsedProps as PluginMetricChartWidgetProps)} />
      )}
      {kind === 'bi-chart' && (
        <PluginBiChart {...(parsedProps as PluginBiChartWidgetProps)} onWidgetEvent={onWidgetEvent} />
      )}
    </LazyLoadBoundary>
  );
}

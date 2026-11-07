import React from 'react';
import { Database, Plus, FileCode2, Play, Square, X, ChevronRight, ChevronDown, Table2, Eye, Search, RefreshCw, Sparkles, Unplug, Folder, KeyRound, Check, CircleAlert, LoaderCircle, ArrowRight, PanelLeft, Shield, Settings2, type LucideIcon } from 'lucide-react';

// These are the app's original statically imported icons. No plugin-supplied
// paths, markup, imports, event handlers or URLs ever enter this registry.
export const pluginHostIcons: Readonly<Record<string, LucideIcon>> = Object.freeze({
  database: Database, plus: Plus, 'file-code': FileCode2, play: Play, square: Square,
  x: X, 'chevron-right': ChevronRight, 'chevron-down': ChevronDown, table: Table2,
  eye: Eye, search: Search, refresh: RefreshCw, sparkles: Sparkles, unplug: Unplug,
  folder: Folder, key: KeyRound, check: Check, 'alert-circle': CircleAlert,
  loader: LoaderCircle, 'arrow-right': ArrowRight, 'panel-left': PanelLeft, shield: Shield, settings: Settings2,
});
export function PluginHostIcon({ name }: { name: string }) {
  const Icon = Object.hasOwn(pluginHostIcons, name) ? pluginHostIcons[name] : undefined;
  return Icon ? <Icon size={16} strokeWidth={1.75} aria-hidden="true" focusable="false" style={{ pointerEvents: 'none', display: 'block' }} /> : null;
}

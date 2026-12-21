import type { ComponentType, ReactNode } from "react";
import type * as Contract from "@netcatty/plugin-contract";
import type * as Widgets from "./hostReact.js";

// Host types are React intrinsic names for this renderer. No custom elements are registered.
function primitive<Props>(kind: Contract.SemanticPrimitiveKind) {
  return kind as unknown as ComponentType<Props & { children?: ReactNode }>;
}

type Click = { onClick?: () => void };
type Change<T> = { onChange?: (value: T) => void };
type InputEvents = Change<string> & { onSubmit?: (value: string) => void };
type Widget<P> = Omit<P, "className" | "style" | "height"> & { layout?: Contract.LayoutProps };

export const Box = primitive<Contract.SemanticBoxProps>("Box");
export const Stack = primitive<Contract.SemanticStackProps>("Stack");
export const Grid = primitive<Contract.SemanticGridProps>("Grid");
export const ScrollArea = primitive<Contract.SemanticScrollAreaProps & {
  onScroll?: (position: { scrollTop: number; scrollLeft: number }) => void;
}>("ScrollArea");
export const Divider = primitive<Contract.SemanticDividerProps>("Divider");
export const Text = primitive<Contract.SemanticTextProps>("Text");
export const Badge = primitive<Contract.SemanticBadgeProps>("Badge");
export const Card = primitive<Contract.SemanticCardProps & Click>("Card");
export const Image = primitive<Contract.SemanticImageProps>("Image");
export const EmptyState = primitive<Contract.SemanticEmptyStateProps & { onAction?: () => void }>("EmptyState");
export const Table = primitive<Contract.SemanticTableProps>("Table");
export const Button = primitive<Contract.SemanticButtonProps & Click>("Button");
export const Input = primitive<Contract.SemanticInputProps & InputEvents>("Input");
export const Textarea = primitive<Contract.SemanticTextareaProps & InputEvents>("Textarea");
export const Select = primitive<Contract.SemanticSelectProps & Change<string>>("Select");
export const Checkbox = primitive<Contract.SemanticCheckboxProps & Change<boolean>>("Checkbox");
export const Switch = primitive<Contract.SemanticSwitchProps & Change<boolean>>("Switch");
export const Tabs = primitive<Contract.SemanticTabsProps & Change<string>>("Tabs");
export const Collapsible = primitive<Contract.SemanticCollapsibleProps & {
  onOpenChange?: (open: boolean) => void;
}>("Collapsible");
export const Popover = primitive<Contract.SemanticPopoverProps & { onClose: () => void }>("Popover");
export const CodeEditor = primitive<Widget<Widgets.PluginCodeEditorProps> & {
  height?: Contract.SemanticCodeEditorProps["height"];
}>("CodeEditor");
export const DataGrid = primitive<Widget<Widgets.PluginDataGridProps>>("DataGrid");
export const SplitPane = primitive<Widget<Widgets.PluginSplitPaneProps>>("SplitPane");
export const ErCanvas = primitive<Widget<Widgets.PluginErCanvasProps>>("ErCanvas");
export const MetricChart = primitive<Widget<Widgets.PluginMetricChartProps> & { height?: number }>("MetricChart");
export const BiChart = primitive<Widget<Widgets.PluginBiChartProps> & { height?: number }>("BiChart");

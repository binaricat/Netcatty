/**
 * Device-local interface element sizing settings.
 *
 * Scoped strictly to targeted main-window chrome (top tab bar, terminal host
 * tree sidebar, and AI chat replies) so users can enlarge frequently read UI
 * elements per display without affecting the Settings window, terminal canvas,
 * or cloud-synced `terminalFontSize`.
 */

export interface UIElementSizingSettings {
  topTabFontSize: number;
  topTabHeight: number;
  topTabIconSize: number;
  hostTreeFontSize: number;
  aiChatFontSize: number;
}

export const UI_ELEMENT_SIZING_LIMITS = {
  topTabFontSize: { min: 12, max: 18, default: 12 },
  topTabHeight: { min: 28, max: 44, default: 28 },
  topTabIconSize: { min: 14, max: 24, default: 14 },
  hostTreeFontSize: { min: 12, max: 18, default: 14 }, // Host and group rows use text-sm.
  aiChatFontSize: { min: 12, max: 18, default: 13 },
} as const;

export const DEFAULT_UI_ELEMENT_SIZING: UIElementSizingSettings = {
  topTabFontSize: UI_ELEMENT_SIZING_LIMITS.topTabFontSize.default,
  topTabHeight: UI_ELEMENT_SIZING_LIMITS.topTabHeight.default,
  topTabIconSize: UI_ELEMENT_SIZING_LIMITS.topTabIconSize.default,
  hostTreeFontSize: UI_ELEMENT_SIZING_LIMITS.hostTreeFontSize.default,
  aiChatFontSize: UI_ELEMENT_SIZING_LIMITS.aiChatFontSize.default,
};

function clampInt(value: unknown, min: number, max: number, fallback: number): number {
  const num = typeof value === 'number' ? value : Number(value);
  if (!Number.isFinite(num)) return fallback;
  return Math.min(max, Math.max(min, Math.round(num)));
}

export function normalizeUIElementSizingSettings(raw: unknown): UIElementSizingSettings {
  if (!raw || typeof raw !== 'object') {
    return { ...DEFAULT_UI_ELEMENT_SIZING };
  }
  const record = raw as Partial<Record<keyof UIElementSizingSettings, unknown>>;
  return {
    topTabFontSize: clampInt(
      record.topTabFontSize,
      UI_ELEMENT_SIZING_LIMITS.topTabFontSize.min,
      UI_ELEMENT_SIZING_LIMITS.topTabFontSize.max,
      DEFAULT_UI_ELEMENT_SIZING.topTabFontSize,
    ),
    topTabHeight: clampInt(
      record.topTabHeight,
      UI_ELEMENT_SIZING_LIMITS.topTabHeight.min,
      UI_ELEMENT_SIZING_LIMITS.topTabHeight.max,
      DEFAULT_UI_ELEMENT_SIZING.topTabHeight,
    ),
    topTabIconSize: clampInt(
      record.topTabIconSize,
      UI_ELEMENT_SIZING_LIMITS.topTabIconSize.min,
      UI_ELEMENT_SIZING_LIMITS.topTabIconSize.max,
      DEFAULT_UI_ELEMENT_SIZING.topTabIconSize,
    ),
    hostTreeFontSize: clampInt(
      record.hostTreeFontSize,
      UI_ELEMENT_SIZING_LIMITS.hostTreeFontSize.min,
      UI_ELEMENT_SIZING_LIMITS.hostTreeFontSize.max,
      DEFAULT_UI_ELEMENT_SIZING.hostTreeFontSize,
    ),
    aiChatFontSize: clampInt(
      record.aiChatFontSize,
      UI_ELEMENT_SIZING_LIMITS.aiChatFontSize.min,
      UI_ELEMENT_SIZING_LIMITS.aiChatFontSize.max,
      DEFAULT_UI_ELEMENT_SIZING.aiChatFontSize,
    ),
  };
}

export function areUIElementSizingSettingsEqual(
  a: UIElementSizingSettings,
  b: UIElementSizingSettings,
): boolean {
  return (
    a.topTabFontSize === b.topTabFontSize
    && a.topTabHeight === b.topTabHeight
    && a.topTabIconSize === b.topTabIconSize
    && a.hostTreeFontSize === b.hostTreeFontSize
    && a.aiChatFontSize === b.aiChatFontSize
  );
}

export function isDefaultUIElementSizing(settings: UIElementSizingSettings): boolean {
  return areUIElementSizingSettingsEqual(settings, DEFAULT_UI_ELEMENT_SIZING);
}

/**
 * Build scoped CSS overrides for non-default UI element sizing settings.
 * Returns an empty string when all values are at their defaults so default
 * layouts incur zero style overrides.
 */
export function buildUIElementSizingCss(rawSettings: UIElementSizingSettings): string {
  const s = normalizeUIElementSizingSettings(rawSettings);
  if (isDefaultUIElementSizing(s)) return '';

  const blocks: string[] = [];

  const topTabsCustomized = (
    s.topTabFontSize !== DEFAULT_UI_ELEMENT_SIZING.topTabFontSize
    || s.topTabHeight !== DEFAULT_UI_ELEMENT_SIZING.topTabHeight
    || s.topTabIconSize !== DEFAULT_UI_ELEMENT_SIZING.topTabIconSize
  );

  if (topTabsCustomized) {
    // Automatically ensure tab height and toolbar row height accommodate larger
    // font or icon sizes so users do not have to manually coordinate multiple
    // sliders to prevent clipping.
    const effectiveTabHeight = Math.min(
      48,
      Math.max(s.topTabHeight, s.topTabFontSize + 14, s.topTabIconSize + 10),
    );
    const toolbarRowHeight = effectiveTabHeight + 8;
    const buttonSize = Math.max(28, effectiveTabHeight - 2);
    const iconBoxSize = Math.max(16, s.topTabIconSize + 2);
    const innerGlyphSize = Math.max(10, Math.round(iconBoxSize * 0.68));
    const maxTabWidth = Math.round(240 + Math.max(0, s.topTabFontSize - 12) * 10);
    // Sync the in-view terminal header bar (title + action icon group) with the
    // top tab bar sizing so both chrome bars stay visually cohesive.
    const terminalTopbarHeight = Math.max(32, effectiveTabHeight);
    const terminalTopbarExtra = Math.max(0, terminalTopbarHeight - 32);
    const terminalToolbarBtnSize = Math.max(24, Math.min(36, terminalTopbarHeight - 6));
    const terminalToolbarIconSize = Math.max(12, s.topTabIconSize - 2);

    blocks.push(
      `[data-section="top-tabs-toolbar-row"] {\n  height: ${toolbarRowHeight}px !important;\n}`,
      `[data-section="top-tabs-toolbar-actions"],\n[data-section="top-tabs-toolbar-actions"] [data-window-controls] {\n  height: ${buttonSize}px !important;\n}`,
      `html.platform-win32 [data-top-tabs-root][data-remove-top-tabs-drag-area="true"] :is([data-section="top-tabs-toolbar-row"], [data-section="top-tabs-toolbar-actions"], [data-window-controls], [data-section="top-tabs-toolbar-actions"] button) {\n  height: ${effectiveTabHeight}px !important;\n}`,
      `[data-section="top-tabs"] .netcatty-tab {\n  height: ${effectiveTabHeight}px !important;\n  font-size: ${s.topTabFontSize}px !important;\n  max-width: ${maxTabWidth}px !important;\n}`,
      `[data-section="top-tabs"] .netcatty-tab .h-4.w-4 {\n  width: ${iconBoxSize}px !important;\n  height: ${iconBoxSize}px !important;\n}`,
      `[data-section="top-tabs"] .netcatty-tab .h-2\\.5.w-2\\.5 {\n  width: ${innerGlyphSize}px !important;\n  height: ${innerGlyphSize}px !important;\n}`,
      `[data-section="top-tabs"] .netcatty-tab > svg,\n[data-section="top-tabs"] .netcatty-tab > div > svg,\n[data-section="top-tabs"] .netcatty-tab [data-tab-icon-slot] > svg {\n  width: ${s.topTabIconSize}px !important;\n  height: ${s.topTabIconSize}px !important;\n}`,
      `:where([data-section="top-tabs"] .top-tab-host-tree-toggle-slot[data-visible="true"]) {\n  width: ${buttonSize}px !important;\n}`,
      `[data-section="top-tabs"] button {\n  height: ${buttonSize}px !important;\n  min-width: ${buttonSize}px !important;\n}`,
      `[data-section="top-tabs"] button svg {\n  width: ${s.topTabIconSize}px !important;\n  height: ${s.topTabIconSize}px !important;\n}`,
      `[data-section="terminal-toolbar"].terminal-topbar {\n  min-height: ${terminalTopbarHeight}px !important;\n  font-size: ${s.topTabFontSize}px !important;\n}`,
      `[data-section="terminal-toolbar"].terminal-topbar span {\n  font-size: ${s.topTabFontSize}px !important;\n}`,
      `[data-section="terminal-toolbar"] button {\n  height: ${terminalToolbarBtnSize}px !important;\n  min-width: ${terminalToolbarBtnSize}px !important;\n}`,
      `[data-section="terminal-toolbar"] button svg {\n  width: ${terminalToolbarIconSize}px !important;\n  height: ${terminalToolbarIconSize}px !important;\n}`,
    );
    if (terminalTopbarExtra > 0) {
      blocks.push(
        `[data-terminal-host-info-bar="true"],\n[data-terminal-search-open="true"] {\n  margin-top: ${terminalTopbarExtra}px !important;\n}`,
      );
    }
  }

  if (s.hostTreeFontSize !== DEFAULT_UI_ELEMENT_SIZING.hostTreeFontSize) {
    // The fixed-size virtual list positions rows at a 28px stride.
    // Keep this font-only preference within that same row height.
    blocks.push(
      `[data-section="terminal-host-tree-sidebar"] [data-section="terminal-host-tree-sidebar-row"] {\n  font-size: ${s.hostTreeFontSize}px !important;\n  min-height: 28px !important;\n  line-height: 1.2 !important;\n}`,
    );
  }

  if (s.aiChatFontSize !== DEFAULT_UI_ELEMENT_SIZING.aiChatFontSize) {
    // Streamdown sets its own sizes; the code body even uses a zero-size
    // wrapper. Scale from the original 13px prose, not the immediate parent.
    const scale = (px: number) => Math.round(px * s.aiChatFontSize / DEFAULT_UI_ELEMENT_SIZING.aiChatFontSize);
    const reply = '.ai-chat-message-content[data-role="assistant"]';
    blocks.push(
      `.ai-chat-message-content,\n.ai-chat-message-content .ai-chat-plain-text {\n  font-size: ${s.aiChatFontSize}px !important;\n}`,
      `${reply} :is(pre, code, table) {\n  font-size: ${scale(12)}px !important;\n}`,
      `${reply} p code {\n  font-size: 85% !important;\n}`,
      `${reply} h1 {\n  font-size: ${scale(16)}px !important;\n}`,
      `${reply} :is(h2, h3) {\n  font-size: ${scale(14)}px !important;\n}`,
    );
  }

  return blocks.join('\n\n');
}

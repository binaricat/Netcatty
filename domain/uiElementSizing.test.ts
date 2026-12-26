import test from 'node:test';
import assert from 'node:assert/strict';
import {
  DEFAULT_UI_ELEMENT_SIZING,
  areUIElementSizingSettingsEqual,
  buildUIElementSizingCss,
  isDefaultUIElementSizing,
  normalizeUIElementSizingSettings,
} from './uiElementSizing.ts';

test('normalizeUIElementSizingSettings clamps out-of-range values and falls back on invalid inputs', () => {
  assert.deepEqual(normalizeUIElementSizingSettings(null), DEFAULT_UI_ELEMENT_SIZING);
  assert.deepEqual(
    normalizeUIElementSizingSettings({
      topTabFontSize: 99,
      topTabHeight: 5,
      topTabIconSize: 20.4,
      hostTreeFontSize: 'bad',
      aiChatFontSize: 16,
    }),
    {
      topTabFontSize: 18,
      topTabHeight: 28,
      topTabIconSize: 20,
      hostTreeFontSize: 14,
      aiChatFontSize: 16,
    },
  );
  assert.equal(isDefaultUIElementSizing(DEFAULT_UI_ELEMENT_SIZING), true);
  assert.equal(
    areUIElementSizingSettingsEqual(DEFAULT_UI_ELEMENT_SIZING, {
      ...DEFAULT_UI_ELEMENT_SIZING,
      topTabFontSize: 14,
    }),
    false,
  );
});

test('buildUIElementSizingCss returns empty string when all settings are default', () => {
  assert.equal(buildUIElementSizingCss(DEFAULT_UI_ELEMENT_SIZING), '');
  assert.equal(DEFAULT_UI_ELEMENT_SIZING.hostTreeFontSize, 14);
  for (const size of [12, 13, 15, 18]) {
    const css = buildUIElementSizingCss({ ...DEFAULT_UI_ELEMENT_SIZING, hostTreeFontSize: size });
    assert.ok(css.includes(`font-size: ${size}px !important;`));
  }
});

test('buildUIElementSizingCss automatically expands tab height and toolbar row when only font or icon size increases', () => {
  const css = buildUIElementSizingCss({
    ...DEFAULT_UI_ELEMENT_SIZING,
    topTabFontSize: 16,
  });
  assert.match(css, /\[data-section="top-tabs-toolbar-row"\]/);
  // Effective tab height >= 16 + 14 = 30px, toolbar row = 38px
  assert.match(css, /height: 30px !important;/);
  assert.match(css, /height: 38px !important;/);
  assert.match(css, /font-size: 16px !important;/);
  assert.match(css, /\.h-4\.w-4/);
  assert.match(css, /\[data-section="terminal-toolbar"\]\.terminal-topbar/);
  assert.doesNotMatch(css, /terminal-host-tree-sidebar/);
  assert.doesNotMatch(css, /\.ai-chat-message-content/);

  // When tab height exceeds the default 32px terminal topbar, emit extra offset so
  // the terminal header never overlaps the first terminal row.
  const tallCss = buildUIElementSizingCss({
    ...DEFAULT_UI_ELEMENT_SIZING,
    topTabHeight: 36,
    topTabIconSize: 20,
  });
  assert.match(tallCss, /\[data-terminal-host-info-bar="true"\]/);
  assert.match(tallCss, /margin-top: 4px !important;/);
  assert.match(tallCss, /data-terminal-search-open="true"/);
  assert.match(tallCss, /data-tab-icon-slot/);
  const maxCss = buildUIElementSizingCss({ ...DEFAULT_UI_ELEMENT_SIZING, topTabHeight: 44, topTabIconSize: 24 });
  assert.match(maxCss, /top-tabs-toolbar-actions"\][^{]*\{\s*height: 42px !important;/);
  assert.match(maxCss, /data-window-controls\]\s*\{\s*height: 42px !important;/);
  assert.match(maxCss, /data-remove-top-tabs-drag-area="true"\][^{]*\{\s*height: 44px !important;/);
  assert.match(maxCss, /top-tabs-toolbar-row"\]\s*\{\s*height: 52px !important;/);
});

test('only the visible host-tree slot expands to fit the enlarged toggle', () => {
  const css = buildUIElementSizingCss({ ...DEFAULT_UI_ELEMENT_SIZING, topTabHeight: 44, topTabIconSize: 24 });
  // The shipped [data-section="top-tabs-host-tree-toggle"] override must
  // win with width: 0 !important, even at the largest tab size.
  assert.match(css, /^:where\(\[data-section="top-tabs"\] \.top-tab-host-tree-toggle-slot\[data-visible="true"\]\)\s*\{\s*width: 42px !important;/m);
  assert.doesNotMatch(css, /top-tab-host-tree-toggle-slot\s*\{/);
});

test('assistant Markdown preserves relative sizes in code, tables and headings', () => {
  const css = buildUIElementSizingCss({ ...DEFAULT_UI_ELEMENT_SIZING, aiChatFontSize: 18 });
  assert.match(css, /data-role="assistant"\] :is\(pre, code, table\)\s*\{\s*font-size: 17px !important;/);
  assert.match(css, /p code\s*\{\s*font-size: 85% !important;/);
  assert.match(css, /h1\s*\{\s*font-size: 22px !important;/);
  assert.match(css, /:is\(h2, h3\)\s*\{\s*font-size: 19px !important;/);
});

test('buildUIElementSizingCss emits host tree and AI chat rules independently without touching settings or terminal', () => {
  const css = buildUIElementSizingCss({
    ...DEFAULT_UI_ELEMENT_SIZING,
    hostTreeFontSize: 15,
    aiChatFontSize: 16,
  });
  assert.doesNotMatch(css, /top-tabs/);
  assert.match(css, /\[data-section="terminal-host-tree-sidebar"\] \[data-section="terminal-host-tree-sidebar-row"\]/);
  assert.match(css, /font-size: 15px !important;/);
  assert.match(css, /\.ai-chat-message-content/);
  assert.match(css, /font-size: 16px !important;/);
  assert.match(css, /min-height: 28px !important;/);
  assert.match(css, /ai-chat-plain-text/);
});

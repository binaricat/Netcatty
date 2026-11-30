import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const topTabsSource = readFileSync(new URL('./TopTabs.tsx', import.meta.url), 'utf8');
const indexCss = readFileSync(new URL('../index.css', import.meta.url), 'utf8');

test('Windows top tabs remain clickable at the top edge unless the drag stripe is enabled', () => {
  assert.match(topTabsSource, /data-section="top-tabs-toolbar-row"/);
  assert.match(topTabsSource, /\{showTopTabsDragStrip && \(\s*<div className="absolute inset-x-0 top-0 h-1 app-drag pointer-events-auto z-10" style=\{dragRegionStyle\} aria-hidden \/>/);
  assert.match(
    indexCss,
    /html\.platform-win32\s+\[data-section="top-tabs-toolbar-row"\]\s*\{\s*height:\s*1\.75rem;/,
  );
});

const settingsStateDefaultsSource = readFileSync(new URL('../application/state/settingsStateDefaults.ts', import.meta.url), 'utf8');
const settingsAppearanceSource = readFileSync(new URL('./settings/tabs/SettingsAppearanceTab.tsx', import.meta.url), 'utf8');
const settingsStateSource = readFileSync(new URL('../application/state/useSettingsState.ts', import.meta.url), 'utf8');
const settingsStorageSyncSource = readFileSync(new URL('../application/state/settingsStorageSync.ts', import.meta.url), 'utf8');
const storageKeysSource = readFileSync(new URL('../infrastructure/config/storageKeys.ts', import.meta.url), 'utf8');

test('Windows top-edge drag stripe is opt-in', () => {
  assert.match(topTabsSource, /\{showTopTabsDragStrip && \(\s*<div className="absolute inset-x-0 top-0 h-1 app-drag pointer-events-auto z-10" style=\{dragRegionStyle\} aria-hidden \/>/);
  assert.match(topTabsSource, /showTopTabsDragStrip,/);
  assert.match(settingsStateDefaultsSource, /DEFAULT_SHOW_TOP_TABS_DRAG_STRIP\s*=\s*false/);
});

test('top tabs drag stripe can be turned back on in Appearance settings', () => {
  assert.match(settingsAppearanceSource, /appearance-vault-top-tabs-drag-strip/);
  assert.match(settingsAppearanceSource, /showTopTabsDragStrip/);
  assert.match(settingsAppearanceSource, /settings\.vault\.showTopTabsDragStrip/);
  assert.match(settingsAppearanceSource, /<Toggle checked=\{showTopTabsDragStrip\} onChange=\{setShowTopTabsDragStrip\} \/>/);
});


test('top tabs drag stripe preference persists and syncs between windows', () => {
  assert.match(storageKeysSource, /STORAGE_KEY_SHOW_TOP_TABS_DRAG_STRIP = ['"]netcatty_show_top_tabs_drag_strip_v1['"]/);
  assert.match(settingsStateSource, /localStorageAdapter\.readBoolean\(STORAGE_KEY_SHOW_TOP_TABS_DRAG_STRIP\)/);
  assert.match(settingsStateSource, /localStorageAdapter\.writeBoolean\(STORAGE_KEY_SHOW_TOP_TABS_DRAG_STRIP, enabled\)/);
  assert.match(settingsStorageSyncSource, /e\.key === STORAGE_KEY_SHOW_TOP_TABS_DRAG_STRIP[\s\S]*?setShowTopTabsDragStripState\(newValue\)/);
});

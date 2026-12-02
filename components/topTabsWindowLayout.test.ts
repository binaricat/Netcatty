import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const topTabsSource = readFileSync(new URL('./TopTabs.tsx', import.meta.url), 'utf8');
const indexCss = readFileSync(new URL('../index.css', import.meta.url), 'utf8');
const settingsStateDefaultsSource = readFileSync(new URL('../application/state/settingsStateDefaults.ts', import.meta.url), 'utf8');
const settingsChromeStoreSource = readFileSync(new URL('../application/state/settingsChromeStore.ts', import.meta.url), 'utf8');
const settingsAppearanceSource = readFileSync(new URL('./settings/tabs/SettingsAppearanceTab.tsx', import.meta.url), 'utf8');
const settingsStateSource = readFileSync(new URL('../application/state/useSettingsState.ts', import.meta.url), 'utf8');
const settingsStorageSyncSource = readFileSync(new URL('../application/state/settingsStorageSync.ts', import.meta.url), 'utf8');
const storageKeysSource = readFileSync(new URL('../infrastructure/config/storageKeys.ts', import.meta.url), 'utf8');

test('Windows top-tabs keep the original drag area unless the user removes it', () => {
  assert.match(topTabsSource, /data-remove-top-tabs-drag-area=\{removeTopTabsDragArea \? 'true' : undefined\}/);
  assert.match(topTabsSource, /\{!removeTopTabsDragArea && \(\s*<div className="absolute inset-x-0 top-0 h-1 app-drag pointer-events-auto z-10" style=\{dragRegionStyle\} aria-hidden \/>/);
  assert.match(topTabsSource, /className="h-9 flex items-end gap-0 app-drag overflow-visible"/);
  assert.match(indexCss, /html\.platform-win32 \[data-top-tabs-root\]\[data-remove-top-tabs-drag-area="true"\] \[data-section="top-tabs-toolbar-row"\]\s*\{\s*height:\s*1\.75rem;/);
});

test('removing the top-tabs drag area is off by default', () => {
  assert.match(settingsStateDefaultsSource, /DEFAULT_REMOVE_TOP_TABS_DRAG_AREA\s*=\s*false/);
  assert.match(settingsChromeStoreSource, /removeTopTabsDragArea: false/);
});

test('top-tabs drag-area removal is available in Appearance settings', () => {
  assert.match(settingsAppearanceSource, /appearance-vault-remove-top-tabs-drag-area/);
  assert.match(settingsAppearanceSource, /settings\.vault\.removeTopTabsDragArea/);
  assert.match(settingsAppearanceSource, /<Toggle checked=\{removeTopTabsDragArea\} onChange=\{setRemoveTopTabsDragArea\} \/>/);
});

test('top-tabs drag-area removal preference persists and syncs between windows', () => {
  assert.match(storageKeysSource, /STORAGE_KEY_REMOVE_TOP_TABS_DRAG_AREA = ['"]netcatty_remove_top_tabs_drag_area_v1['"]/);
  assert.match(settingsStateSource, /localStorageAdapter\.readBoolean\(STORAGE_KEY_REMOVE_TOP_TABS_DRAG_AREA\)/);
  assert.match(settingsStateSource, /localStorageAdapter\.writeBoolean\(STORAGE_KEY_REMOVE_TOP_TABS_DRAG_AREA, enabled\)/);
  assert.match(settingsStorageSyncSource, /e\.key === STORAGE_KEY_REMOVE_TOP_TABS_DRAG_AREA[\s\S]*?setRemoveTopTabsDragAreaState\(newValue\)/);
});

import React from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
// Match the application entry point for code and numeric labels. Otherwise
// Chromium silently falls back to the machine's default monospace face.
import '@fontsource/jetbrains-mono/400.css';
import '@fontsource/jetbrains-mono/500.css';
import '@fontsource/jetbrains-mono/600.css';
import '../../index.css';
import { PluginRemoteSurface } from '../../components/plugins/PluginRemoteSurface';
import { getUiThemeById } from '../../infrastructure/config/uiThemes';
import {
  applyThemeTokens,
  DEFAULT_DARK_UI_THEME,
  DEFAULT_LIGHT_UI_THEME,
} from '../../application/state/settingsStateDefaults';

const root = createRoot(document.getElementById('root'));
const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
window.renderFixture = async ({ tree, css, assets, theme, locale, expectedText }) => {
  const preset = getUiThemeById(theme, theme === 'dark' ? DEFAULT_DARK_UI_THEME : DEFAULT_LIGHT_UI_THEME);
  applyThemeTokens(theme, theme, preset.tokens, 'theme', '');
  document.documentElement.lang = locale;
  document.documentElement.style.setProperty('--font-sans', 'system-ui, sans-serif');
  const failed = [];
  const loadImage = async (path) => {
    if (!Object.hasOwn(assets, path)) {
      failed.push(path);
      throw new Error('Missing fixture image');
    }
    return assets[path];
  };
  flushSync(() => root.render(null));
  // The production component uses a closed shadow root. Observe this single
  // mount, like PluginRemoteSurface.test.tsx, without changing the root mode.
  const attach = Element.prototype.attachShadow;
  let content;
  Element.prototype.attachShadow = function (options) {
    const shadow = attach.call(this, options);
    if (this.parentElement?.hasAttribute('data-plugin-remote-surface')) content ??= shadow;
    return shadow;
  };
  try {
    flushSync(() =>
      root.render(<PluginRemoteSurface tree={tree} css={css} loadImage={loadImage} onEvent={() => {}} />),
    );
  } finally {
    Element.prototype.attachShadow = attach;
  }
  const surface = document.querySelector('[data-plugin-remote-surface]');
  if (!surface || !content) throw new Error('Rejected fixture: ' + document.body.innerText.slice(0, 160));
  const editor = JSON.stringify(tree).includes('"data-plugin-widget":"code-editor"');
  // Legacy editors mount outside the shadow root, in the surface's light DOM.
  const hasEditor = () => surface.querySelector('.monaco-editor') || content.querySelector('.monaco-editor');
  for (let attempt = 0; attempt < 100; attempt++) {
    await delay(50);
    if (!editor || hasEditor()) break;
  }
  const mono = await document.fonts.load('12px "JetBrains Mono"', '0');
  if (!mono.length) throw new Error('Missing bundled monospace font');
  await document.fonts.ready;
  await delay(250);
  // The old -apple-system alias can silently select Helvetica. Record a
  // real advance as well as the declared family to detect that fallback.
  const probe = document.createElement('canvas').getContext('2d');
  probe.font = '12px ' + getComputedStyle(surface).fontFamily;
  const fontAdvance = probe.measureText('Query History').width;
  const rendered = [...content.children]
    .filter((node) => node.matches('[data-netcatty-remote-node]'))
    .map((node) => node.innerText)
    .join(' ');
  if (failed.length || /Unable to (render|display|load)/.test(surface.innerText + rendered))
    throw new Error('Incomplete surface ' + failed.join(','));
  if (editor && !hasEditor()) throw new Error('Missing editor');
  if (expectedText && !rendered.toLowerCase().includes(expectedText.toLowerCase()))
    throw new Error('Localized checkpoint missing from rendered view: ' + expectedText);
  return {
    theme: preset.id,
    locale: document.documentElement.lang,
    font: getComputedStyle(surface).fontFamily,
    fontAdvance,
    width: surface.clientWidth,
    height: surface.clientHeight,
    scale: devicePixelRatio,
    editor,
  };
};

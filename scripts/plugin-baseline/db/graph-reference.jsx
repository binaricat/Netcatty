// Runs only in an offline Electron test window. The fixture, style sheet,
// translator, graph component and layout model are shared with the SDK build.
import React from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { getUiThemeById } from 'electron-source/infrastructure/config/uiThemes';
import {
  applyThemeTokens,
  DEFAULT_DARK_UI_THEME,
  DEFAULT_LIGHT_UI_THEME,
} from 'electron-source/application/state/settingsStateDefaults';
import { GraphFixture } from './fixture';
import './style.css';

const root = createRoot(document.querySelector('#root'));
const frame = () => new Promise(resolve => requestAnimationFrame(resolve));
const rect = element => element.getBoundingClientRect().toJSON();
const geometry = selector => Array.from(document.querySelectorAll(selector), element => ({
  text: element.innerText, transform: element.style.transform, rect: rect(element),
}));

window.renderGraph = async (theme, locale, zoomIn, selected, keyboard = false) => {
  const preset = getUiThemeById(theme, theme === 'dark' ? DEFAULT_DARK_UI_THEME : DEFAULT_LIGHT_UI_THEME);
  applyThemeTokens(theme, theme, preset.tokens, 'theme', '');
  document.documentElement.lang = locale;
  document.documentElement.style.setProperty('--font-sans', 'system-ui, sans-serif');
  document.documentElement.style.setProperty('--font-mono', '"JetBrains Mono", monospace');
  flushSync(() => root.render(null));
  flushSync(() => root.render(<GraphFixture environment={{ theme, locale }} keyboard={keyboard} />));
  await document.fonts.ready;
  await frame();
  await frame();
  if (zoomIn) {
    const button = [...document.querySelectorAll('.ndb-graph-ctrl-btn')].find(el => el.innerText === '+');
    button.click();
    await frame();
    await frame();
  }
  if (selected) {
    // Match the 87% native capture's pointer target in viewport coordinates.
    const node = document.elementFromPoint(282, 103)?.closest('.ndb-graph-node');
    if (node?.innerText !== 'A') throw new Error('Node A moved away from the fixture click');
    node.click();
    await frame();
    // Wait for the selection transitions (background and shadow, 120 ms
    // in the V1 stylesheet) rather than sampling a frame mid-animation.
    await Promise.all(node.getAnimations().map(animation => animation.finished));
    await frame();
    if (!getComputedStyle(node).boxShadow.endsWith(' 4px'))
      throw new Error('Node A did not finish its selection transition');
  }
  const stage = document.querySelector('[role=application]');
  return {
    theme: preset.id, locale,
    stage: rect(stage),
    label: stage.getAttribute('aria-label'),
    world: document.querySelector('.ndb-graph-world').style.transform,
    zoom: document.querySelector('.ndb-graph-zoom-readout').innerText,
    nodes: geometry('.ndb-graph-node'),
    edges: geometry('.ndb-graph-edge-line'),
    selection: document.querySelector('.ndb-graph-node.is-selected')?.innerText ?? null,
    labels: Array.from(document.querySelectorAll('.ndb-graph-edge-label'), el => {
      const css = getComputedStyle(el);
      const matrix = new DOMMatrixReadOnly(css.transform);
      return {
        text: el.innerText, rect: rect(el), color: css.color,
        angle: Math.atan2(matrix.b, matrix.a) * 180 / Math.PI,
      };
    }),
    controls: geometry('.ndb-graph-ctrl-btn'),
  };
};

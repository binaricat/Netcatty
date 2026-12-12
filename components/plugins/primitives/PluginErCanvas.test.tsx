import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import React from 'react';
import { ER_CARD_WIDTH, erCardHeight } from './erFormat';
import type { ErRect } from './erFormat';
import type { PluginErTable } from './types';

function position(element: Element) {
  const match = element.getAttribute('transform')?.match(/translate\(([-\d.]+), ([-\d.]+)\)/);
  assert.ok(match);
  return { x: Number(match[1]), y: Number(match[2]) };
}

function assertNoOverlap(label: ErRect, cards: ErRect[]) {
  for (const card of cards) {
    assert.ok(label.x + label.width < card.x || label.x > card.x + card.width
      || label.y + label.height < card.y || label.y > card.y + card.height,
    `label ${JSON.stringify(label)} overlaps card ${JSON.stringify(card)}`);
  }
}

test('ER hover labels stay in corridors through drag, zoom, fit, reset, and SVG export', async () => {
  const dom = new JSDOM('<!doctype html><body><div id="root"></div></body>', { pretendToBeVisual: true });
  const saved = new Map<string, PropertyDescriptor | undefined>();
  const install = (key: string, value: unknown) => {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value });
  };
  for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent']) {
    install(key, key === 'window' ? dom.window : dom.window[key as keyof typeof dom.window]);
  }
  install('requestAnimationFrame', dom.window.requestAnimationFrame.bind(dom.window));
  install('cancelAnimationFrame', dom.window.cancelAnimationFrame.bind(dom.window));
  install('IS_REACT_ACT_ENVIRONMENT', true);
  dom.window.HTMLElement.prototype.getBoundingClientRect = () => new dom.window.DOMRect(0, 0, 1200, 600);
  const { act } = await import('react');
  const { createRoot } = await import('react-dom/client');
  const { PluginErCanvas } = await import('./PluginErCanvas');
  const root = createRoot(document.getElementById('root')!);
  let tables: PluginErTable[] = [
    { name: 'customers', schema: 'main', columns: [{ name: 'id', type: 'int4', isPk: true }, { name: 'email', type: 'TEXT' }] },
    { name: 'orders', schema: 'main', columns: [{ name: 'id', type: 'int4', isPk: true }, { name: 'customer_id', type: 'int4', isPk: true, isFk: true }] },
  ];
  const relations = [{ fromTable: 'main.orders', fromColumn: 'customer_id', toTable: 'main.customers', toColumn: 'id', onDelete: 'CASCADE' }];
  let exported = '';
  const render = async () => {
    await act(async () => root.render(<PluginErCanvas tables={tables} relations={relations} onWidgetEvent={(name, detail) => {
      if (name === 'exportSvg') exported = String(detail?.svg);
    }} />));
    await act(async () => { await new Promise((resolve) => setTimeout(resolve, 30)); });
  };
  const card = (name: string) => document.querySelector(`[data-er-table="${name}"]`)!;
  const cards = () => tables.map((table) => ({ ...position(card(table.name)), width: ER_CARD_WIDTH, height: erCardHeight(table) }));
  const label = () => document.querySelector('[data-er-relation-label]');
  const assertSafeLabel = () => {
    const group = label();
    assert.ok(group);
    const rect = group.querySelector('rect')!;
    const bbox = { ...position(group), width: Number(rect.getAttribute('width')), height: Number(rect.getAttribute('height')) };
    assertNoOverlap(bbox, cards());
    assert.equal(group.querySelector('svg')?.getAttribute('overflow'), 'hidden');
    assert.equal(group.getAttribute('pointer-events'), 'none');
    // Label paints after every card, with all geometry in the same viewport.
    for (const table of tables) assert.ok(card(table.name).compareDocumentPosition(group) & dom.window.Node.DOCUMENT_POSITION_FOLLOWING);
    return bbox;
  };
  const click = async (name: string) => {
    await act(async () => document.querySelector(`[aria-label="${name}"]`)!.dispatchEvent(new dom.window.MouseEvent('click', { bubbles: true })));
  };
  const zoom = () => Number(document.querySelector('[data-er-table]')!.parentElement!.getAttribute('transform')!.match(/scale\(([^)]+)\)/)![1]);
  const dragTo = async (name: string, x: number, y: number) => {
    const origin = position(card(name));
    const scale = zoom();
    await act(async () => card(name).dispatchEvent(new dom.window.MouseEvent('pointerdown', { bubbles: true, button: 0, clientX: 0, clientY: 0 })));
    await act(async () => dom.window.dispatchEvent(new dom.window.MouseEvent('pointermove', { clientX: (x - origin.x) * scale, clientY: (y - origin.y) * scale })));
    await act(async () => dom.window.dispatchEvent(new dom.window.MouseEvent('pointerup')));
  };
  try {
    await render();
    assert.equal(label(), null);
    await act(async () => document.querySelector('[data-er-relation] path')!.dispatchEvent(new dom.window.MouseEvent('pointerover', { bubbles: true })));
    const initial = position(card('orders'));
    const fullLabel = assertSafeLabel();
    assert.equal(label()!.textContent, 'customer_id -> id (ON DELETE CASCADE)');
    assert.ok(initial.x - position(card('customers')).x - ER_CARD_WIDTH > fullLabel.width);

    // The reported three-table layout also keeps a vertical corridor.
    tables = [...tables, { name: 'products', schema: 'main', columns: [{ name: 'id', type: 'int4', isPk: true }] }];
    await render();
    assertSafeLabel();
    assert.ok(position(card('products')).y - position(card('customers')).y - erCardHeight(tables[0]) >= 80);
    await click('Zoom in');
    assertSafeLabel();
    const left = position(card('customers'));
    await dragTo('orders', left.x + ER_CARD_WIDTH + 100, left.y);
    assertSafeLabel();
    assert.match(label()!.textContent!, /\.\.\.$/);
    assert.ok(Number(label()!.querySelector('rect')!.getAttribute('width')) < fullLabel.width);
    await click('Fit to view');
    assertSafeLabel();
    await dragTo('orders', left.x + ER_CARD_WIDTH + 40, left.y);
    assert.equal(label(), null);
    await dragTo('orders', left.x + 100, left.y);
    assert.equal(label(), null);

    // The live and exported edge layers exclude every card, including overlaps.
    const relation = document.querySelector('[data-er-relation]')!;
    const maskId = relation.getAttribute('mask')!.slice(5, -1);
    const mask = document.getElementById(maskId)!;
    assert.equal(mask.querySelectorAll('rect[fill="black"]').length, tables.length);
    await click('Export SVG');
    const svg = new dom.window.DOMParser().parseFromString(exported, 'image/svg+xml');
    assert.equal(svg.querySelector('parsererror'), null);
    assert.equal(svg.querySelectorAll('mask rect[fill="black"]').length, tables.length);
    assert.ok(svg.querySelector('g[mask] path'));
    assert.equal(svg.querySelector('g[mask] text'), null);
    const exportedCards = [...svg.querySelectorAll('mask rect[fill="black"]')];
    for (const [index, bounds] of cards().entries()) {
      for (const key of ['x', 'y', 'width', 'height'] as const) assert.equal(Number(exportedCards[index].getAttribute(key)), bounds[key]);
    }
    await click('Reset layout');
    await act(async () => { await new Promise((resolve) => setTimeout(resolve, 30)); });
    assert.deepEqual(position(card('orders')), initial);
    assertSafeLabel();
    assert.ok(Number.isFinite(zoom()) && zoom() > 0);
  } finally {
    await act(async () => root.unmount());
    dom.window.close();
    for (const [key, descriptor] of saved) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else Reflect.deleteProperty(globalThis, key);
    }
  }
});

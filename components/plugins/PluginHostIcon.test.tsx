import test from 'node:test';
import assert from 'node:assert/strict';
import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { pluginHostIcons, PluginHostIcon } from './PluginHostIcon';
import { HOST_ICON_NAMES } from '../../domain/pluginRemoteTreePolicy.cjs';
test('every policy icon maps to an original host Lucide and unknown names stay empty', () => {
  assert.deepEqual(Object.keys(pluginHostIcons).sort(), [...HOST_ICON_NAMES].sort());
  for (const name of HOST_ICON_NAMES) {
    const markup = renderToStaticMarkup(<PluginHostIcon name={name} />);
    assert.match(markup, /<svg/); assert.match(markup, /aria-hidden="true"/);
    assert.doesNotMatch(markup, /(?:href|src)=/);
  }
  for (const name of ['__proto__', 'constructor', '../Database', '<svg>']) assert.equal(renderToStaticMarkup(<PluginHostIcon name={name} />), '');
});

import assert from 'node:assert/strict';
import test from 'node:test';
import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';

import { BackgroundImageLayer } from './BackgroundImageLayer';

const DATA_URL = 'data:image/png;base64,AAAA';

test('background layer renders the fill layout', () => {
  const markup = renderToStaticMarkup(
    <BackgroundImageLayer
      dataUrl={DATA_URL}
      fitMode="cover"
      blurPx={0}
      opacity={0.3}
    />,
  );

  assert.match(markup, /aria-hidden="true"/);
  assert.match(markup, /alt=""/);
  assert.match(markup, /draggable="false"/);
  assert.match(markup, /width:100%/);
  assert.match(markup, /height:auto/);
  assert.match(markup, /top:50%/);
  assert.match(markup, /transform:translateY\(-50%\)/);
  assert.match(markup, /opacity:0\.3/);
  assert.doesNotMatch(markup, /filter:blur/);
});

test('background layer renders contain mode with blur and z-index override', () => {
  const markup = renderToStaticMarkup(
    <BackgroundImageLayer
      dataUrl={DATA_URL}
      fitMode="contain"
      blurPx={4}
      opacity={0.5}
      className="-z-10"
    />,
  );

  assert.match(markup, /height:100%/);
  assert.match(markup, /object-fit:contain/);
  assert.match(markup, /transform:scale\(1\.04\)/);
  assert.match(markup, /filter:blur\(4px\)/);
  assert.match(markup, /-z-10/);
  assert.doesNotMatch(markup, / z-0/);
});

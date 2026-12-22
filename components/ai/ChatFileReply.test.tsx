import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import assert from 'node:assert/strict';
import test from 'node:test';

import { I18nProvider } from '../../application/i18n/I18nProvider';
import { ChatFileReply } from './ChatFileReply';

test('a completed reply has file actions but a streaming reply does not', () => {
  const content = '```netcatty-file\n{"name":"report.md","content":"# Example content"}\n```';
  const render = (isAnimating: boolean) => renderToStaticMarkup(
    <I18nProvider locale="en"><ChatFileReply content={content} isAnimating={isAnimating} /></I18nProvider>,
  );
  const completed = render(false);
  assert.match(completed, /data-chat-text-file/);
  assert.match(completed, /report\.md/);
  assert.match(completed, /Save as/);
  assert.match(completed, /Preview/);
  assert.doesNotMatch(completed, /# Example content/);
  assert.doesNotMatch(render(true), /data-chat-text-file/);
});

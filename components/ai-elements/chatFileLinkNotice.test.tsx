import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import assert from 'node:assert/strict';
import test from 'node:test';

import { MessageResponse } from './messageResponse';

const render = (source: string) => renderToStaticMarkup(<MessageResponse mode="static">{source}</MessageResponse>);

test('file path notices do not create navigable links and distinguish the source', () => {
  const markup = render('[Local](file:///D:/Temp/report.md) / [Sandbox](sandbox:/mnt/data/report.csv) / [SSH][r]\n\n[r]: sftp://build.example/tmp/report.md');
  for (const kind of ['local', 'sandbox', 'remote']) assert.match(markup, new RegExp(`data-chat-file-link="${kind}"`));
  assert.equal((markup.match(/data-chat-file-link=/g) ?? []).length, 3);
  assert.doesNotMatch(markup, /<a\b|href=|\[blocked\]/);
});

test('ordinary web links still use Streamdown and unsafe schemes remain inert', () => {
  const markup = render('[Web](https://example.com/report) / [Local service](http://127.0.0.1:3000/report) / [Unsafe](javascript:alert%281%29)');
  assert.match(markup, /data-streamdown="link"/);
  assert.match(markup, /data-chat-file-link="blocked"/);
  assert.doesNotMatch(markup, /href="javascript:|\[blocked\]/);
});

test('code stays untouched and remote link credentials are not exposed by a notice', () => {
  const markup = render('`[Example](sandbox:/example.md)` / [Report](sftp://user:secret@build.example/tmp/r.md)');
  assert.match(markup, /\[Example\]\(sandbox:\/example\.md\)/);
  assert.doesNotMatch(markup, /data-chat-file-link="remote"|secret/);
});

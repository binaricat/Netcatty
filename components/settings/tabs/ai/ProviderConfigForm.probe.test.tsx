import test from 'node:test';
import assert from 'node:assert/strict';
import React, { act } from 'react';
import { JSDOM } from 'jsdom';
import { I18nProvider } from '../../../../application/i18n/I18nProvider';
import { TooltipProvider } from '../../../ui/tooltip';
import { ProviderConfigForm } from './ProviderConfigForm';
import type { ProviderConfig } from '../../../../infrastructure/ai/types';

function setInputValue(input: HTMLInputElement, value: string): void {
  const nativeSetter = Object.getOwnPropertyDescriptor(
    input.ownerDocument.defaultView!.HTMLInputElement.prototype,
    'value',
  )?.set;
  nativeSetter?.call(input, value);
  input.dispatchEvent(new input.ownerDocument.defaultView!.Event('input', { bubbles: true }));
}

async function withFormHarness(
  provider: ProviderConfig,
  bridge: Record<string, unknown>,
  run: (ctx: {
    document: Document;
    findButton: (label: string) => HTMLButtonElement;
    getStatus: () => HTMLElement | null;
    getModelInput: () => HTMLInputElement;
  }) => Promise<void>,
): Promise<void> {
  const dom = new JSDOM('<div id="root"></div>', { url: 'http://localhost' });
  const previous = new Map<string, PropertyDescriptor | undefined>();
  const globals = {
    window: dom.window,
    document: dom.window.document,
    navigator: dom.window.navigator,
    HTMLElement: dom.window.HTMLElement,
    Event: dom.window.Event,
    IS_REACT_ACT_ENVIRONMENT: true,
  };
  for (const [name, value] of Object.entries(globals)) {
    previous.set(name, Object.getOwnPropertyDescriptor(globalThis, name));
    Object.defineProperty(globalThis, name, { configurable: true, writable: true, value });
  }
  Object.assign(dom.window, { netcatty: bridge });
  const { createRoot } = await import('react-dom/client');
  const root = createRoot(dom.window.document.getElementById('root')!);
  try {
    await act(async () => {
      root.render(
        <I18nProvider locale="en">
          <TooltipProvider>
            <ProviderConfigForm provider={provider} onSave={() => {}} onCancel={() => {}} />
          </TooltipProvider>
        </I18nProvider>,
      );
    });
    const findButton = (label: string) => {
      const btn = [...dom.window.document.querySelectorAll('button')].find(
        (button) => button.textContent?.trim() === label,
      );
      assert.ok(btn, `Expected button "${label}"`);
      return btn;
    };
    const getStatus = () => dom.window.document.querySelector('[role="status"]');
    const getModelInput = () => {
      const input = dom.window.document.querySelector<HTMLInputElement>(
        'input[placeholder="Search or type model ID..."], input[placeholder*="gpt-4o"]',
      );
      assert.ok(input, 'Expected default model input');
      return input;
    };
    await run({ document: dom.window.document, findButton, getStatus, getModelInput });
  } finally {
    await act(async () => root.unmount());
    dom.window.close();
    for (const [name, descriptor] of previous) {
      if (descriptor) Object.defineProperty(globalThis, name, descriptor);
      else Reflect.deleteProperty(globalThis, name);
    }
  }
}

test('editing defaultModel invalidates previous Connected status and re-testing validates the new model', async () => {
  const calls: Array<{ url: string; method?: string; body?: string }> = [];
  await withFormHarness(
    {
      id: 'openai-1',
      name: 'OpenAI',
      providerId: 'openai',
      baseURL: 'https://api.openai.com/v1',
      apiKey: 'sk-live-test',
      defaultModel: 'gpt-4o',
      enabled: true,
    },
    {
      credentialsDecrypt: async (v: string) => v,
      aiAllowlistAddHost: async () => ({ ok: true }),
      aiFetch: async (url: string, method?: string, _headers?: Record<string, string>, body?: string) => {
        calls.push({ url, method, body });
        if (method === 'GET') {
          return {
            ok: true,
            status: 200,
            data: JSON.stringify({ data: [{ id: 'gpt-4o' }, { id: 'gpt-4o-mini' }] }),
          };
        }
        return {
          ok: false,
          status: 404,
          data: JSON.stringify({
            error: {
              message: "The model 'gpt-4o-invalid' does not exist",
              code: 'model_not_found',
            },
          }),
        };
      },
    },
    async ({ findButton, getStatus, getModelInput }) => {
      // 1. Valid model in /models -> 1 GET request only, shows Connected.
      calls.length = 0;
      await act(async () => {
        findButton('Test').click();
      });
      assert.equal(calls.length, 1);
      assert.equal(calls[0]?.method, 'GET');
      assert.match(getStatus()?.textContent ?? '', /^Connected \(\d+ ms\)$/);

      // 2. Editing defaultModel must immediately clear stale Connected status.
      await act(async () => {
        setInputValue(getModelInput(), 'gpt-4o-invalid');
      });
      assert.equal(getStatus(), null);

      // 3. Re-testing probes the invalid model and shows a clear failure.
      calls.length = 0;
      await act(async () => {
        findButton('Test').click();
      });
      assert.equal(calls.length, 2);
      assert.equal(calls[0]?.method, 'GET');
      assert.equal(calls[1]?.url, 'https://api.openai.com/v1/chat/completions');
      assert.equal(calls[1]?.method, 'POST');
      assert.equal(JSON.parse(calls[1]?.body ?? '{}').model, 'gpt-4o-invalid');
      assert.match(
        getStatus()?.textContent ?? '',
        /Failed \(The model 'gpt-4o-invalid' does not exist\)/,
      );
    },
  );
});

test('switching OpenAI API format clears stale probe status and routes Step 2 to /responses', async () => {
  const calls: Array<{ url: string; method?: string; body?: string }> = [];
  await withFormHarness(
    {
      id: 'custom-1',
      name: 'Relay',
      providerId: 'custom',
      style: 'openai',
      baseURL: 'https://relay.example/v1',
      apiKey: 'sk-relay',
      defaultModel: 'gpt-5-custom',
      enabled: true,
    },
    {
      credentialsDecrypt: async (v: string) => v,
      aiAllowlistAddHost: async () => ({ ok: true }),
      aiFetch: async (url: string, method?: string, _headers?: Record<string, string>, body?: string) => {
        calls.push({ url, method, body });
        if (method === 'GET') {
          return { ok: false, status: 404, data: 'Not Found' };
        }
        return {
          ok: true,
          status: 200,
          data: JSON.stringify({ id: 'ok', error: null }),
        };
      },
    },
    async ({ findButton, getStatus }) => {
      await act(async () => {
        findButton('Test').click();
      });
      assert.equal(calls.at(-1)?.url, 'https://relay.example/v1/chat/completions');
      assert.match(getStatus()?.textContent ?? '', /^Connected \(\d+ ms\)$/);

      // Switching OpenAI API format invalidates the previous probe status.
      await act(async () => {
        findButton('Responses').click();
      });
      assert.equal(getStatus(), null);

      await act(async () => {
        findButton('Test').click();
      });
      assert.equal(calls.at(-1)?.url, 'https://relay.example/v1/responses');
      assert.equal(JSON.parse(calls.at(-1)?.body ?? '{}').model, 'gpt-5-custom');
      assert.match(getStatus()?.textContent ?? '', /^Connected \(\d+ ms\)$/);
    },
  );
});

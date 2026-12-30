import { route } from './api.mjs';
import html from './dist/admin.html';
export default {
  async fetch(req, env, ctx) {
    try {
      return await route(req, env, ctx, html);
    } catch {
      return new Response('Service unavailable', { status: 503, headers: { 'Cache-Control': 'no-store' } });
    }
  },
};

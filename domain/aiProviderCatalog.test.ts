import assert from 'node:assert/strict';
import test from 'node:test';

import { PROVIDER_PRESETS, type AIProviderId } from '../infrastructure/ai/types.ts';
import {
  PROVIDER_CATALOG,
  PROVIDER_CATALOG_BY_ID,
  PROVIDER_CATALOG_CATEGORY_ORDER,
  countProviderCatalogByTab,
  extractProviderDomain,
  filterProviderCatalog,
  groupProviderCatalog,
} from './aiProviderCatalog.ts';

test('PROVIDER_CATALOG covers every AIProviderId exactly once', () => {
  const presetIds = (Object.keys(PROVIDER_PRESETS) as AIProviderId[]).sort();
  const catalogIds = PROVIDER_CATALOG.map((entry) => entry.providerId).sort();
  assert.deepEqual(catalogIds, presetIds);
  assert.equal(new Set(catalogIds).size, catalogIds.length);
});

test('sponsor section leads the grouped catalog and includes HuaLongAI and ZhenAPI', () => {
  const sections = groupProviderCatalog(PROVIDER_CATALOG);
  assert.equal(sections[0]?.category, 'sponsor');
  assert.deepEqual(
    sections.map((section) => section.category),
    [...PROVIDER_CATALOG_CATEGORY_ORDER],
  );
  const hualong = PROVIDER_CATALOG_BY_ID.hualong;
  assert.equal(hualong.isSponsor, true);
  assert.equal(hualong.sponsorUrl, 'https://netcatty.hualong-ai.com/');
  assert.equal(hualong.domain, 'api.hualong.online');

  const zhenapi = PROVIDER_CATALOG_BY_ID.zhenapi;
  assert.equal(zhenapi.isSponsor, true);
  assert.equal(zhenapi.sponsorUrl, 'https://zhenapi.ai/p/netcatty');
  assert.equal(zhenapi.domain, 'api.zhenapi.ai');

  const marucode = PROVIDER_CATALOG_BY_ID.marucode;
  assert.equal(marucode.isSponsor, true);
  assert.equal(marucode.sponsorUrl, 'https://api.muteki.site/register?aff=NETCATTY');
  assert.equal(marucode.domain, 'api.muteki.site');
});

test('filterProviderCatalog matches by alias, domain, localized name, and multi-token query', () => {
  const byAlias = filterProviderCatalog(PROVIDER_CATALOG, 'tongyi', PROVIDER_PRESETS);
  assert.deepEqual(byAlias.map((e) => e.providerId), ['qwen']);

  const byDomain = filterProviderCatalog(PROVIDER_CATALOG, 'hualong.online', PROVIDER_PRESETS);
  assert.deepEqual(byDomain.map((e) => e.providerId), ['hualong']);

  const byLocalized = filterProviderCatalog(
    PROVIDER_CATALOG,
    '华龙',
    PROVIDER_PRESETS,
    (entry) => ({
      displayName: entry.providerId === 'hualong' ? '华龙算力 (HuaLongAI)' : PROVIDER_PRESETS[entry.providerId].name,
    }),
  );
  assert.deepEqual(byLocalized.map((e) => e.providerId), ['hualong']);

  const multiToken = filterProviderCatalog(PROVIDER_CATALOG, 'hualong claude', PROVIDER_PRESETS);
  assert.deepEqual(multiToken.map((e) => e.providerId), ['hualong']);

  const zhenByDomain = filterProviderCatalog(PROVIDER_CATALOG, 'zhenapi.ai', PROVIDER_PRESETS);
  assert.deepEqual(zhenByDomain.map((e) => e.providerId), ['zhenapi']);

  const maruByDomain = filterProviderCatalog(PROVIDER_CATALOG, 'muteki.site', PROVIDER_PRESETS);
  assert.deepEqual(maruByDomain.map((e) => e.providerId), ['marucode']);
});

test('countProviderCatalogByTab returns accurate per-category and total counts', () => {
  const counts = countProviderCatalogByTab(PROVIDER_CATALOG);
  assert.equal(counts.all, PROVIDER_CATALOG.length);
  assert.equal(counts.sponsor, 3);
  assert.equal(counts.official, 3);
  assert.equal(counts.gateway, 2);
  assert.equal(counts.cn, 6);
  assert.equal(counts.local_custom, 2);
});

test('extractProviderDomain preserves non-default port for local hosts', () => {
  assert.equal(extractProviderDomain('http://localhost:11434/v1'), 'localhost:11434');
  assert.equal(extractProviderDomain('https://api.hualong.online/v1'), 'api.hualong.online');
  assert.equal(extractProviderDomain(''), '');
});

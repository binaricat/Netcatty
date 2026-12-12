"use strict";

const { createHash } = require("node:crypto");
const { isIP } = require("node:net");

const OFFICIAL_ORIGIN = "https://plugins.netcatty.app";
const OFFICIAL_SOURCE = Object.freeze({ id: "official", kind: "official", name: "Netcatty marketplace", origin: OFFICIAL_ORIGIN });
const LOCAL_SOURCE = Object.freeze({ id: "local", kind: "local", name: "Local import", origin: null });
// Host-owned first-party maintenance authority, derived from the trusted official
// marketplace source + official GitHub owner + official plugin ID namespace + publisher.
// Adding a new official plugin under binaricat/* no longer requires updating the app binary.
const OFFICIAL_REPOSITORY_OWNERS = Object.freeze(["binaricat"]);
const OFFICIAL_ID_PREFIXES = Object.freeze(["com.binaricat.", "com.netcatty."]);
const OFFICIAL_PUBLISHERS = Object.freeze(["binaricat", "netcatty"]);
const REPOSITORY_PATTERN = /^([A-Za-z0-9-]+)\/([A-Za-z0-9._-]+)$/;
const hash = (value) => createHash("sha256").update(value).digest("hex");
const { parsePluginGitHubRepository } = require("../../domain/pluginGitHubRepository.cjs");

function githubSource(address, pin = {}) {
  const { origin, repository } = parsePluginGitHubRepository(address);
  const source = { id: `github:${hash(origin)}`, kind: "github", name: repository, origin };
  if (Object.keys(pin).length) {
    if (typeof pin.tag !== "string" || !pin.tag || pin.tag.length > 256 || /[\u0000-\u001f\u007f]/u.test(pin.tag)
      || !/^[a-f0-9]{40}$/u.test(pin.commit) || !Number.isSafeInteger(pin.assetId) || pin.assetId < 1) throw new Error("Invalid GitHub release identity");
    Object.assign(source, { tag: pin.tag, commit: pin.commit, assetId: pin.assetId });
  }
  return Object.freeze(source);
}

// Source identity is host-owned. Neither a manifest nor a catalog supplies kind/id.
function canonicalSourceOrigin(value) {
  if (typeof value !== "string" || value.length > 2048 || /[\s\\%?#]/u.test(value)) throw new Error("Use a public HTTPS origin without credentials, query or fragment");
  const url = new URL(value);
  if (url.protocol !== "https:" || url.username || url.password || url.port
    || !["/", "/v1/snapshot.json"].includes(url.pathname)) throw new Error("Use an HTTPS origin or its /v1/snapshot.json endpoint");
  const hostname = url.hostname.toLowerCase();
  if (isIP(hostname) || hostname.includes(":") || !hostname.includes(".") || hostname.endsWith(".")
    || /(?:^|\.)(?:localhost|local|internal|invalid|test)$/u.test(hostname)) throw new Error("Market sources must use a public DNS hostname");
  // Explicitly reject textual credentials/normalization tricks before canonicalizing case.
  if (!/^https:\/\/[^/@]+(?:\/|\/v1\/snapshot\.json)?$/iu.test(value)) throw new Error("Invalid market source address");
  return url.origin;
}

function thirdPartySource(name, address) {
  if (typeof name !== "string" || !name.trim() || name.length > 100 || /[\u0000-\u001f\u007f]/u.test(name)) throw new Error("Source name must contain 1-100 printable characters");
  const origin = canonicalSourceOrigin(address);
  if (origin === OFFICIAL_ORIGIN) throw new Error("The official source is already built in");
  return Object.freeze({ id: `third-party:${hash(origin)}`, kind: "third-party", name: name.trim(), origin });
}

function assertSource(source) {
  if (!source || typeof source !== "object") throw new Error("Missing host source identity");
  const trusted = source.kind === "github" ? githubSource(source.origin, source.tag === undefined ? {} : { tag: source.tag, commit: source.commit, assetId: source.assetId })
    : source.id === "official" ? OFFICIAL_SOURCE : source.id === "local" ? LOCAL_SOURCE : thirdPartySource(source.name, source.origin);
  if (["id", "kind", "origin"].some((key) => trusted[key] !== source[key])) throw new Error("Invalid host source identity");
  return { ...trusted };
}

function privateOwner(source, pluginId) {
  if (typeof pluginId !== "string" || !/^[a-z0-9][a-z0-9.-]{1,127}$/u.test(pluginId)) throw new Error("Invalid plugin identity");
  return `source:${hash(assertSource(source).id)}:${pluginId}`;
}

function isOfficialMaintained(entry, source) {
  const trusted = assertSource(source);
  if (trusted.id !== OFFICIAL_SOURCE.id || trusted.kind !== OFFICIAL_SOURCE.kind
    || trusted.origin !== OFFICIAL_SOURCE.origin) {
    return false;
  }
  if (!entry || typeof entry.id !== "string" || typeof entry.repository !== "string") {
    return false;
  }
  const repoMatch = REPOSITORY_PATTERN.exec(entry.repository);
  if (!repoMatch || !OFFICIAL_REPOSITORY_OWNERS.includes(repoMatch[1].toLowerCase())) {
    return false;
  }
  if (!OFFICIAL_ID_PREFIXES.some((prefix) => entry.id.startsWith(prefix))) {
    return false;
  }
  const publisher = entry.manifest?.publisher;
  return typeof publisher === "string" && OFFICIAL_PUBLISHERS.includes(publisher.toLowerCase());
}

module.exports = { OFFICIAL_SOURCE, LOCAL_SOURCE, canonicalSourceOrigin, thirdPartySource, githubSource, assertSource, privateOwner, isOfficialMaintained };

import test from "node:test";
import assert from "node:assert/strict";

import { resolveHashicorpVaultConfig } from "./hashicorpVault.ts";

const globals = { address: " https://vault.global ", oidcPath: "RHSSO" };

test("host address and oidc path take precedence over globals", () => {
  const resolved = resolveHashicorpVaultConfig(
    { enabled: true, address: "https://vault.host", oidcPath: "Other" },
    globals,
  );
  assert.equal(resolved.address, "https://vault.host");
  assert.equal(resolved.oidcPath, "Other");
});

test("empty host fields fall back to trimmed globals", () => {
  const resolved = resolveHashicorpVaultConfig({ enabled: true, address: "  " }, globals);
  assert.equal(resolved.address, "https://vault.global");
  assert.equal(resolved.oidcPath, "RHSSO");
});

test("empty host and global fields resolve to undefined", () => {
  const resolved = resolveHashicorpVaultConfig({ enabled: true }, { address: "", oidcPath: " " });
  assert.equal(resolved.address, undefined);
  assert.equal(resolved.oidcPath, undefined);
});

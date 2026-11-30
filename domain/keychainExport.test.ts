import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import test from "node:test";

import {
  getExportablePublicKey,
  hasExportablePublicKey,
  isKeychainExportDisabled,
} from "./keychainExport.ts";

test("getExportablePublicKey trims valid keys and rejects missing or blank values", () => {
  assert.equal(getExportablePublicKey(undefined), null);
  assert.equal(getExportablePublicKey(null), null);
  assert.equal(getExportablePublicKey(""), null);
  assert.equal(getExportablePublicKey("   \n\t  "), null);
  assert.equal(
    getExportablePublicKey("  ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA  \n"),
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA",
  );
});

test("hasExportablePublicKey treats missing and whitespace-only values as missing", () => {
  assert.equal(hasExportablePublicKey(undefined), false);
  assert.equal(hasExportablePublicKey(""), false);
  assert.equal(hasExportablePublicKey(" \t\r\n "), false);
  assert.equal(hasExportablePublicKey("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA"), true);
});

test("isKeychainExportDisabled disables export when public key is missing or blank", () => {
  const ready = {
    exportHost: { id: "host-1" },
    exportLocation: ".ssh",
    exportFilename: "authorized_keys",
    publicKey: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA",
    isExporting: false,
  };

  assert.equal(isKeychainExportDisabled(ready), false);
  assert.equal(isKeychainExportDisabled({ ...ready, publicKey: undefined }), true);
  assert.equal(isKeychainExportDisabled({ ...ready, publicKey: "" }), true);
  assert.equal(isKeychainExportDisabled({ ...ready, publicKey: "   \n\t " }), true);
  assert.equal(isKeychainExportDisabled({ ...ready, exportHost: null }), true);
  assert.equal(isKeychainExportDisabled({ ...ready, exportLocation: "" }), true);
  assert.equal(isKeychainExportDisabled({ ...ready, exportFilename: "" }), true);
  assert.equal(isKeychainExportDisabled({ ...ready, isExporting: true }), true);
});

test("KeychainExportPanel wires missing public key disable, hint, and error toast", () => {
  const source = readFileSync(
    join(import.meta.dirname, "../components/KeychainExportPanel.tsx"),
    "utf8",
  );

  assert.doesNotMatch(source, /if\s*\(\s*!exportHost\s*\|\|\s*!panel\.key\.publicKey\s*\)\s*return;/);
  assert.match(source, /isKeychainExportDisabled\(/);
  assert.match(source, /t\("keychain\.export\.missingPublicKeyNote"\)/);
  assert.match(
    source,
    /toast\.error\(\s*t\("keychain\.export\.missingPublicKey"\),\s*t\("keychain\.export\.failedTitle"\),?\s*\)/,
  );
});

test("all five terminal locale files define missingPublicKey and missingPublicKeyNote", () => {
  for (const locale of ["en", "zh-CN", "zh-TW", "es", "ru"]) {
    const source = readFileSync(
      join(import.meta.dirname, `../application/i18n/locales/${locale}/terminal.ts`),
      "utf8",
    );
    assert.match(source, /'keychain\.export\.missingPublicKey':/, `${locale} missing toast key`);
    assert.match(source, /'keychain\.export\.missingPublicKeyNote':/, `${locale} missing note key`);
  }
});

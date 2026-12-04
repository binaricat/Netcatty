const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { pathToFileURL } = require("node:url");

const ROOT = path.resolve(__dirname, "../..");
const SPEC_DIR = path.join(ROOT, "electron/specs/linux");
const DICT_DIR = path.join(ROOT, "components/terminal/autocomplete");
const FLAG = /^-{1,2}[A-Za-z0-9][A-Za-z0-9-]*$/;

const dictionaries = {
  "zh-CN": JSON.parse(fs.readFileSync(path.join(DICT_DIR, "descriptions.zh-CN.json"), "utf8")),
  "zh-TW": JSON.parse(fs.readFileSync(path.join(DICT_DIR, "descriptions.zh-TW.json"), "utf8")),
};

test("generated Linux specs keep valid flags, descriptions and translations", async () => {
  const files = fs.readdirSync(SPEC_DIR).filter((file) => file.endsWith(".js"));
  assert.ok(files.length >= 400, `expected at least 400 Linux specs, found ${files.length}`);
  const missing = [];
  const invalid = [];
  for (const file of files) {
    const mod = await import(pathToFileURL(path.join(SPEC_DIR, file)).href);
    const spec = mod.default?.default ?? mod.default;
    const name = file.slice(0, -3);
    if (spec?.name !== name) invalid.push(`${file}: name ${spec?.name}`);
    for (const option of spec?.options ?? []) {
      const flags = Array.isArray(option.name) ? option.name : [option.name];
      for (const flag of flags) {
        if (!FLAG.test(flag)) invalid.push(`${file}: invalid flag ${flag}`);
      }
      if (typeof option.description !== "string" || !option.description.trim()) {
        invalid.push(`${file}: empty description for ${flags.join(",")}`);
        continue;
      }
      for (const [locale, dictionary] of Object.entries(dictionaries)) {
        if (typeof dictionary[option.description] !== "string" || !dictionary[option.description].trim()) {
          missing.push(`${file} ${locale}: ${option.description}`);
        }
      }
    }
  }
  assert.deepEqual(invalid, []);
  assert.deepEqual(missing, []);
});

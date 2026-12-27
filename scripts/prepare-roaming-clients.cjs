// Use the same release assets, archive checks, and SHA-256 verification as the reference.
const path = require("node:path");
const root = path.resolve(__dirname, "..");
const clients = [
  ["mosh", "moshcatty-0.1.8"],
  ["et", "et-bin-6.2.10-1"],
];
async function prepare() {
  for (const [name, release] of clients) {
    const { main, resolveHostTarget } = require(path.join(root, "scripts", `fetch-${name}-binaries.cjs`));
    const target = resolveHostTarget();
    const prefix = name.toUpperCase();
    await main([`--platform=${target.platform}`, `--arch=${target.arch}`], {
      ...process.env,
      [`${prefix}_BIN_RELEASE`]: release,
      [`${prefix}_BIN_RES_DIR`]: path.join(root, "resources", name),
      [`${prefix}_BIN_ALLOW_UNVERIFIED`]: "false",
    });
  }
}
prepare().catch((error) => { console.error(error.message); process.exitCode = 1; });

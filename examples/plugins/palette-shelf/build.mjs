import { mkdir } from "node:fs/promises";
import { build } from "esbuild";
import { fileURLToPath } from "node:url";
import { packPlugin } from "@netcatty/plugin-cli";

const path = name => fileURLToPath(new URL(name, import.meta.url));
await build({
  entryPoints: [path("index.tsx")], outfile: path("dist/index.js"),
  bundle: true, platform: "browser", format: "esm", minify: true,
  define: { "process.env.NODE_ENV": '"production"' },
});
await mkdir(path("../dist"), { recursive: true });
await packPlugin(path("."), path("../dist/palette-shelf.ncpkg"));

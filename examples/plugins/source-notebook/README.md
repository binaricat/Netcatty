# Pocket Notebook

A small V1 example with ordinary JSX, React state and CSS. It asks only for a view. Notes live in memory for the lifetime of the page. Closing the page discards them. While editing, Ctrl+Enter or Command+Enter saves a valid note and Escape discards the draft.

After preparing the workspace with `npm run build:plugin-runtime-deps`, run these commands from the Electron repository root to build both targets from the same source.

```sh
node examples/plugins/source-notebook/build.mjs
node packages/plugin-sdk/experiments/react-source/build.mjs examples/plugins/source-notebook examples/plugins/dist/notebook-native.ncpkg
```

Use separate test profiles for the two packages because they have the same plugin identity. The GPUI checkout's `scripts/plugin-baseline/notebook/check.sh` builds temporary packages and exercises the native one in an isolated test window.

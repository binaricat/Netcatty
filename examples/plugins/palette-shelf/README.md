# Palette Shelf

A V2 React plugin with a selection and 10,000 generated palettes. It only requests the views permission. The plugin owns the palette design, the selection, and the row renderer. Both hosts receive ordinary V2 boxes, stacks, text, buttons and scroll events.

From the Netcatty repository root, with dependencies installed, run

```sh
npm run build:plugin-runtime-deps
node examples/plugins/palette-shelf/build.mjs
```

Install `examples/plugins/dist/palette-shelf.ncpkg` in a V2 host. Pick a palette, scroll past it, and return. The selection above the list persists even though the old row unmounts. Disabling the plugin removes the page.

## Reusing the list

Import `VirtualList` from `@netcatty/plugin-sdk/semantic`. Provide a count, viewport height, fixed row height and a renderRow function. Use a stable rowKey for reorderable data. Keep edits, focus-independent selections and other durable state above the list. To reset scroll on a filter change, set a React key on the list.

The viewport and row heights must each be integers from 1 to 65,536 pixels. The total scroll extent is capped at 2^24 pixels. The window includes one partially visible row plus three extra rows on either side by default. The window is limited to 256 mounted rows. All visible content still shares the ordinary V2 node and message limits. The plugin remains responsible for paging or releasing its own data.

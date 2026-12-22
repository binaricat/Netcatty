// Local author metadata. Keep internal host markers out of this namespace.
export function authorDataKey(name) {
  if (!/^data-(?!plugin-|netcatty-|nc-)[a-z][a-z0-9_.:-]*$/.test(name)) return;
  return name.slice(5).replace(/-([a-z])/g, (_, letter) => letter.toUpperCase());
}

export const emptyDataset = Object.freeze(Object.create(null));

// Keep absent attributes absent and reject coercion of author objects.
// Values are used only in the plugin's selector matching and event dataset.
export function checkedData(value) {
  if (value == null || typeof value === 'boolean' || Number.isFinite(value) ||
      (typeof value === 'string' && value.length <= 131072)) return value;
  throw new TypeError('Invalid dynamic data attribute');
}

import { cloneElement, createElement as h, Fragment, isValidElement, useEffect, useRef } from 'react';

// Only copy the path to a cancellable operation. Keep all other capabilities,
// their identities and any already-shared promises owned by the plugin.
function bindOperations(api, operations, lease) {
  if (!api || typeof api !== 'object') return api;
  const descriptors = Object.getOwnPropertyDescriptors(api);
  let changed = false;
  for (const [name, op] of Object.entries(operations)) {
    const value = api[name];
    if (op === true && typeof value !== 'function') continue;
    const scoped =
      op === true
        ? (...args) => {
            if (!lease.current) {
              const error = new Error('The plugin view has closed');
              error.name = 'AbortError';
              return Promise.reject(error);
            }
            return Reflect.apply(value, api, args);
          }
        : bindOperations(value, op, lease);
    if (scoped === value) continue;
    descriptors[name] = { value: scoped, enumerable: descriptors[name]?.enumerable ?? true };
    changed = true;
  }
  return changed ? Object.create(Object.getPrototypeOf(api), descriptors) : api;
}

// React runs passive cleanup in tree order. Release the lease after the
// author's subtree has had a chance to perform its synchronous cleanup.
function Release({ lease }) {
  useEffect(() => {
    lease.current = true;
    return () => {
      lease.current = false;
    };
  }, [lease]);
  return null;
}

export function viewLifetime(render, activation, operations) {
  if (!activation || !operations || typeof render !== 'function' || render.prototype?.isReactComponent)
    return render;
  return function Mounted(props) {
    const lease = useRef(true);
    const api = useRef();
    const root = render(props);
    // Only the activation object passed explicitly into this view belongs
    // to this mount. Closures in activate() still run in the plugin's scope.
    let patch;
    if (isValidElement(root)) {
      for (const name of Object.keys(root.props)) {
        if (root.props[name] !== activation) continue;
        api.current ??= bindOperations(activation, operations, lease);
        (patch ??= {})[name] = api.current;
      }
    }
    return h(Fragment, null, patch ? cloneElement(root, patch) : root, h(Release, { lease }));
  };
}

type ModalRequest = { kind: 'open'; viewId: string; sourceId: string } | { kind: 'close'; viewId: string };
const listeners = new Set<(request: ModalRequest) => void>();
/** Called only after an owning main-process view session forwards validated navigation. */
export function publishPluginModalRequest(request: ModalRequest) { for (const listener of listeners) listener(request); }
export function subscribePluginModalRequests(listener: (request: ModalRequest) => void) { listeners.add(listener); return () => { listeners.delete(listener); }; }

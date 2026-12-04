"use strict";

// Grok's SessionMode wire IDs. Some releases implement session/set_mode
// without publishing the optional ACP SessionModeState in setup responses.
const GROK_MODES = new Map([["default", "Agent"], ["plan", "Plan"], ["ask", "Ask"]]);

async function chooseGrokSessionMode(rpc, session, { observedMode, permissionMode, requestUserForm, signal, assertSessionValid }) {
  const advertised = session.modes;
  const current = advertised?.currentModeId ?? observedMode;
  const options = advertised == null
    ? [...GROK_MODES].map(([id, name]) => ({ id, name }))
    : (Array.isArray(advertised.availableModes) ? advertised.availableModes : []);
  const observer = String(permissionMode ?? "confirm").toLowerCase() === "observer";
  const allowed = new Map(options
    .filter(option => GROK_MODES.has(option?.id) && (!observer || option.id !== "default"))
    .map(option => [option.id, (typeof option.name === "string" && option.name.trim()) || GROK_MODES.get(option.id)]));
  if (!allowed.size) throw new Error("Grok offered no session modes available under the current permission policy.");
  if (!requestUserForm) throw new Error("Grok session mode selection is unavailable.");
  const label = allowed.get(current) ?? GROK_MODES.get(current) ?? current;
  const knownCurrent = typeof label === "string" && label.length > 0;
  const validate = content => allowed.has(content?.mode);
  signal?.throwIfAborted();
  const choice = await requestUserForm({
    source: "grok",
    message: knownCurrent ? `Current Grok mode: ${label}` : "Grok did not report its current session mode.",
    requestedSchema: {
      type: "object",
      properties: { mode: {
        type: "string",
        title: "Grok mode for this turn",
        oneOf: [...allowed].map(([id, name]) => ({ const: id, title: name })),
        ...(allowed.has(current) ? { default: current } : {}),
      } },
      required: ["mode"],
    },
  }, signal, validate);
  signal?.throwIfAborted();
  if (!validate(choice)) throw new Error("Grok mode selection was cancelled or invalid. The prompt was not sent.");
  assertSessionValid?.();
  await rpc.request("session/set_mode", { sessionId: session.sessionId, modeId: choice.mode }, { timeoutMs: 30_000 });
}

module.exports = { chooseGrokSessionMode };

"use strict";

const { describePluginPermission } = require("../../domain/pluginPermissionDescriptions.cjs");

const MAX_VISIBLE_RESOURCES = 20;
const MAX_VISIBLE_FIELD_LENGTH = 1_024;
const UNSAFE_DISPLAY_CHARACTERS = /[\u0000-\u001f\u007f-\u009f\u2028\u2029\u202a-\u202e\u2066-\u2069]/gu;

function escapePermissionText(value, maxLength = MAX_VISIBLE_FIELD_LENGTH) {
  const text = String(value).slice(0, maxLength);
  return text.replace(UNSAFE_DISPLAY_CHARACTERS, (character) => {
    if (character === "\n") return "\\n";
    if (character === "\r") return "\\r";
    if (character === "\t") return "\\t";
    return `\\u${character.codePointAt(0).toString(16).padStart(4, "0")}`;
  });
}

// Host-owned dialog copy; plugin-supplied values are escaped before they are
// interpolated.
const PROMPT_TEXT = Object.freeze({
  en: Object.freeze({
    title: "Plugin permission request",
    message: (plugin, permission) => `${plugin} requests ${permission}`,
    plugin: "Plugin",
    publisher: "Publisher",
    permission: "Permission",
    reason: "Reason",
    resources: "Resources",
    directory: " (directory and descendants)",
    more: (count) => `…and ${count} more`,
    deny: "Deny",
    allowOnce: "Allow Once",
    allowSession: "Allow for Session",
    allowApplication: "Allow for Application",
    allowAlways: "Always Allow",
  }),
  ar: Object.freeze({
    title: "طلب إذن من إضافة",
    message: (plugin, permission) => `تطلب الإضافة ${plugin} الإذن ${permission}`,
    plugin: "الإضافة",
    publisher: "الناشر",
    permission: "الإذن",
    reason: "السبب",
    resources: "الموارد",
    directory: " (المجلد وما بداخله)",
    more: (count) => `…و${count} أخرى`,
    deny: "رفض",
    allowOnce: "السماح مرة واحدة",
    allowSession: "السماح لهذه الجلسة",
    allowApplication: "السماح حتى إغلاق التطبيق",
    allowAlways: "السماح دائمًا",
  }),
});

function promptText(locale) {
  return typeof locale === "string" && locale.toLowerCase().startsWith("ar") ? PROMPT_TEXT.ar : PROMPT_TEXT.en;
}

function describePermissionRequest(request, locale = "en") {
  const text = promptText(locale);
  const permission = describePluginPermission(request.permission, locale);
  const identity = request.pluginName
    ? `${escapePermissionText(request.pluginName)} (${escapePermissionText(request.pluginId)})`
    : escapePermissionText(request.pluginId);
  const resources = request.resources ?? [];
  const resourceKinds = request.resourceKinds ?? [];
  const visibleResources = resources.slice(0, MAX_VISIBLE_RESOURCES).map((resource, index) => {
    const suffix = resourceKinds[index] === "directory" ? text.directory : "";
    return `- ${escapePermissionText(resource)}${suffix}`;
  });
  if (resources.length > visibleResources.length) {
    visibleResources.push(`- ${text.more(resources.length - visibleResources.length)}`);
  }
  return [
    `${text.plugin}: ${identity}`,
    ...(request.publisher ? [`${text.publisher}: ${escapePermissionText(request.publisher)}`] : []),
    `${text.permission}: ${escapePermissionText(request.permission)}`,
    `${permission.label}: ${permission.description}`,
    `${text.reason}: ${escapePermissionText(request.reason)}`,
    ...(visibleResources.length ? [`${text.resources}:`, ...visibleResources] : []),
  ].join("\n");
}

function createNativePermissionDecisionProvider(options) {
  if (!options?.dialog || typeof options.dialog.showMessageBox !== "function") {
    throw new TypeError("Native plugin permission decisions require an Electron dialog");
  }
  const dialog = options.dialog;
  return async (request, context = {}) => {
    context.signal?.throwIfAborted();
    if (!describePluginPermission(request.permission).known) return Object.freeze({ requestId: request.requestId, decision: "deny" });
    const allowedScopes = Array.isArray(request.allowedScopes)
      ? new Set(request.allowedScopes)
      : null;
    const supportsScope = (scope) => allowedScopes == null || allowedScopes.has(scope);
    const locale = options.getLocale?.() ?? "en";
    const text = promptText(locale);
    const choices = [
      { label: text.deny, decision: "deny" },
      ...(supportsScope("once") ? [{ label: text.allowOnce, decision: "allow", scope: "once" }] : []),
      ...(request.sessionId && supportsScope("session")
        ? [{ label: text.allowSession, decision: "allow", scope: "session" }]
        : []),
      ...(supportsScope("application")
        ? [{ label: text.allowApplication, decision: "allow", scope: "application" }]
        : []),
      ...(supportsScope("always")
        ? [{ label: text.allowAlways, decision: "allow", scope: "always" }]
        : []),
    ];
    const messageBoxOptions = {
      type: "warning",
      title: text.title,
      message: text.message(escapePermissionText(request.pluginName ?? request.pluginId), escapePermissionText(request.permission)),
      detail: describePermissionRequest(request, locale),
      buttons: choices.map(({ label }) => label),
      defaultId: 0,
      cancelId: 0,
      noLink: true,
      ...(context.signal ? { signal: context.signal } : {}),
    };
    // Choose a host-owned parent when the prompt opens, not once at bootstrap.
    const candidate = options.getWindow?.() ?? options.window;
    const window = candidate?.isDestroyed?.() ? undefined : candidate;
    const result = window
      ? await dialog.showMessageBox(window, messageBoxOptions)
      : await dialog.showMessageBox(messageBoxOptions);
    context.signal?.throwIfAborted();
    const choice = choices[result.response] ?? choices[0];
    if (choice.decision !== "allow") {
      return Object.freeze({ requestId: request.requestId, decision: "deny" });
    }
    return Object.freeze({
      requestId: request.requestId,
      decision: "allow",
      scope: choice.scope,
    });
  };
}

module.exports = {
  MAX_VISIBLE_FIELD_LENGTH,
  MAX_VISIBLE_RESOURCES,
  createNativePermissionDecisionProvider,
  describePermissionRequest,
  escapePermissionText,
};

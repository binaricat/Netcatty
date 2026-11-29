"use strict";

const contractSchema = require("./generated/plugin-contract.schema.json");
const { createDefinitionValidator } = require("./contractValidator.cjs");
const { assertPluginJsonValue } = require("./jsonBoundary.cjs");
const { PluginRpcError, RPC_ERRORS } = require("./rpcRouter.cjs");
const { invalidArgument, freezeJson } = require("./validationUtils.cjs");

const VIEW_OPEN_MAX_PARAMS_BYTES = contractSchema.$defs.ViewOpenLimits.const.maxParamsBytes;
const VAULT_PAGES_FEATURE = contractSchema.$defs.VaultPagesFeature.const;
const TERMINAL_SIDEBAR_FEATURE = contractSchema.$defs.TerminalSidebarFeature.const;
const HOST_DRAWN_VIEWS_FEATURE = contractSchema.$defs.HostDrawnViewsFeature.const;
const HOST_DRAWN_LOCATIONS = new Set(["tab", "aside", "panel", "modal"]);
const DEFAULT_ACTIVATE_TIMEOUT_MS = 10_000;
const MAX_ACTIVATE_TIMEOUT_MS = 15_000;

const validateViewOpenParamsSchema = createDefinitionValidator("ViewOpenParams");

function isPlainObject(value) {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const proto = Object.getPrototypeOf(value);
  return proto === Object.prototype || proto === null;
}

function requiredFeatureForViewLocation(location) {
  if (location === "vault-page") return VAULT_PAGES_FEATURE;
  if (location === "terminal-sidebar") return TERMINAL_SIDEBAR_FEATURE;
  if (HOST_DRAWN_LOCATIONS.has(location)) return HOST_DRAWN_VIEWS_FEATURE;
  return null;
}

function validateViewOpenParams(rawParams) {
  if (!isPlainObject(rawParams)) {
    throw invalidArgument("Plugin view open parameters must be an object");
  }
  if (!validateViewOpenParamsSchema(rawParams)) {
    throw invalidArgument("Invalid parameters for ViewOpenParams");
  }
  const hasParams = Object.hasOwn(rawParams, "params") && rawParams.params !== undefined;
  if (hasParams) {
    try {
      assertPluginJsonValue(rawParams.params, { maxBytes: VIEW_OPEN_MAX_PARAMS_BYTES });
    } catch (error) {
      throw invalidArgument(
        error instanceof Error && error.message
          ? error.message
          : `Plugin view open params exceed ${VIEW_OPEN_MAX_PARAMS_BYTES} bytes`,
      );
    }
  }
  return Object.freeze({
    viewId: rawParams.viewId,
    ...(hasParams ? { params: freezeJson(rawParams.params) } : {}),
  });
}

function resolveOwnedView(manifest, viewId, pluginId) {
  if (typeof viewId !== "string" || !viewId.startsWith(`${pluginId}.`) || viewId.length > 256) {
    throw new PluginRpcError(RPC_ERRORS.notFound, `Plugin view contribution was not found: ${viewId}`);
  }
  const view = manifest?.contributes?.views?.find((item) => item?.id === viewId) ?? null;
  if (!view) {
    throw new PluginRpcError(RPC_ERRORS.notFound, `Plugin view contribution was not found: ${viewId}`);
  }
  return view;
}

class PluginViewOpenService {
  constructor(options = {}) {
    this.getVaultDataBridge = typeof options.getVaultDataBridge === "function"
      ? options.getVaultDataBridge
      : () => options.vaultDataBridge ?? null;
    this.getHostDrawnViewHost = typeof options.getHostDrawnViewHost === "function"
      ? options.getHostDrawnViewHost
      : () => options.hostDrawnViewHost ?? null;
    this.getWindow = options.getWindow ?? null;
    this.supportedFeatures = Array.isArray(options.supportedFeatures)
      ? [...options.supportedFeatures]
      : null;
    this.isLocked = options.isLocked ?? (() => false);
    this.activateTimeoutMs = Math.min(
      Math.max(1, options.activateTimeoutMs ?? DEFAULT_ACTIVATE_TIMEOUT_MS),
      MAX_ACTIVATE_TIMEOUT_MS,
    );
    this.closed = false;
  }

  #requireFeature(context, feature) {
    const required = context?.manifest?.features?.required;
    const optional = context?.manifest?.features?.optional;
    const declared = (Array.isArray(required) && required.includes(feature))
      || (Array.isArray(optional) && optional.includes(feature));
    if (!declared || (this.supportedFeatures && !this.supportedFeatures.includes(feature))) {
      throw new PluginRpcError(RPC_ERRORS.unsupported, `Required feature was not negotiated: ${feature}`);
    }
  }

  registerRpcCapabilities(registry) {
    registry.registerRequest("views.open", (params, context) => this.open(params, context), {
      metadata: { capability: "views", mutating: true, permission: "views" },
      validateParams: (params) => validateViewOpenParams(params),
      authorization: (params, context) => {
        if (this.isLocked()) {
          throw new PluginRpcError(RPC_ERRORS.failedPrecondition, "Application is locked");
        }
        const view = resolveOwnedView(context.manifest, params.viewId, context.pluginId);
        const feature = requiredFeatureForViewLocation(view.location);
        if (!feature) {
          throw new PluginRpcError(RPC_ERRORS.unsupported, `Unsupported plugin view location: ${String(view.location)}`);
        }
        this.#requireFeature(context, feature);
        return {
          permission: "views",
          resources: ["*"],
          reason: "Open and focus a plugin view",
          operationId: "views.open",
        };
      },
    });
  }

  async open(params, context) {
    await context?.assertActive?.();
    if (this.closed) {
      throw new PluginRpcError(RPC_ERRORS.unavailable, "Plugin view open service is closed");
    }
    if (this.isLocked()) {
      throw new PluginRpcError(RPC_ERRORS.failedPrecondition, "Application is locked");
    }
    const validated = validateViewOpenParams(params);
    const view = resolveOwnedView(context?.manifest, validated.viewId, context?.pluginId);
    const feature = requiredFeatureForViewLocation(view.location);
    if (!feature) {
      throw new PluginRpcError(RPC_ERRORS.unsupported, `Unsupported plugin view location: ${String(view.location)}`);
    }
    this.#requireFeature(context, feature);

    const vaultDataBridge = this.getVaultDataBridge();
    const hostDrawnViewHost = this.getHostDrawnViewHost();
    if (!vaultDataBridge || !hostDrawnViewHost) {
      throw new PluginRpcError(RPC_ERRORS.unavailable, "Plugin view host is unavailable");
    }

    const shown = await vaultDataBridge.request(
      "views.open",
      { viewId: view.id, location: view.location },
      context?.signal,
    );
    await context?.assertActive?.();
    if (this.isLocked()) {
      throw new PluginRpcError(RPC_ERRORS.failedPrecondition, "Application is locked");
    }
    if (!shown || shown.opened !== true || shown.focused !== true) {
      throw new PluginRpcError(RPC_ERRORS.unavailable, `Plugin view could not be opened: ${view.id}`);
    }

    const ownerWindow = this.getWindow?.() ?? vaultDataBridge.getWindow?.() ?? null;
    const sender = ownerWindow && !ownerWindow.isDestroyed?.()
      ? (ownerWindow.webContents ?? null)
      : (vaultDataBridge.owner ?? null);
    const hasParams = Object.hasOwn(validated, "params") && validated.params !== undefined;

    let activation;
    try {
      activation = await hostDrawnViewHost.activateViewInstances({
        pluginId: context.pluginId,
        viewId: view.id,
        sender,
        hasParams,
        ...(hasParams ? { params: validated.params } : {}),
        timeoutMs: this.activateTimeoutMs,
        signal: context?.signal,
      });
    } catch (error) {
      if (error instanceof PluginRpcError) throw error;
      if (context?.signal?.aborted) {
        throw new PluginRpcError(RPC_ERRORS.cancelled, "Plugin view open was cancelled");
      }
      if (this.isLocked()) {
        throw new PluginRpcError(RPC_ERRORS.failedPrecondition, "Application is locked");
      }
      throw new PluginRpcError(
        RPC_ERRORS.unavailable,
        error instanceof Error && error.message
          ? error.message.slice(0, 256)
          : `Plugin view could not be activated: ${view.id}`,
      );
    }
    await context?.assertActive?.();
    if (!activation || !(activation.activated >= 1)) {
      throw new PluginRpcError(RPC_ERRORS.unavailable, `Plugin view did not open in the main window: ${view.id}`);
    }

    return Object.freeze({
      opened: true,
      focused: true,
      location: view.location,
    });
  }

  shutdown() {
    this.closed = true;
  }
}

module.exports = {
  DEFAULT_ACTIVATE_TIMEOUT_MS,
  HOST_DRAWN_LOCATIONS,
  PluginViewOpenService,
  VIEW_OPEN_MAX_PARAMS_BYTES,
  requiredFeatureForViewLocation,
  resolveOwnedView,
  validateViewOpenParams,
};

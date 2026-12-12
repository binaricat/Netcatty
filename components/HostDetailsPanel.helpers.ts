import type { GroupConfig } from "../domain/models";
import { applyGroupDefaults } from "../domain/groupConfig";
import {
  findProxyProfile,
  hasIncompleteProxyIdentity,
  hasMissingProxyIdentity,
  hasUnreadableProxyCredential,
  isCompleteProxyConfig,
  normalizeManualProxyConfig,
} from "../domain/proxyProfiles";
import type { Host, Identity, ProxyConfig, ProxyProfile } from "../types";
import {
  LINUX_DISTRO_OPTIONS,
  NETWORK_DEVICE_OPTIONS,
  POSIX_PLATFORM_OPTIONS,
} from "../domain/host";
import { parseVncPortOrDisplay } from "../domain/remoteDesktop";

export const parseOptionalPortInput = (value: string): number | undefined =>
  value ? Number(value) : undefined;

export const parseVncPortWhileTyping = (value: string): number | null => {
  const trimmed = value.trim();
  if (!trimmed) return null;
  if (trimmed.startsWith(":")) {
    return parseVncPortOrDisplay(trimmed);
  }
  if (!/^\d{3,5}$/.test(trimmed)) return null;
  const parsed = Number(trimmed);
  if (!Number.isInteger(parsed) || parsed < 100 || parsed > 65535) return null;
  return parsed;
};

export const resolvePrimaryProtocolSwitchPort = (
  currentPort: number | undefined,
  nextProtocol: "ssh" | "telnet" | "rdp" | "vnc",
  hasGroupTelnetPortDefault: boolean,
  hasGroupSshPortDefault: boolean,
  hasGroupRdpPortDefault = false,
  hasGroupVncPortDefault = false,
): number | undefined => {
  const isKnownDefaultPort =
    currentPort === undefined ||
    currentPort === 22 ||
    currentPort === 23 ||
    currentPort === 3389 ||
    currentPort === 5900;

  if (nextProtocol === "rdp") {
    if (hasGroupRdpPortDefault && isKnownDefaultPort) return undefined;
    return isKnownDefaultPort ? 3389 : currentPort;
  }
  if (nextProtocol === "vnc") {
    if (hasGroupVncPortDefault && isKnownDefaultPort) return undefined;
    return isKnownDefaultPort ? 5900 : currentPort;
  }
  if (nextProtocol === "telnet") {
    // Don't override if group provides a Telnet default
    if (hasGroupTelnetPortDefault || hasGroupSshPortDefault) return currentPort;
    if (isKnownDefaultPort) return 23;
    return currentPort;
  }
  if (nextProtocol === "ssh") {
    if (hasGroupSshPortDefault) return currentPort;
    if (isKnownDefaultPort) return 22;
    return currentPort;
  }
  return currentPort;
};

export const resolvePrimaryProtocolSavePort = (
  protocol: Host["protocol"],
  currentPort: number | undefined,
  hasGroupSshPortDefault: boolean,
  hasGroupTelnetPortDefault: boolean,
  hasGroupRdpPortDefault = false,
  hasGroupVncPortDefault = false,
): number | undefined => {
  if (protocol === "rdp") {
    if (currentPort !== undefined) return currentPort;
    if (hasGroupRdpPortDefault) return undefined;
    return 3389;
  }
  if (protocol === "vnc") {
    if (currentPort !== undefined) return currentPort;
    if (hasGroupVncPortDefault) return undefined;
    return 5900;
  }
  if (protocol === "telnet") {
    if (currentPort !== undefined) return currentPort;
    if (hasGroupTelnetPortDefault || hasGroupSshPortDefault) return undefined;
    return 23;
  }
  return currentPort ?? (hasGroupSshPortDefault ? undefined : 22);
};

export const resolveDetailsTelnetPort = (
  host: Host,
  groupDefaults?: Partial<GroupConfig>,
): number => {
  if (host.telnetPort !== undefined && host.telnetPort !== null) return host.telnetPort;
  if (groupDefaults?.telnetPort !== undefined && groupDefaults.telnetPort !== null) {
    return groupDefaults.telnetPort;
  }
  if (host.protocol === "telnet") {
    if (host.port !== undefined && host.port !== null) return host.port;
    if (groupDefaults?.port !== undefined && groupDefaults.port !== null) return groupDefaults.port;
  }
  return 23;
};

export const resolveDetailsTelnetUsername = (
  host: Host,
  groupDefaults?: Partial<GroupConfig>,
): string =>
  host.telnetUsername !== undefined
    ? host.telnetUsername
    : groupDefaults?.telnetUsername !== undefined
      ? groupDefaults.telnetUsername
      : host.username ?? groupDefaults?.username ?? "";

export const resolveDetailsTelnetPassword = (
  host: Host,
  groupDefaults?: Partial<GroupConfig>,
): string =>
  host.telnetPassword !== undefined
    ? host.telnetPassword
    : groupDefaults?.telnetPassword !== undefined
      ? groupDefaults.telnetPassword
      : host.password ?? groupDefaults?.password ?? "";

export const prepareTelnetCredentialsForSave = (host: Host): Host =>
  host.telnetIdentityId
    ? {
      ...host,
      telnetUsername: undefined,
      telnetPassword: undefined,
    }
    : host;

export const LINUX_DISTRO_OPTION_IDS = [
  ...LINUX_DISTRO_OPTIONS,
  ...POSIX_PLATFORM_OPTIONS,
  ...NETWORK_DEVICE_OPTIONS,
];

export type ProxySaveValidationError =
  | "required"
  | "port"
  | "missingSaved"
  | "missingIdentity"
  | "incompleteIdentity"
  | "unreadableIdentity";

export const validateProxyConfigForSave = ({
  proxyConfig,
  proxyProfileId,
  proxyProfiles,
  identities,
}: {
  proxyConfig?: ProxyConfig;
  proxyProfileId?: string;
  proxyProfiles?: ProxyProfile[];
  identities?: Identity[];
}): ProxySaveValidationError | null => {
  const selectedProxyProfile = findProxyProfile(proxyProfileId, proxyProfiles ?? []);
  if (proxyProfileId && !selectedProxyProfile) return "missingSaved";

  const normalizedProxyConfig = normalizeManualProxyConfig(proxyConfig);
  if (normalizedProxyConfig && !isCompleteProxyConfig(normalizedProxyConfig)) {
    return normalizedProxyConfig.host ? "port" : "required";
  }

  const effectiveProxyConfig = selectedProxyProfile?.config ?? proxyConfig;
  if (hasMissingProxyIdentity(effectiveProxyConfig, identities ?? [])) {
    return "missingIdentity";
  }
  if (hasIncompleteProxyIdentity(effectiveProxyConfig, identities ?? [])) {
    return "incompleteIdentity";
  }
  if (hasUnreadableProxyCredential(effectiveProxyConfig, identities ?? [])) {
    return "unreadableIdentity";
  }

  return null;
};

export const prepareProxyConfigForSave = (params: {
  proxyConfig?: ProxyConfig;
  proxyProfileId?: string;
  proxyProfiles?: ProxyProfile[];
  identities?: Identity[];
}): {
  error?: ProxySaveValidationError;
  normalizedProxyConfig?: ProxyConfig;
} => {
  const error = validateProxyConfigForSave(params);
  if (error) return { error };
  return {
    normalizedProxyConfig: normalizeManualProxyConfig(params.proxyConfig),
  };
};

export const mapProxySaveErrorKey = (error: ProxySaveValidationError): string => {
  switch (error) {
    case "port":
      return "proxyProfiles.error.port";
    case "required":
      return "hostDetails.proxyPanel.error.required";
    case "missingSaved":
      return "hostDetails.proxyPanel.missingSaved";
    case "missingIdentity":
      return "hostDetails.proxyPanel.missingIdentity";
    case "incompleteIdentity":
      return "hostDetails.proxyPanel.incompleteIdentity";
    case "unreadableIdentity":
      return "hostDetails.proxyPanel.unreadableIdentity";
  }
};


export const EMPTY_CUSTOM_PROXY_DRAFT: ProxyConfig = { type: "http", host: "", port: 8080 };

export const resolveDisplayProxyProfileId = (
  form: Pick<Host, "directProxy" | "proxyProfileId" | "proxyConfig">,
  inheritedProfileId?: string,
): string | undefined => {
  if (form.directProxy || form.proxyConfig !== undefined) return form.proxyProfileId;
  return form.proxyProfileId ?? inheritedProfileId;
};

export const nextFormAfterSelectProxyProfile = (
  prev: Host,
  profileId: string | undefined,
  groupDefaults?: Partial<GroupConfig>,
): Host => {
  const { proxyConfig: _proxyConfig, proxyProfileId: _proxyProfileId, directProxy: _directProxy, ...rest } = prev;
  if (!profileId) {
    const inheritedConfig = !prev.directProxy
      && prev.proxyProfileId === undefined
      && prev.proxyConfig === undefined
      && groupDefaults
      ? applyGroupDefaults(prev, groupDefaults).proxyConfig
      : undefined;
    return {
      ...rest,
      proxyConfig: prev.proxyConfig ?? inheritedConfig ?? EMPTY_CUSTOM_PROXY_DRAFT,
    } as Host;
  }
  return { ...rest, proxyProfileId: profileId } as Host;
};

export const resolveFormHostChainIds = (
  host: Host,
  groupDefaults?: Partial<GroupConfig>,
): string[] => {
  if (host.hostChain !== undefined) return host.hostChain.hostIds || [];
  if (!groupDefaults) return [];
  return applyGroupDefaults(host, groupDefaults).hostChain?.hostIds || [];
};

export const nextFormAfterClearHostChain = (
  prev: Host,
  groupDefaults?: Partial<GroupConfig>,
): Host => {
  const groupWouldRestore = Boolean(
    groupDefaults
    && applyGroupDefaults({ ...prev, hostChain: undefined }, groupDefaults).hostChain?.hostIds?.length,
  );
  if (prev.hostChain === undefined || (groupWouldRestore && prev.hostChain.hostIds?.length)) {
    return { ...prev, hostChain: { hostIds: [] } };
  }
  const { hostChain: _hostChain, ...rest } = prev;
  return rest as Host;
};

export const nextFormAfterRemoveHostFromChain = (
  prev: Host,
  index: number,
  groupDefaults?: Partial<GroupConfig>,
): Host => {
  const ids = resolveFormHostChainIds(prev, groupDefaults).filter((_, i) => i !== index);
  if (ids.length > 0) return { ...prev, hostChain: { hostIds: ids } };
  return nextFormAfterClearHostChain(prev, groupDefaults);
};

import {
  composeOvpnContent,
  extractOvpnExternalFileRefs,
  inlineOvpnExternalFiles,
  parseOvpnConfig,
  redactOvpnSecrets,
  splitOvpnContent,
  stripOvpnExternalDirective,
  type OvpnExternalFileRef,
  type OvpnSplitParts,
  type OvpnTlsKeyMode,
  type ParsedOvpnConfig,
} from "@/domain/ovpnParser.shared.cjs";
import { isEncryptedCredentialPlaceholder, sanitizeCredentialValue } from "./credentials";
import type { GroupConfig, Host, OpenVpnConfig, VpnProfile } from "./models";

export {
  composeOvpnContent,
  extractOvpnExternalFileRefs,
  inlineOvpnExternalFiles,
  parseOvpnConfig,
  redactOvpnSecrets,
  splitOvpnContent,
  stripOvpnExternalDirective,
};
export type { OvpnExternalFileRef, OvpnSplitParts, OvpnTlsKeyMode, ParsedOvpnConfig };

export const DEFAULT_VPN_IDLE_TIMEOUT_SEC = 300;

export interface ResolvedVpnRuntimeConfig {
  profileId: string;
  label: string;
  protocol: "openvpn";
  ovpnContent: string;
  username?: string;
  password?: string;
  privateKeyPassphrase?: string;
  dnsServers?: string[];
  idleTimeoutSec: number;
}

export function findVpnProfile(
  vpnProfileId: string | undefined,
  vpnProfiles: VpnProfile[] = [],
): VpnProfile | undefined {
  if (!vpnProfileId) return undefined;
  return vpnProfiles.find((profile) => profile.id === vpnProfileId);
}

export function isEncryptedVpnProfile(profile: VpnProfile | undefined): boolean {
  if (!profile?.openvpn) return false;
  return (
    isEncryptedCredentialPlaceholder(profile.openvpn.ovpnContent) ||
    isEncryptedCredentialPlaceholder(profile.openvpn.password) ||
    isEncryptedCredentialPlaceholder(profile.openvpn.privateKeyPassphrase)
  );
}

export function validateOpenVpnConfig(config: OpenVpnConfig | undefined): {
  valid: boolean;
  errors: string[];
  warnings: string[];
  parsed: ParsedOvpnConfig;
} {
  const raw = config?.ovpnContent || "";
  if (isEncryptedCredentialPlaceholder(raw)) {
    return {
      valid: false,
      errors: ["VPN configuration is encrypted and could not be decrypted on this device."],
      warnings: [],
      parsed: parseOvpnConfig(""),
    };
  }
  const parsed = parseOvpnConfig(raw);
  const errors = [...parsed.errors];
  const warnings = [...parsed.warnings];

  if (parsed.externalFiles.length > 0) {
    const names = parsed.externalFiles.map((f) => `${f.directive} (${f.filePath})`).join(", ");
    errors.push(
      `External files are not inlined yet: ${names}. Import the .ovpn file to bundle them automatically or inline them.`,
    );
  }

  return {
    valid: errors.length === 0,
    errors,
    warnings,
    parsed,
  };
}

export function formatVpnProfileEndpoint(profile: VpnProfile | undefined): string {
  if (!profile) return "";
  if (profile.protocol === "openvpn" && profile.openvpn?.ovpnContent) {
    if (isEncryptedCredentialPlaceholder(profile.openvpn.ovpnContent)) {
      return "Encrypted OpenVPN profile";
    }
    const parsed = parseOvpnConfig(profile.openvpn.ovpnContent);
    const first = parsed.remotes[0];
    if (first) {
      return `${first.proto.toUpperCase()} ${first.host}:${first.port}`;
    }
  }
  return "OpenVPN";
}

export function getVpnProfileAuthBadges(profile: VpnProfile | undefined): string[] {
  if (!profile?.openvpn?.ovpnContent) return [];
  if (isEncryptedCredentialPlaceholder(profile.openvpn.ovpnContent)) return ["Encrypted"];
  const parsed = parseOvpnConfig(profile.openvpn.ovpnContent);
  const badges: string[] = [];
  if (parsed.cert && parsed.key) badges.push("mTLS Cert");
  if (parsed.tlsCrypt) badges.push("tls-crypt");
  else if (parsed.tlsAuth) badges.push("tls-auth");
  if (parsed.authUserPass || profile.openvpn.username) badges.push("User/Pass");
  return badges;
}

export function resolveVpnRuntimeConfig(
  profile: VpnProfile | undefined,
): ResolvedVpnRuntimeConfig | undefined {
  if (!profile || profile.protocol !== "openvpn" || !profile.openvpn) return undefined;
  const ovpnContent = sanitizeCredentialValue(profile.openvpn.ovpnContent);
  if (!ovpnContent) return undefined;
  const password = sanitizeCredentialValue(profile.openvpn.password);
  const privateKeyPassphrase = sanitizeCredentialValue(profile.openvpn.privateKeyPassphrase);
  const idleTimeoutSec =
    typeof profile.openvpn.idleTimeoutSec === "number" &&
    Number.isFinite(profile.openvpn.idleTimeoutSec) &&
    profile.openvpn.idleTimeoutSec >= 0
      ? Math.floor(profile.openvpn.idleTimeoutSec)
      : DEFAULT_VPN_IDLE_TIMEOUT_SEC;

  return {
    profileId: profile.id,
    label: profile.label,
    protocol: "openvpn",
    ovpnContent,
    ...(profile.openvpn.username?.trim() ? { username: profile.openvpn.username.trim() } : {}),
    ...(password ? { password } : {}),
    ...(privateKeyPassphrase ? { privateKeyPassphrase } : {}),
    ...(profile.openvpn.dnsServers?.length ? { dnsServers: profile.openvpn.dnsServers } : {}),
    idleTimeoutSec,
  };
}

/**
 * Resolve the runtime VPN configuration for an already-effective Host (after
 * group defaults have been applied). Throws a clear error if the host points to
 * a deleted or undecryptable VPN profile so the connection fails closed instead
 * of silently bypassing the VPN.
 */
export function resolveHostVpnRuntimeConfig(
  host: Pick<Host, "vpnProfileId" | "directVpn" | "label" | "hostname">,
  vpnProfiles: readonly VpnProfile[] | undefined,
): ResolvedVpnRuntimeConfig | undefined {
  if (host.directVpn || !host.vpnProfileId) return undefined;
  if (!vpnProfiles) return undefined;
  const profile = vpnProfiles.find((p) => p.id === host.vpnProfileId);
  if (!profile) {
    throw new Error(
      `VPN profile for "${host.label || host.hostname}" is missing. Open host or group settings and select a valid VPN profile.`,
    );
  }
  if (isEncryptedVpnProfile(profile)) {
    throw new Error(
      `VPN profile "${profile.label}" cannot be decrypted on this device. Re-import or re-enter its credentials in Vault → VPNs.`,
    );
  }
  const runtime = resolveVpnRuntimeConfig(profile);
  if (!runtime) {
    throw new Error(
      `VPN profile "${profile.label}" is incomplete. Open Vault → VPNs and check its OpenVPN configuration.`,
    );
  }
  return runtime;
}

const clearVpnProfileId = <T extends { vpnProfileId?: string }>(
  item: T,
  vpnProfileId: string,
): T => {
  if (item.vpnProfileId !== vpnProfileId) return item;
  const { vpnProfileId: _vpnProfileId, ...rest } = item;
  return rest as T;
};

export function removeVpnProfileReferences(
  vpnProfileId: string,
  data: {
    hosts: Host[];
    groupConfigs: GroupConfig[];
  },
): {
  hosts: Host[];
  groupConfigs: GroupConfig[];
} {
  return {
    hosts: data.hosts.map((host) => clearVpnProfileId(host, vpnProfileId)),
    groupConfigs: data.groupConfigs.map((config) => clearVpnProfileId(config, vpnProfileId)),
  };
}

/**
 * Resolve the effective VPN profile ID for a host or group, walking ancestor
 * groups when absent and respecting explicit `directVpn: true` opt-out.
 */
export function resolveEffectiveVpnProfileId(
  host: Pick<Host, "group" | "vpnProfileId" | "directVpn">,
  groupConfigs: GroupConfig[] = [],
): { vpnProfileId?: string; source: "host" | "group" | "direct" | "none"; sourceGroup?: string } {
  if (host.directVpn) {
    return { source: "direct" };
  }
  if (host.vpnProfileId) {
    return { vpnProfileId: host.vpnProfileId, source: "host" };
  }
  if (!host.group) {
    return { source: "none" };
  }

  const byPath = new Map(groupConfigs.map((gc) => [gc.path, gc]));
  const parts = host.group.split("/").filter(Boolean);
  // Walk from deepest (most specific) group up to top-level group
  for (let i = parts.length; i >= 1; i -= 1) {
    const candidatePath = parts.slice(0, i).join("/");
    const cfg = byPath.get(candidatePath);
    if (!cfg) continue;
    if (cfg.directVpn) {
      return { source: "direct", sourceGroup: candidatePath };
    }
    if (cfg.vpnProfileId) {
      return { vpnProfileId: cfg.vpnProfileId, source: "group", sourceGroup: candidatePath };
    }
  }

  return { source: "none" };
}

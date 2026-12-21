import { applyGroupDefaults, resolveGroupDefaults } from "./groupConfig";
import type { GroupConfig, Host, Identity, SSHKey } from "./models";
import { getHostEnabledProtocols } from "./remoteDesktop";
import { resolveHostAuth } from "./sshAuth";
import { serializeHostsToSshConfig, toSafeSshHostAlias } from "./sshConfigSerializer";
import { canServeAsSshJumpHost } from "./terminalProtocol";

export function exportVaultSshConfig(
  hosts: Host[],
  groupConfigs: GroupConfig[],
  identities: Identity[],
  keys: SSHKey[],
  validProxyProfileIds?: ReadonlySet<string>,
) {
  const inheritance = { validProxyProfileIds };
  const candidates = hosts.map(host => {
    const defaults = host.group ? resolveGroupDefaults(host.group, groupConfigs, inheritance) : {};
    return applyGroupDefaults(host, defaults, inheritance);
  }).filter(host => getHostEnabledProtocols(host).includes("ssh") && !host.proxyConfig && !host.proxyProfileId);

  // A missing or unrepresentable jump must not turn a routed connection into a direct one.
  const byId = new Map(candidates.map(host => [host.id, host]));
  const routeAvailable = new Map<string, boolean>();
  function hasCompleteRoute(id: string): boolean {
    if (routeAvailable.has(id)) return routeAvailable.get(id)!;
    const host = byId.get(id);
    routeAvailable.set(id, false); // Break cycles.
    const available = !!host && (host.hostChain?.hostIds ?? []).every(hasCompleteRoute);
    routeAvailable.set(id, available);
    return available;
  }

  const exportable = candidates.filter(host => hasCompleteRoute(host.id));
  // Some otherwise literal Host patterns (such as "server(prod)") cannot be used as ssh CLI arguments.
  const labels = exportable.map(host => {
    const label = host.label || host.hostname;
    const alias = toSafeSshHostAlias(label, host.hostname);
    return /^[\p{L}\p{N}._+-]+$/u.test(alias) ? label : alias.replace(/[^\p{L}\p{N}._+-]/gu, "_");
  });
  const reserved = new Set(labels.map(label => toSafeSshHostAlias(label, "").toLowerCase()));
  const used = new Set<string>();
  const entries = exportable.map((host, index) => {
    let label = labels[index];
    let alias = toSafeSshHostAlias(label, host.hostname).toLowerCase();
    if (used.has(alias)) {
      // OpenSSH uses the first matching Host block. Preserve literal aliases already in the vault.
      let suffix = 2;
      do {
        label = `${labels[index]}-${suffix++}`;
        alias = toSafeSshHostAlias(label, host.hostname).toLowerCase();
      } while (reserved.has(alias) || used.has(alias));
    }
    used.add(alias);
    const { username, identityFilePath, authMethod } = resolveHostAuth({ host, identities, keys });
    return {
      ...host,
      label,
      username,
      protocol: "ssh" as const,
      port: canServeAsSshJumpHost(host)
        ? host.port
        : host.protocols?.find(entry => entry.protocol === "ssh" && entry.enabled)?.port ?? 22,
      identityFilePaths: authMethod === "password"
        ? undefined
        : identityFilePath ? [identityFilePath] : host.identityFilePaths,
    };
  });
  const preamble = entries.some(host => host.useKeychain !== undefined) ? "IgnoreUnknown UseKeychain\n\n" : "";
  return {
    text: entries.length ? preamble + serializeHostsToSshConfig(entries) : "",
    skippedCount: hosts.length - entries.length,
  };
}

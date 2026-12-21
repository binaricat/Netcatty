import type { GroupConfig, Host, HostAuthMethod, Identity, SSHKey } from "./models";
import { sanitizeCredentialValue } from "./credentials";
import { applyGroupDefaults } from "./groupConfig";
import { isSshAgentNoneValue } from "./sshAgentSettings";
import { requiresFidoSshAgentAuth } from "./fidoSsh";

type HostAuthOverride = {
  authMethod?: HostAuthMethod;
  username?: string;
  password?: string;
  keyId?: string;
  passphrase?: string;
};

type ResolvedHostAuth = {
  identity?: Identity;
  authMethod: HostAuthMethod;
  username: string;
  password?: string;
  keyId?: string;
  key?: SSHKey;
  passphrase?: string;
  identityFilePath?: string;
};

const hasAgentEnablingDirectives = (
  host: Pick<Host, "addKeysToAgent" | "useKeychain">,
  identityAgent?: string,
): boolean => Boolean(
  (identityAgent?.trim() && !isSshAgentNoneValue(identityAgent))
  || (
    typeof host.addKeysToAgent === "string"
    && host.addKeysToAgent.trim().length > 0
    && host.addKeysToAgent.trim().toLowerCase() !== "no"
  )
  || host.useKeychain === true,
);

export const resolveHostAuthMethodSelection = (
  host: Pick<Host, "authMethod" | "authPolicyVersion" | "identityFileId" | "identityFilePaths" | "password" | "useSshAgent">,
): HostAuthMethod => host.authMethod || (
  host.useSshAgent === true
    ? "auto"
    : host.identityFileId || host.identityFilePaths?.length
    ? "key"
    : host.password && host.authPolicyVersion !== 1
      ? "password"
      : "auto"
);

export const applyHostAuthMethodSelection = <T extends Host>(
  host: T,
  authMethod: HostAuthMethod,
  previousMethod: HostAuthMethod = resolveHostAuthMethodSelection(host),
): T => {
  if (previousMethod === authMethod) {
    return {
      ...host,
      authMethod,
      authPolicyVersion: 1,
    };
  }

  const isAutomatic = authMethod === "auto";

  const automaticIdentityAgent = isAutomatic && isSshAgentNoneValue(host.identityAgent)
    ? undefined
    : host.identityAgent;
  const hasAutomaticAgentSettings = hasAgentEnablingDirectives(host, automaticIdentityAgent);

  return {
    ...host,
    authMethod,
    authPolicyVersion: 1,
    identityId: "",
    identityFileId: undefined,
    identityFilePaths: undefined,
    ...(isAutomatic
      ? { identityAgent: automaticIdentityAgent, identitiesOnly: undefined }
      : {}),
    useSshAgent: isAutomatic
      ? (hasAutomaticAgentSettings ? true : undefined)
      : authMethod === "key" && previousMethod === "key"
        ? host.useSshAgent
        : false,
  };
};

type AgentSettings = Pick<Host, "useSshAgent" | "identityAgent" | "identitiesOnly" | "addKeysToAgent" | "useKeychain">;

export const isSystemSshAgentEnabled = (host: AgentSettings, method?: HostAuthMethod): boolean => {
  if (method === "password" || method === "certificate" || isSshAgentNoneValue(host.identityAgent)) return false;
  return method === "auto" ? host.useSshAgent !== false : host.useSshAgent === true;
};

export const applySshAgentAuth = (host: Host, username = host.username): Host => ({
  ...host,
  username,
  authMethod: "auto",
  authPolicyVersion: 1,
  useSshAgent: true,
  identityAgent: isSshAgentNoneValue(host.identityAgent) ? undefined : host.identityAgent,
  identitiesOnly: host.identityFilePaths?.some((path) => path.trim()) ? host.identitiesOnly : undefined,
  password: undefined,
  identityFileId: undefined,
  identityId: "",
});

// 自动模式未指定代理或筛选条件时保留可选状态，允许使用其他登录方式。
const resolveAgentRequirement = (host: AgentSettings, method: HostAuthMethod): true | undefined =>
  method !== "auto" || host.identitiesOnly || hasAgentEnablingDirectives(host, host.identityAgent)
    ? true
    : undefined;

export const resolveSshAgentToggleUpdate = (
  host: AgentSettings,
  authMethod: HostAuthMethod,
  enabling: boolean,
): Pick<Host, "useSshAgent" | "identityAgent"> => {
  const identityAgent = enabling && isSshAgentNoneValue(host.identityAgent) ? undefined : host.identityAgent;
  return {
    useSshAgent: enabling ? resolveAgentRequirement({ ...host, identityAgent }, authMethod) : false,
    identityAgent,
  };
};

export const resolveSshAgentSocketInputUpdate = (
  host: AgentSettings,
  authMethod: HostAuthMethod,
  rawValue: string,
): Pick<Host, "useSshAgent" | "identityAgent"> => {
  const identityAgent = rawValue.trim() ? rawValue : undefined;
  return {
    useSshAgent: resolveAgentRequirement({ ...host, identityAgent }, authMethod),
    identityAgent,
  };
};

export const resolveSshAgentIdentitiesOnlyToggleUpdate = (
  host: AgentSettings,
  authMethod: HostAuthMethod,
): Pick<Host, "useSshAgent" | "identitiesOnly"> => {
  const identitiesOnly = !host.identitiesOnly;
  return {
    useSshAgent: resolveAgentRequirement({ ...host, identitiesOnly }, authMethod),
    identitiesOnly,
  };
};

const inferAuthMethod = (opts: {
  explicit?: HostAuthMethod;
  keyId?: string;
  password?: string;
  hostAuthMethod?: HostAuthMethod;
  key?: SSHKey;
}): HostAuthMethod => {
  if (opts.explicit) return opts.explicit;
  if (opts.hostAuthMethod === "auto") return "auto";
  if (opts.keyId) {
    if (opts.hostAuthMethod === "key" || opts.hostAuthMethod === "certificate") {
      return opts.hostAuthMethod;
    }
    return opts.key?.certificate ? "certificate" : "key";
  }
  if (opts.hostAuthMethod) return opts.hostAuthMethod;
  if (opts.password) return "password";
  return "auto";
};

export const resolveHostAuth = (args: {
  host: Host;
  keys: SSHKey[];
  identities?: Identity[];
  override?: HostAuthOverride | null;
}): ResolvedHostAuth => {
  const { host, keys, identities = [], override } = args;

  const identity = host.identityId
    ? identities.find((i) => i.id === host.identityId)
    : undefined;

  const username =
    override?.username?.trim() ||
    identity?.username?.trim() ||
    host.username?.trim() ||
    "";

  const selectedAuthMethod = (
    override?.authMethod ||
    identity?.authMethod ||
    host.authMethod ||
    (
      host.useSshAgent === true
        ? "auto"
        : host.identityFilePaths?.length
          ? "key"
          : host.authPolicyVersion === 1 && !host.identityFileId
            ? "auto"
            : undefined
    )
  ) as HostAuthMethod | undefined;

  // Don't load key when password auth is selected.
  // This ensures the user's auth method selection is strictly respected.
  const keyId = selectedAuthMethod === "password"
    ? undefined
    : (override?.keyId || identity?.keyId || host.identityFileId || undefined);


  const key = keyId ? keys.find((k) => k.id === keyId) : undefined;

  const password = override?.password ?? identity?.password ?? host.password;

  const authMethod = inferAuthMethod({
    explicit: override?.authMethod,
    hostAuthMethod: selectedAuthMethod,
    keyId,
    password,
    key,
  });

  const passphrase = override?.passphrase || key?.passphrase || undefined;

  const identityFilePath = key?.source === 'reference' && key.filePath
    ? key.filePath
    : undefined;

  return {
    identity,
    authMethod,
    username,
    password,
    keyId,
    key,
    passphrase,
    identityFilePath,
  };
};

export const resolveHostAuthMethodForPersistence = (args: {
  host: Host;
  keys: SSHKey[];
  identities?: Identity[];
  groupDefaults?: Partial<GroupConfig>;
}): HostAuthMethod | undefined => {
  const { host, keys, identities, groupDefaults } = args;
  if (host.authMethod) return host.authMethod;

  const resolveEffectiveMethod = (candidate: Host) => resolveHostAuth({
    host: groupDefaults ? applyGroupDefaults(candidate, groupDefaults) : candidate,
    keys,
    identities,
  }).authMethod;
  const methodBeforeSave = resolveEffectiveMethod(host);
  const methodAfterSave = resolveEffectiveMethod(
    host.savePassword === false ? { ...host, password: undefined } : host,
  );
  return methodBeforeSave === methodAfterSave ? undefined : methodBeforeSave;
};

/**
 * Resolve the password to use for sudo/su autofill the same way SSH login does
 * (through resolveHostAuth), so a password stored in a referenced Keychain
 * identity (host.identityId) is found — not just host.password (issue #1284).
 * Returns undefined when the host opts out of saving its password, or none is
 * available (pure key auth, or an undecryptable placeholder).
 * Used for both sudo and su confirm-to-fill hints (#2156).
 */
export const resolveHostAutofillPassword = (args: {
  host: Host;
  keys: SSHKey[];
  identities?: Identity[];
}): string | undefined => {
  if (args.host.savePassword === false) return undefined;
  return sanitizeCredentialValue(resolveHostAuth(args).password) || undefined;
};

export const resolveBridgeKeyAuth = (args: {
  key?: SSHKey | null;
  fallbackIdentityFilePaths?: string[];
  passphrase?: string;
}): {
  privateKey?: string;
  identityFilePaths?: string[];
  passphrase?: string;
} => {
  const { key, fallbackIdentityFilePaths, passphrase } = args;
  const isFidoSk = requiresFidoSshAgentAuth({
    type: key?.type,
    publicKey: key?.publicKey,
    privateKey: key?.privateKey,
  });
  const identityFilePaths = key?.source === "reference" && key.filePath
    ? [key.filePath]
    : fallbackIdentityFilePaths;

  // SK private material is an OpenSSH key *handle*. Pass it through so the
  // main process can load it into the system agent; never use it for local
  // software signing (startSession routes SK handles to ssh-add).
  if (isFidoSk) {
    return {
      privateKey: key?.source === "reference"
        ? undefined
        : sanitizeCredentialValue(key?.privateKey),
      identityFilePaths: key?.source === "reference" && key.filePath
        ? [key.filePath]
        : identityFilePaths,
      passphrase: sanitizeCredentialValue(passphrase ?? key?.passphrase),
    };
  }

  return {
    privateKey: key?.source === "reference" ? undefined : sanitizeCredentialValue(key?.privateKey),
    identityFilePaths,
    passphrase: sanitizeCredentialValue(passphrase ?? key?.passphrase),
  };
};

/** Preferred agent identity blobs for IdentitiesOnly selection. */
const resolveAgentPublicKeys = (
  key?: Pick<SSHKey, "publicKey" | "certificate">,
): string[] | undefined => {
  const keys: string[] = [];
  const publicKey = key?.publicKey?.trim();
  const certificate = key?.certificate?.trim();
  if (publicKey) keys.push(publicKey);
  // ssh-add -L lists the bare key and certificate as distinct identities; when
  // the vault stores them separately, both must be selectable under IdentitiesOnly.
  if (certificate && certificate !== publicKey) keys.push(certificate);
  return keys.length > 0 ? keys : undefined;
};

export const resolveBridgeSshAgentAuth = (
  host: Pick<Host, "authMethod" | "useSshAgent" | "identityAgent" | "identityFilePaths" | "identitiesOnly" | "addKeysToAgent" | "useKeychain" | "agentForwarding">,
  key?: Pick<SSHKey, "certificate" | "publicKey" | "source" | "filePath" | "type" | "privateKey">,
  authMethod?: HostAuthMethod,
): {
  useSshAgent?: boolean;
  identityAgent?: string;
  identitiesOnly?: boolean;
  addKeysToAgent?: string;
  useKeychain?: boolean;
  agentPublicKeys?: string[];
} => {
  const forwardingAgent = host.agentForwarding
    && host.identityAgent !== undefined
    && !isSshAgentNoneValue(host.identityAgent)
    ? { identityAgent: host.identityAgent }
    : {};

  const isFidoSk = requiresFidoSshAgentAuth({
    type: key?.type,
    publicKey: key?.publicKey,
    privateKey: key?.privateKey,
  });

  const hasAgentSelector = Boolean(
    key?.publicKey?.trim()
    || (key?.source === "reference" && key.filePath?.trim())
    || host.identityFilePaths?.some((filePath) => filePath.trim())
    // Inline imported sk private key handle still needs agent; selection uses
    // the public key when present, otherwise the agent is used non-strictly.
    || (isFidoSk && key?.privateKey?.trim()),
  );

  // FIDO2 SK keys always require the system agent (hardware signs via
  // ssh-sk-helper), whether selected explicitly or via a CA certificate
  // wrapping the SK public key.
  const fidoAgentAuth = () => {
    if (!hasAgentSelector && !key?.privateKey?.trim()) {
      return { useSshAgent: false };
    }
    const agentPublicKeys = resolveAgentPublicKeys(key);
    return {
      useSshAgent: true,
      identityAgent: host.identityAgent,
      identitiesOnly: Boolean(key?.publicKey?.trim() || (key?.source === "reference" && key.filePath)),
      addKeysToAgent: host.addKeysToAgent ?? "yes",
      useKeychain: host.useKeychain,
      ...(agentPublicKeys ? { agentPublicKeys } : {}),
    };
  };

  if (authMethod === "password") {
    return { useSshAgent: false, ...forwardingAgent };
  }

  if (authMethod === "certificate" || key?.certificate?.trim()) {
    // A certificate over an SK public key still needs the agent for hardware
    // signing; only non-FIDO certificate auth bypasses the agent entirely.
    if (isFidoSk) {
      return fidoAgentAuth();
    }
    return { useSshAgent: false, ...forwardingAgent };
  }

  if (authMethod === "key" || isFidoSk) {
    // Explicit key auth without agent only works for soft keys; FIDO SK
    // material is routed through the agent regardless of authMethod.
    if (isFidoSk) {
      return fidoAgentAuth();
    }
    if (!isSystemSshAgentEnabled(host, authMethod) || !hasAgentSelector) {
      return { useSshAgent: false, ...forwardingAgent };
    }
    const agentPublicKeys = resolveAgentPublicKeys(key);
    return {
      useSshAgent: true,
      identityAgent: host.identityAgent,
      identitiesOnly: true,
      addKeysToAgent: host.addKeysToAgent,
      useKeychain: host.useKeychain,
      ...(agentPublicKeys ? { agentPublicKeys } : {}),
    };
  }
  if (!isSystemSshAgentEnabled(host, authMethod)) return { useSshAgent: false, ...forwardingAgent };
  if (host.useSshAgent !== true) {
    return host.identityAgent?.trim()
      ? { ...forwardingAgent, identityAgent: host.identityAgent }
      : forwardingAgent;
  }
  const agentPublicKeys = resolveAgentPublicKeys(key);
  return {
    useSshAgent: true,
    identityAgent: host.identityAgent,
    identitiesOnly: host.identitiesOnly,
    addKeysToAgent: host.addKeysToAgent,
    useKeychain: host.useKeychain,
    ...(agentPublicKeys ? { agentPublicKeys } : {}),
  };
};

export const hasRequiredHostAuthCredential = (args: {
  host: Host;
  keys: SSHKey[];
  identities?: Identity[];
}): boolean => {
  if (args.host.protocol && args.host.protocol !== "ssh") return true;
  if (args.host.identityId && !args.identities?.some((identity) => identity.id === args.host.identityId)) {
    return false;
  }
  const resolved = resolveHostAuth(args);
  if (resolved.authMethod === "key") {
    return Boolean(resolved.key || args.host.identityFilePaths?.some((value) => value.trim()));
  }
  if (resolved.authMethod === "certificate") {
    return Boolean(resolved.key?.certificate?.trim());
  }
  return true;
};

export const hasMacKeychainAgentDirectives = (
  host: Pick<Host, "addKeysToAgent" | "useKeychain">,
): boolean => host.useKeychain === true
  && host.addKeysToAgent?.toLowerCase() === "yes";

export const hasBridgeSshCredentials = (auth: {
  authMethod?: HostAuthMethod;
  password?: string;
  privateKey?: string;
  identityFilePaths?: string[];
  useSshAgent?: boolean;
}): boolean => Boolean(
  auth.authMethod === "auto" ||
  auth.password ||
  auth.privateKey ||
  auth.identityFilePaths?.length ||
  auth.useSshAgent,
);

export const shouldPromptForSshAuthBeforeConnect = (args: {
  host: Host;
  keys: SSHKey[];
  identities?: Identity[];
  resolvedAuth?: Partial<ResolvedHostAuth>;
  hasPendingAuth?: boolean;
}): boolean => {
  if (args.hasPendingAuth) return false;
  const resolvedAuth = args.resolvedAuth ?? resolveHostAuth({
    host: args.host,
    keys: args.keys,
    identities: args.identities,
  });
  if (resolvedAuth.username || resolvedAuth.password || resolvedAuth.keyId) {
    return false;
  }
  const effectiveAuthMethod = resolvedAuth.authMethod ?? resolveHostAuthMethodSelection(args.host);
  if (effectiveAuthMethod === "password") return true;
  if (args.host.identityFilePaths?.some((filePath) => filePath.trim())) return false;
  if (effectiveAuthMethod !== "auto") return true;
  const configured = args.host.useSshAgent === true || Boolean(args.host.identityAgent?.trim());
  return !configured || !isSystemSshAgentEnabled(args.host, effectiveAuthMethod);
};

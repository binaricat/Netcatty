export const MAX_RDP_REDIRECTION_HOPS = 3;

export interface RdpServerRedirectionEvent {
  sessionId: number;
  passwordIsPkEncrypted?: boolean;
  dontStoreUsername?: boolean;
  loadBalanceInfo?: string;
  username?: string;
  domain?: string;
  passwordText?: string;
  passwordCookie?: Uint8Array;
  targetNetAddress?: string;
  targetFqdn?: string;
  targetNetbiosName?: string;
  targetNetAddresses?: string[];
  targetCertificateDer?: Uint8Array;
}

export interface RdpActiveRedirection {
  hopCount: number;
  sessionId: number;
  loadBalanceInfo?: string;
  username: string;
  domain: string;
  password: string;
  passwordCookie?: Uint8Array;
  targetCertFingerprint?: string;
}

export type RdpRedirectionTransitionResult =
  | { ok: true; redirection: RdpActiveRedirection }
  | { ok: false; error: string };

/**
 * Formats a SHA-256 digest byte array as uppercase colon-separated hex
 * (`AA:BB:...`) matching Electron's `computeCertSha256Fingerprint`.
 */
export function formatCertDerFingerprintSha256(digestBytes: Uint8Array): string {
  if (!digestBytes || digestBytes.byteLength === 0) return '';
  const parts: string[] = [];
  for (let i = 0; i < digestBytes.byteLength; i += 1) {
    parts.push(digestBytes[i].toString(16).padStart(2, '0').toUpperCase());
  }
  return parts.join(':');
}

export function normalizeRdpHostToken(raw: string): string {
  let value = raw.trim();
  if (!value) return '';
  if (value.startsWith('[')) {
    const closeIdx = value.indexOf(']');
    if (closeIdx > 1) {
      value = value.slice(1, closeIdx);
    }
  } else {
    const firstColon = value.indexOf(':');
    const lastColon = value.lastIndexOf(':');
    if (firstColon > 0 && firstColon === lastColon) {
      const maybePort = value.slice(firstColon + 1);
      if (/^\d+$/.test(maybePort)) {
        value = value.slice(0, firstColon);
      }
    }
  }
  return value.toLowerCase().replace(/\.$/, '');
}

export function checkSameRdpRedirectTarget(
  originalHostname: string,
  event: Pick<
    RdpServerRedirectionEvent,
    'targetNetAddress' | 'targetFqdn' | 'targetNetbiosName' | 'targetNetAddresses'
  >,
): { allowed: true } | { allowed: false; targetLabel: string } {
  const candidates: string[] = [];
  if (event.targetNetAddress?.trim()) candidates.push(event.targetNetAddress.trim());
  if (event.targetFqdn?.trim()) candidates.push(event.targetFqdn.trim());
  if (event.targetNetbiosName?.trim()) candidates.push(event.targetNetbiosName.trim());
  if (Array.isArray(event.targetNetAddresses)) {
    for (const addr of event.targetNetAddresses) {
      if (typeof addr === 'string' && addr.trim()) {
        candidates.push(addr.trim());
      }
    }
  }

  // Servers such as GNOME Remote Desktop omit target host fields when handing
  // over the session on the same host:port.
  if (candidates.length === 0) {
    return { allowed: true };
  }

  const normalizedOriginal = normalizeRdpHostToken(originalHostname);
  if (!normalizedOriginal) {
    return { allowed: false, targetLabel: candidates[0] };
  }

  for (const candidate of candidates) {
    const normalizedCandidate = normalizeRdpHostToken(candidate);
    if (!normalizedCandidate) continue;
    if (normalizedCandidate === normalizedOriginal) {
      return { allowed: true };
    }
    // Match short NetBIOS name against an FQDN original host (e.g. "server" vs "server.corp.local").
    if (
      !normalizedCandidate.includes('.')
      && normalizedOriginal.startsWith(`${normalizedCandidate}.`)
    ) {
      return { allowed: true };
    }
  }

  return { allowed: false, targetLabel: candidates[0] };
}

export function resolveRdpRedirectionTransition(args: {
  event: RdpServerRedirectionEvent;
  currentHopCount: number;
  originalHostname: string;
  currentCredentials: { username: string; password: string; domain: string };
  targetCertFingerprint?: string;
}): RdpRedirectionTransitionResult {
  const { event, currentHopCount, originalHostname, currentCredentials, targetCertFingerprint } = args;

  if (currentHopCount >= MAX_RDP_REDIRECTION_HOPS) {
    return {
      ok: false,
      error: `RDP server exceeded the maximum redirection limit (${MAX_RDP_REDIRECTION_HOPS}).`,
    };
  }

  const targetCheck = checkSameRdpRedirectTarget(originalHostname, event);
  if ('targetLabel' in targetCheck) {
    return {
      ok: false,
      error: `RDP server requested redirection to another host (${targetCheck.targetLabel}), which is not supported for security reasons.`,
    };
  }

  const sessionId = Number.isFinite(event.sessionId) && event.sessionId > 0
    ? (Math.floor(event.sessionId) >>> 0)
    : 0;
  const loadBalanceInfo = event.loadBalanceInfo?.trim() ? event.loadBalanceInfo : undefined;
  const redirectedUsername = event.username?.trim() ? event.username : undefined;
  const redirectedDomain = event.domain?.trim() ? event.domain : undefined;
  const redirectedPassword = event.passwordText ? event.passwordText : undefined;
  const passwordCookie = event.passwordCookie && event.passwordCookie.byteLength > 0
    ? event.passwordCookie
    : undefined;

  if (
    !loadBalanceInfo
    && sessionId === 0
    && !redirectedUsername
    && !redirectedPassword
    && !passwordCookie
  ) {
    return {
      ok: false,
      error: 'RDP server sent an empty redirection request.',
    };
  }

  const nextUsername = redirectedUsername ?? currentCredentials.username;
  // Clear an inherited domain when the server issues a one-time handover username
  // without a domain (e.g., GNOME Remote Desktop ephemeral SAM accounts).
  const nextDomain = redirectedDomain
    ?? (redirectedUsername ? '' : currentCredentials.domain);
  const nextPassword = redirectedPassword ?? currentCredentials.password;

  return {
    ok: true,
    redirection: {
      hopCount: currentHopCount + 1,
      sessionId,
      loadBalanceInfo,
      username: nextUsername,
      domain: nextDomain,
      password: nextPassword,
      passwordCookie,
      targetCertFingerprint: targetCertFingerprint?.trim()
        ? targetCertFingerprint.trim().toUpperCase()
        : undefined,
    },
  };
}

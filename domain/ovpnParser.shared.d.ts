declare module "./ovpnParser.shared.cjs" {
  export interface OvpnRemoteEntry {
    host: string;
    port: number;
    proto: "tcp" | "udp";
    family?: 4 | 6;
  }

  export interface OvpnRouteEntry {
    network: string;
    netmask: string;
    gateway: string | null;
  }

  export interface OvpnExternalFileRef {
    directive: string;
    filePath: string;
    direction?: number;
    lineIndex?: number;
  }

  export interface ParsedOvpnConfig {
    remotes: OvpnRemoteEntry[];
    proto: "tcp" | "udp";
    devType: "tun" | "tap";
    ca: string | null;
    cert: string | null;
    key: string | null;
    tlsAuth: string | null;
    tlsCrypt: string | null;
    tlsCryptV2: string | null;
    extraCerts: string | null;
    keyDirection: 0 | 1 | null;
    cipher: string | null;
    dataCiphers: string[];
    auth: string;
    authUserPass: boolean;
    remoteCertTls: string | null;
    verifyX509Name: { name: string; type: string } | null;
    renegSec: number;
    ping: number;
    pingRestart: number;
    pull: boolean;
    routeNoPull: boolean;
    routes: OvpnRouteEntry[];
    dnsServers: string[];
    compress: string | null;
    tlsMinVersion: string | null;
    mtu: number;
    tunMtu: number;
    externalFiles: OvpnExternalFileRef[];
    warnings: string[];
    errors: string[];
  }

  export type OvpnTlsKeyMode = "none" | "tls-auth" | "tls-crypt";

  export interface OvpnSplitParts {
    configBody: string;
    ca: string;
    cert: string;
    key: string;
    tlsKeyMode: OvpnTlsKeyMode;
    tlsKey: string;
    keyDirection: 0 | 1 | null;
    extraCerts: string;
  }

  export function tokenizeOvpnLine(rawLine: string): string[];
  export function normalizeOvpnProto(rawProto: string | undefined): "tcp" | "udp" | null;
  export function parseOvpnConfig(rawText: string): ParsedOvpnConfig;
  export function extractOvpnExternalFileRefs(rawText: string): OvpnExternalFileRef[];
  export function inlineOvpnExternalFiles(
    rawText: string,
    fileContentsByDirective: Record<string, string>,
  ): string;
  export function redactOvpnSecrets(rawText: string): string;
  export function splitOvpnContent(rawText: string): OvpnSplitParts;
  export function composeOvpnContent(parts: Partial<OvpnSplitParts>): string;
  export function stripOvpnExternalDirective(
    rawText: string,
    directives: string | string[],
  ): string;
}

declare module "@/domain/ovpnParser.shared.cjs" {
  export interface OvpnRemoteEntry {
    host: string;
    port: number;
    proto: "tcp" | "udp";
    family?: 4 | 6;
  }

  export interface OvpnRouteEntry {
    network: string;
    netmask: string;
    gateway: string | null;
  }

  export interface OvpnExternalFileRef {
    directive: string;
    filePath: string;
    direction?: number;
    lineIndex?: number;
  }

  export interface ParsedOvpnConfig {
    remotes: OvpnRemoteEntry[];
    proto: "tcp" | "udp";
    devType: "tun" | "tap";
    ca: string | null;
    cert: string | null;
    key: string | null;
    tlsAuth: string | null;
    tlsCrypt: string | null;
    tlsCryptV2: string | null;
    extraCerts: string | null;
    keyDirection: 0 | 1 | null;
    cipher: string | null;
    dataCiphers: string[];
    auth: string;
    authUserPass: boolean;
    remoteCertTls: string | null;
    verifyX509Name: { name: string; type: string } | null;
    renegSec: number;
    ping: number;
    pingRestart: number;
    pull: boolean;
    routeNoPull: boolean;
    routes: OvpnRouteEntry[];
    dnsServers: string[];
    compress: string | null;
    tlsMinVersion: string | null;
    mtu: number;
    tunMtu: number;
    externalFiles: OvpnExternalFileRef[];
    warnings: string[];
    errors: string[];
  }

  export type OvpnTlsKeyMode = "none" | "tls-auth" | "tls-crypt";

  export interface OvpnSplitParts {
    configBody: string;
    ca: string;
    cert: string;
    key: string;
    tlsKeyMode: OvpnTlsKeyMode;
    tlsKey: string;
    keyDirection: 0 | 1 | null;
    extraCerts: string;
  }

  export function tokenizeOvpnLine(rawLine: string): string[];
  export function normalizeOvpnProto(rawProto: string | undefined): "tcp" | "udp" | null;
  export function parseOvpnConfig(rawText: string): ParsedOvpnConfig;
  export function extractOvpnExternalFileRefs(rawText: string): OvpnExternalFileRef[];
  export function inlineOvpnExternalFiles(
    rawText: string,
    fileContentsByDirective: Record<string, string>,
  ): string;
  export function redactOvpnSecrets(rawText: string): string;
  export function splitOvpnContent(rawText: string): OvpnSplitParts;
  export function composeOvpnContent(parts: Partial<OvpnSplitParts>): string;
  export function stripOvpnExternalDirective(
    rawText: string,
    directives: string | string[],
  ): string;
}

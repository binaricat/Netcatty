/**
 * S3 Compatible Adapter - delegates to Electron main-process cloudSyncBridge.
 */

import {
  SYNC_CONSTANTS,
  type S3Config,
  type SyncedFile,
  type ProviderAccount,
  type OAuthTokens,
} from '../../../domain/sync';
import { netcattyBridge } from '../netcattyBridge';
import {
  type AdapterRequestOptions,
  SYNC_METADATA_TIMEOUT_MS,
  SYNC_TRANSFER_TIMEOUT_MS,
  runBridgeCallWithSignal,
} from './adapterAbort';

const normalizeEndpoint = (endpoint: string): string => {
  const trimmed = endpoint.trim();
  if (!/^https?:\/\//i.test(trimmed)) {
    return `https://${trimmed}`;
  }
  return trimmed;
};

export class S3Adapter {
  private config: S3Config | null;
  private resource: string | null;
  private account: ProviderAccount | null;

  constructor(config?: S3Config, resourceId?: string) {
    this.config = config
      ? { ...config, endpoint: normalizeEndpoint(config.endpoint) }
      : null;
    this.resource = resourceId || null;
    this.account = this.buildAccountInfo(this.config);
  }

  get isAuthenticated(): boolean {
    return !!this.config;
  }

  get accountInfo(): ProviderAccount | null {
    return this.account;
  }

  get resourceId(): string | null {
    return this.resource;
  }

  signOut(): void {
    this.config = null;
    this.resource = null;
    this.account = null;
  }

  async initializeSync(options?: AdapterRequestOptions): Promise<string | null> {
    if (!this.config) {
      throw new Error('Missing S3 config');
    }
    const bridge = netcattyBridge.get();
    if (!bridge?.cloudSyncS3Initialize) {
      throw new Error('S3 sync requires the Netcatty desktop sync bridge');
    }
    const config = this.config;
    const result = await runBridgeCallWithSignal(
      { ...options, timeoutMs: options?.timeoutMs ?? SYNC_METADATA_TIMEOUT_MS },
      (bridgeOpts) => bridge.cloudSyncS3Initialize!(config, bridgeOpts),
    );
    this.resource = result?.resourceId || this.getObjectKey();
    return this.resource;
  }

  async upload(syncedFile: SyncedFile, options?: AdapterRequestOptions): Promise<string> {
    if (!this.config) {
      throw new Error('Missing S3 config');
    }
    const bridge = netcattyBridge.get();
    if (!bridge?.cloudSyncS3Upload) {
      throw new Error('S3 sync requires the Netcatty desktop sync bridge');
    }
    const config = this.config;
    const result = await runBridgeCallWithSignal(
      { ...options, timeoutMs: options?.timeoutMs ?? SYNC_TRANSFER_TIMEOUT_MS },
      (bridgeOpts) => bridge.cloudSyncS3Upload!(config, syncedFile, bridgeOpts),
    );
    this.resource = result?.resourceId || this.getObjectKey();
    return this.resource;
  }

  async download(options?: AdapterRequestOptions): Promise<SyncedFile | null> {
    if (!this.config) {
      throw new Error('Missing S3 config');
    }
    const bridge = netcattyBridge.get();
    if (!bridge?.cloudSyncS3Download) {
      throw new Error('S3 sync requires the Netcatty desktop sync bridge');
    }
    const config = this.config;
    const result = await runBridgeCallWithSignal(
      { ...options, timeoutMs: options?.timeoutMs ?? SYNC_TRANSFER_TIMEOUT_MS },
      (bridgeOpts) => bridge.cloudSyncS3Download!(config, bridgeOpts),
    );
    return (result?.syncedFile ?? null) as SyncedFile | null;
  }

  async deleteSync(options?: AdapterRequestOptions): Promise<void> {
    if (!this.config) {
      return;
    }
    const bridge = netcattyBridge.get();
    if (!bridge?.cloudSyncS3Delete) {
      throw new Error('S3 sync requires the Netcatty desktop sync bridge');
    }
    const config = this.config;
    await runBridgeCallWithSignal(
      { ...options, timeoutMs: options?.timeoutMs ?? SYNC_METADATA_TIMEOUT_MS },
      (bridgeOpts) => bridge.cloudSyncS3Delete!(config, bridgeOpts),
    );
  }

  getTokens(): OAuthTokens | null {
    return null;
  }

  private getObjectKey(): string {
    if (!this.config) {
      throw new Error('Missing S3 config');
    }
    const prefix = (this.config.prefix || '').trim().replace(/^\/+|\/+$/g, '');
    if (!prefix) {
      return SYNC_CONSTANTS.SYNC_FILE_NAME;
    }
    return `${prefix}/${SYNC_CONSTANTS.SYNC_FILE_NAME}`;
  }

  private buildAccountInfo(config: S3Config | null): ProviderAccount | null {
    if (!config) return null;
    const name = `${config.bucket} (${config.region})`;
    const id = `${config.bucket}@${config.endpoint}`;
    return { id, name };
  }
}

export default S3Adapter;

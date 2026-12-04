/**
 * Google Drive OAuth Adapter - PKCE Loopback Flow
 * 
 * Uses Authorization Code Grant with PKCE (RFC 7636) and loopback redirect.
 * Data is stored in appDataFolder (hidden, app-specific folder).
 * 
 * Flow:
 * 1. Generate PKCE challenge
 * 2. Open browser with auth URL
 * 3. User authorizes, redirected to loopback
 * 4. Exchange code for tokens
 * 5. Use Drive API to manage sync file
 */

import {
  SYNC_CONSTANTS,
  type OAuthTokens,
  type ProviderAccount,
  type SyncedFile,
  type PKCEChallenge,
} from '../../../domain/sync';
import { netcattyBridge } from '../netcattyBridge';
import {
  type AdapterRequestOptions,
  SYNC_METADATA_TIMEOUT_MS,
  SYNC_TRANSFER_TIMEOUT_MS,
  isSyncCancelledError,
  runBridgeCallWithSignal,
  runFetchWithTimeoutAndSignal,
} from './adapterAbort';
import {
  OAuthPKCEAdapterBase,
  generatePKCEChallenge,
} from './OAuthPKCEAdapterBase';

export { generatePKCEChallenge };

// ============================================================================
// Types
// ============================================================================

export interface GoogleUserInfo {
  id: string;
  email: string;
  name: string;
  picture: string;
}

export interface DriveFile {
  id: string;
  name: string;
  modifiedTime: string;
  size?: string;
}

// ============================================================================
// OAuth Flow
// ============================================================================

/**
 * Build authorization URL for Google OAuth
 */
export const buildAuthUrl = async (
  redirectUri: string
): Promise<{ url: string; pkce: PKCEChallenge }> => {
  const pkce = await generatePKCEChallenge();

  const params = new URLSearchParams({
    client_id: SYNC_CONSTANTS.GOOGLE_CLIENT_ID,
    redirect_uri: redirectUri,
    response_type: 'code',
    scope: 'https://www.googleapis.com/auth/drive.appdata https://www.googleapis.com/auth/userinfo.profile https://www.googleapis.com/auth/userinfo.email',
    code_challenge: pkce.codeChallenge,
    code_challenge_method: 'S256',
    state: pkce.state,
    access_type: 'offline',
    prompt: 'consent',
  });

  return {
    url: `${SYNC_CONSTANTS.GOOGLE_AUTH_URL}?${params.toString()}`,
    pkce,
  };
};

/**
 * Exchange authorization code for tokens
 */
export const exchangeCodeForTokens = async (
  code: string,
  codeVerifier: string,
  redirectUri: string
): Promise<OAuthTokens> => {
  const bridge = netcattyBridge.get();
  const exchangeViaMain = bridge?.googleExchangeCodeForTokens;
  if (!exchangeViaMain) {
    throw new Error(
      'Google OAuth bridge unavailable (token exchange is blocked by CORS in renderer). Please restart Netcatty.'
    );
  }

  return await exchangeViaMain({
    clientId: SYNC_CONSTANTS.GOOGLE_CLIENT_ID,
    clientSecret: SYNC_CONSTANTS.GOOGLE_CLIENT_SECRET,
    code,
    codeVerifier,
    redirectUri,
  });
};

/**
 * Refresh access token
 */
export const refreshAccessToken = async (
  refreshToken: string,
  options?: AdapterRequestOptions,
): Promise<OAuthTokens> => {
  const bridge = netcattyBridge.get();
  const refreshViaMain = bridge?.googleRefreshAccessToken;
  if (!refreshViaMain) {
    throw new Error(
      'Google OAuth bridge unavailable (token refresh is blocked by CORS in renderer). Please restart Netcatty.'
    );
  }

  return await runBridgeCallWithSignal(
    { ...options, timeoutMs: options?.timeoutMs ?? SYNC_METADATA_TIMEOUT_MS },
    (bridgeOpts) =>
      refreshViaMain({
        clientId: SYNC_CONSTANTS.GOOGLE_CLIENT_ID,
        clientSecret: SYNC_CONSTANTS.GOOGLE_CLIENT_SECRET,
        refreshToken,
        ...bridgeOpts,
      }),
  );
};

// ============================================================================
// User Info
// ============================================================================

/**
 * Get authenticated user info
 */
export const getUserInfo = async (accessToken: string): Promise<ProviderAccount> => {
  const bridge = netcattyBridge.get();
  const userInfoViaMain = bridge?.googleGetUserInfo;
  if (userInfoViaMain) {
    const user = await userInfoViaMain({ accessToken });
    return {
      id: user.id,
      email: user.email,
      name: user.name,
      avatarUrl: user.picture,
    };
  }

  const response = await fetch('https://www.googleapis.com/oauth2/v2/userinfo', {
    headers: {
      'Authorization': `Bearer ${accessToken}`,
    },
  });

  if (!response.ok) {
    throw new Error('Failed to get user info');
  }

  const user: GoogleUserInfo = await response.json();

  return {
    id: user.id,
    email: user.email,
    name: user.name,
    avatarUrl: user.picture,
  };
};

/**
 * Validate access token
 */
export const validateToken = async (accessToken: string): Promise<boolean> => {
  try {
    const bridge = netcattyBridge.get();
    const userInfoViaMain = bridge?.googleGetUserInfo;
    if (userInfoViaMain) {
      await userInfoViaMain({ accessToken });
      return true;
    }

    const response = await fetch('https://www.googleapis.com/oauth2/v2/userinfo', {
      headers: { 'Authorization': `Bearer ${accessToken}` },
    });
    return response.ok;
  } catch {
    return false;
  }
};

// ============================================================================
// Drive Operations (appDataFolder)
// ============================================================================

/**
 * Find sync file in appDataFolder
 */
export const findSyncFile = async (
  accessToken: string,
  options?: AdapterRequestOptions
): Promise<string | null> => {
  const timeoutMs = options?.timeoutMs ?? SYNC_METADATA_TIMEOUT_MS;
  const bridge = netcattyBridge.get();
  const findViaMain = bridge?.googleDriveFindSyncFile;
  if (findViaMain) {
    const { fileId } = await runBridgeCallWithSignal(
      { ...options, timeoutMs },
      (bridgeOpts) =>
        findViaMain({
          accessToken,
          fileName: SYNC_CONSTANTS.SYNC_FILE_NAME,
          ...bridgeOpts,
        }),
    );
    return fileId || null;
  }

  const params = new URLSearchParams({
    spaces: 'appDataFolder',
    q: `name = '${SYNC_CONSTANTS.SYNC_FILE_NAME}'`,
    fields: 'files(id, name, modifiedTime)',
  });

  const url = `${SYNC_CONSTANTS.GOOGLE_DRIVE_API}/files?${params.toString()}`;
  console.log('[GoogleDrive] Searching for sync file:', url);

  try {
    return await runFetchWithTimeoutAndSignal(
      url,
      {
        headers: {
          'Authorization': `Bearer ${accessToken}`,
        },
      },
      { signal: options?.signal, timeoutMs, provider: 'Google Drive', operation: 'initialize' },
      async (response) => {
        if (!response.ok) {
          const errorData = await response.json().catch(() => ({}));
          console.error('[GoogleDrive] API error:', response.status, errorData);
          if (response.status === 403) {
            throw new Error('Google Drive API not enabled. Please enable it in Google Cloud Console.');
          }
          if (response.status === 401) {
            throw new Error('Token expired or invalid. Please reconnect.');
          }
          throw new Error(`Drive API error: ${errorData.error?.message || response.status}`);
        }
        const data = await response.json();
        console.log('[GoogleDrive] Found files:', data.files?.length || 0);
        return data.files?.[0]?.id || null;
      },
    );
  } catch (fetchError) {
    if (isSyncCancelledError(fetchError) || (fetchError as { code?: string })?.code === 'SYNC_TIMEOUT') {
      throw fetchError;
    }
    if (fetchError instanceof Error && (/Google Drive|Token expired|Drive API error/i.test(fetchError.message))) {
      throw fetchError;
    }
    console.error('[GoogleDrive] Network error:', fetchError);
    throw new Error(`Network error: ${fetchError instanceof Error ? fetchError.message : 'Failed to fetch'}`);
  }
};

/**
 * Create sync file in appDataFolder
 */
export const createSyncFile = async (
  accessToken: string,
  syncedFile: SyncedFile,
  options?: AdapterRequestOptions
): Promise<string> => {
  const timeoutMs = options?.timeoutMs ?? SYNC_TRANSFER_TIMEOUT_MS;
  const bridge = netcattyBridge.get();
  const createViaMain = bridge?.googleDriveCreateSyncFile;
  if (createViaMain) {
    const { fileId } = await runBridgeCallWithSignal(
      { ...options, timeoutMs },
      (bridgeOpts) =>
        createViaMain({
          accessToken,
          fileName: SYNC_CONSTANTS.SYNC_FILE_NAME,
          syncedFile,
          ...bridgeOpts,
        }),
    );
    return fileId;
  }

  const metadata = {
    name: SYNC_CONSTANTS.SYNC_FILE_NAME,
    parents: ['appDataFolder'],
  };

  const form = new FormData();
  form.append(
    'metadata',
    new Blob([JSON.stringify(metadata)], { type: 'application/json' })
  );
  form.append(
    'file',
    new Blob([JSON.stringify(syncedFile, null, 2)], { type: 'application/json' })
  );

  try {
    return await runFetchWithTimeoutAndSignal(
      `${SYNC_CONSTANTS.GOOGLE_DRIVE_API.replace('/v3', '/upload/v3')}/files?uploadType=multipart`,
      {
        method: 'POST',
        headers: {
          'Authorization': `Bearer ${accessToken}`,
        },
        body: form,
      },
      { signal: options?.signal, timeoutMs, provider: 'Google Drive', operation: 'upload' },
      async (response) => {
        if (!response.ok) {
          const errorData = await response.json().catch(() => ({}));
          if (response.status === 403) {
            throw new Error('Google Drive API not enabled. Please enable it in Google Cloud Console.');
          }
          if (response.status === 401) {
            throw new Error('Token expired or invalid. Please reconnect.');
          }
          throw new Error(`Failed to create file: ${errorData.error?.message || response.status}`);
        }
        const data = await response.json();
        return data.id as string;
      },
    );
  } catch (fetchError) {
    if (isSyncCancelledError(fetchError) || (fetchError as { code?: string })?.code === 'SYNC_TIMEOUT') {
      throw fetchError;
    }
    if (fetchError instanceof Error && (/Google Drive|Token expired|Failed to create/i.test(fetchError.message))) {
      throw fetchError;
    }
    console.error('[GoogleDrive] Network error:', fetchError);
    throw new Error(`Network error: ${fetchError instanceof Error ? fetchError.message : 'Failed to fetch'}`);
  }
};

/**
 * Update sync file
 */
export const updateSyncFile = async (
  accessToken: string,
  fileId: string,
  syncedFile: SyncedFile,
  options?: AdapterRequestOptions
): Promise<void> => {
  const timeoutMs = options?.timeoutMs ?? SYNC_TRANSFER_TIMEOUT_MS;
  const bridge = netcattyBridge.get();
  const updateViaMain = bridge?.googleDriveUpdateSyncFile;
  if (updateViaMain) {
    await runBridgeCallWithSignal(
      { ...options, timeoutMs },
      (bridgeOpts) => updateViaMain({ accessToken, fileId, syncedFile, ...bridgeOpts }),
    );
    return;
  }

  try {
    await runFetchWithTimeoutAndSignal(
      `${SYNC_CONSTANTS.GOOGLE_DRIVE_API.replace('/v3', '/upload/v3')}/files/${fileId}?uploadType=media`,
      {
        method: 'PATCH',
        headers: {
          'Authorization': `Bearer ${accessToken}`,
          'Content-Type': 'application/json',
        },
        body: JSON.stringify(syncedFile, null, 2),
      },
      { signal: options?.signal, timeoutMs, provider: 'Google Drive', operation: 'upload' },
      async (response) => {
        if (!response.ok) {
          const errorData = await response.json().catch(() => ({}));
          if (response.status === 403) {
            throw new Error('Google Drive API not enabled. Please enable it in Google Cloud Console.');
          }
          if (response.status === 401) {
            throw new Error('Token expired or invalid. Please reconnect.');
          }
          throw new Error(`Failed to update file: ${errorData.error?.message || response.status}`);
        }
      },
    );
  } catch (fetchError) {
    if (isSyncCancelledError(fetchError) || (fetchError as { code?: string })?.code === 'SYNC_TIMEOUT') {
      throw fetchError;
    }
    if (fetchError instanceof Error && (/Google Drive|Token expired|Failed to update/i.test(fetchError.message))) {
      throw fetchError;
    }
    console.error('[GoogleDrive] Network error:', fetchError);
    throw new Error(`Network error: ${fetchError instanceof Error ? fetchError.message : 'Failed to fetch'}`);
  }
};

/**
 * Download sync file
 */
export const downloadSyncFile = async (
  accessToken: string,
  fileId: string,
  options?: AdapterRequestOptions
): Promise<SyncedFile | null> => {
  const timeoutMs = options?.timeoutMs ?? SYNC_TRANSFER_TIMEOUT_MS;
  const bridge = netcattyBridge.get();
  const downloadViaMain = bridge?.googleDriveDownloadSyncFile;
  if (downloadViaMain) {
    const { syncedFile } = await runBridgeCallWithSignal(
      { ...options, timeoutMs },
      (bridgeOpts) => downloadViaMain({ accessToken, fileId, ...bridgeOpts }),
    );
    return (syncedFile as SyncedFile | null) || null;
  }

  try {
    return await runFetchWithTimeoutAndSignal(
      `${SYNC_CONSTANTS.GOOGLE_DRIVE_API}/files/${fileId}?alt=media`,
      {
        headers: {
          'Authorization': `Bearer ${accessToken}`,
        },
      },
      { signal: options?.signal, timeoutMs, provider: 'Google Drive', operation: 'download' },
      async (response) => {
        if (!response.ok) {
          if (response.status === 404) {
            return null;
          }
          const errorData = await response.json().catch(() => ({}));
          if (response.status === 403) {
            throw new Error('Google Drive API not enabled. Please enable it in Google Cloud Console.');
          }
          if (response.status === 401) {
            throw new Error('Token expired or invalid. Please reconnect.');
          }
          throw new Error(`Failed to download file: ${errorData.error?.message || response.status}`);
        }
        return (await response.json()) as SyncedFile;
      },
    );
  } catch (fetchError) {
    if (isSyncCancelledError(fetchError) || (fetchError as { code?: string })?.code === 'SYNC_TIMEOUT') {
      throw fetchError;
    }
    if (fetchError instanceof Error && (/Google Drive|Token expired|Failed to download/i.test(fetchError.message))) {
      throw fetchError;
    }
    console.error('[GoogleDrive] Network error:', fetchError);
    throw new Error(`Network error: ${fetchError instanceof Error ? fetchError.message : 'Failed to fetch'}`);
  }
};

/**
 * Delete sync file
 */
export const deleteSyncFile = async (
  accessToken: string,
  fileId: string,
  options?: AdapterRequestOptions
): Promise<void> => {
  const timeoutMs = options?.timeoutMs ?? SYNC_METADATA_TIMEOUT_MS;
  const bridge = netcattyBridge.get();
  const deleteViaMain = bridge?.googleDriveDeleteSyncFile;
  if (deleteViaMain) {
    await runBridgeCallWithSignal(
      { ...options, timeoutMs },
      (bridgeOpts) => deleteViaMain({ accessToken, fileId, ...bridgeOpts }),
    );
    return;
  }

  try {
    await runFetchWithTimeoutAndSignal(
      `${SYNC_CONSTANTS.GOOGLE_DRIVE_API}/files/${fileId}`,
      {
        method: 'DELETE',
        headers: {
          'Authorization': `Bearer ${accessToken}`,
        },
      },
      { signal: options?.signal, timeoutMs, provider: 'Google Drive', operation: 'delete' },
      async (response) => {
        if (!response.ok && response.status !== 404) {
          const errorData = await response.json().catch(() => ({}));
          if (response.status === 403) {
            throw new Error('Google Drive API not enabled. Please enable it in Google Cloud Console.');
          }
          if (response.status === 401) {
            throw new Error('Token expired or invalid. Please reconnect.');
          }
          throw new Error(`Failed to delete file: ${errorData.error?.message || response.status}`);
        }
      },
    );
  } catch (fetchError) {
    if (isSyncCancelledError(fetchError) || (fetchError as { code?: string })?.code === 'SYNC_TIMEOUT') {
      throw fetchError;
    }
    if (fetchError instanceof Error && (/Google Drive|Token expired|Failed to delete/i.test(fetchError.message))) {
      throw fetchError;
    }
    console.error('[GoogleDrive] Network error:', fetchError);
    throw new Error(`Network error: ${fetchError instanceof Error ? fetchError.message : 'Failed to fetch'}`);
  }
};

// ============================================================================
// Google Drive Adapter Class
// ============================================================================

export class GoogleDriveAdapter extends OAuthPKCEAdapterBase {
  protected buildProviderAuthUrl(redirectUri: string): Promise<{ url: string; pkce: PKCEChallenge }> {
    return buildAuthUrl(redirectUri);
  }

  protected exchangeProviderCode(
    code: string,
    codeVerifier: string,
    redirectUri: string
  ): Promise<OAuthTokens> {
    return exchangeCodeForTokens(code, codeVerifier, redirectUri);
  }

  protected refreshProviderToken(
    refreshToken: string,
    options?: AdapterRequestOptions,
  ): Promise<OAuthTokens> {
    return refreshAccessToken(refreshToken, options);
  }

  protected fetchProviderUserInfo(accessToken: string): Promise<ProviderAccount> {
    return getUserInfo(accessToken);
  }

  protected validateProviderToken(accessToken: string): Promise<boolean> {
    return validateToken(accessToken);
  }

  protected override mergeRefreshedTokens(
    refreshed: OAuthTokens,
    priorRefreshToken: string
  ): OAuthTokens {
    // Google's refresh response frequently omits refresh_token (it does not
    // rotate on every refresh). Never let a missing value clobber the working
    // refresh token, or the persisted connection becomes unrefreshable.
    return {
      ...refreshed,
      refreshToken: refreshed.refreshToken || priorRefreshToken,
    };
  }

  /**
   * Initialize or find sync file
   */
  async initializeSync(options?: AdapterRequestOptions): Promise<string | null> {
    const accessToken = await this.ensureValidToken(options);
    this.fileId = await findSyncFile(accessToken, options);
    return this.fileId;
  }

  /**
   * Upload sync file
   */
  async upload(syncedFile: SyncedFile, options?: AdapterRequestOptions): Promise<string> {
    const accessToken = await this.ensureValidToken(options);

    if (this.fileId) {
      await updateSyncFile(accessToken, this.fileId, syncedFile, options);
      return this.fileId;
    } else {
      this.fileId = await createSyncFile(accessToken, syncedFile, options);
      return this.fileId;
    }
  }

  /**
   * Download sync file
   */
  async download(options?: AdapterRequestOptions): Promise<SyncedFile | null> {
    const accessToken = await this.ensureValidToken(options);

    if (!this.fileId) {
      this.fileId = await findSyncFile(accessToken, options);
    }

    if (!this.fileId) {
      return null;
    }

    return downloadSyncFile(accessToken, this.fileId, options);
  }

  /**
   * Delete sync data
   */
  async deleteSync(options?: AdapterRequestOptions): Promise<void> {
    if (!this.tokens || !this.fileId) {
      return;
    }

    const accessToken = await this.ensureValidToken(options);
    await deleteSyncFile(accessToken, this.fileId, options);
    this.fileId = null;
  }
}

export default GoogleDriveAdapter;

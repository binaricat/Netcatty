/**
 * Google OAuth Bridge (main process)
 *
 * Renderer fetches to Google's OAuth token endpoint can be blocked by CORS.
 * This bridge proxies Google token exchange/refresh and userinfo via the main process.
 */

const GOOGLE_TOKEN_URL = "https://oauth2.googleapis.com/token";
const GOOGLE_USERINFO_URL = "https://www.googleapis.com/oauth2/v2/userinfo";
const GOOGLE_DRIVE_API = "https://www.googleapis.com/drive/v3";
const GOOGLE_DRIVE_UPLOAD_API = "https://www.googleapis.com/upload/drive/v3";
const DEFAULT_SYNC_FILE_NAME = "netcatty-vault.json";
const { randomUUID } = require("node:crypto");
const {
  isNonEmptyString,
  safeJsonParse,
  describeNetworkError,
  resolveFetch,
  postOAuthForm,
} = require("./oauthHttpHelper.cjs");
const {
  DEFAULT_METADATA_TIMEOUT_MS,
  DEFAULT_TRANSFER_TIMEOUT_MS,
  createRequestAbortContext,
  createSyncCancelledError,
  createSyncTimeoutError,
} = require("./cloudSyncBridge.cjs");

const describeGoogleApiError = (status, text) => {
  const data = safeJsonParse(text);
  const msg =
    data?.error?.message ||
    data?.error_description ||
    data?.error ||
    (typeof text === "string" && text.trim().length ? text.trim() : "Unknown error");
  return `${status} - ${String(msg).slice(0, 300)}`;
};

/**
 * @param {Electron.IpcMain} ipcMain
 * @param {import('electron')=} electronModule
 */
function registerHandlers(ipcMain, electronModule) {
  const fetchImpl = resolveFetch(electronModule);

  ipcMain.handle("netcatty:google:oauth:exchange", async (_event, payload) => {
    const clientId = payload?.clientId;
    const clientSecret = payload?.clientSecret;
    const code = payload?.code;
    const codeVerifier = payload?.codeVerifier;
    const redirectUri = payload?.redirectUri;

    if (!isNonEmptyString(clientId)) throw new Error("Missing Google clientId");
    if (!isNonEmptyString(code)) throw new Error("Missing authorization code");
    if (!isNonEmptyString(codeVerifier)) throw new Error("Missing codeVerifier");
    if (!isNonEmptyString(redirectUri)) throw new Error("Missing redirectUri");

    const body = new URLSearchParams({
      client_id: clientId,
      code,
      code_verifier: codeVerifier,
      grant_type: "authorization_code",
      redirect_uri: redirectUri,
    });
    if (isNonEmptyString(clientSecret)) {
      body.set("client_secret", clientSecret);
    }

    const data = await postOAuthForm(fetchImpl, GOOGLE_TOKEN_URL, body, {
      label: "Google token exchange",
      serviceLabel: "Google services",
    });

    return {
      accessToken: data.access_token,
      refreshToken: data.refresh_token,
      expiresAt: Date.now() + (data.expires_in || 0) * 1000,
      tokenType: data.token_type,
      scope: data.scope,
    };
  });

  ipcMain.handle("netcatty:google:oauth:refresh", async (event, payload) => {
    const clientId = payload?.clientId;
    const clientSecret = payload?.clientSecret;
    const refreshToken = payload?.refreshToken;

    if (!isNonEmptyString(clientId)) throw new Error("Missing Google clientId");
    if (!isNonEmptyString(refreshToken)) throw new Error("Missing refreshToken");

    const body = new URLSearchParams({
      client_id: clientId,
      refresh_token: refreshToken,
      grant_type: "refresh_token",
    });
    if (isNonEmptyString(clientSecret)) {
      body.set("client_secret", clientSecret);
    }

    const timeoutMs = payload?.timeoutMs || DEFAULT_METADATA_TIMEOUT_MS;
    const abortCtx = createRequestAbortContext({
      requestId: payload?.requestId,
      timeoutMs,
      senderId: event?.sender?.id,
    });
    try {
      const data = await postOAuthForm(fetchImpl, GOOGLE_TOKEN_URL, body, {
        label: "Google token refresh",
        serviceLabel: "Google services",
        signal: abortCtx.signal,
      });

      return {
        accessToken: data.access_token,
        refreshToken,
        expiresAt: Date.now() + (data.expires_in || 0) * 1000,
        tokenType: data.token_type,
        scope: data.scope,
      };
    } catch (err) {
      if (abortCtx.wasCancelled()) throw createSyncCancelledError();
      if (abortCtx.wasTimedOut()) throw createSyncTimeoutError("Google Drive", "token refresh", timeoutMs);
      throw err;
    } finally {
      abortCtx.cleanup();
    }
  });

  ipcMain.handle("netcatty:google:oauth:userinfo", async (_event, payload) => {
    const accessToken = payload?.accessToken;
    if (!isNonEmptyString(accessToken)) throw new Error("Missing accessToken");

    let res;
    try {
      res = await fetchImpl(GOOGLE_USERINFO_URL, {
        headers: {
          Authorization: `Bearer ${accessToken}`,
        },
      });
    } catch (err) {
      throw new Error(
        `Google userinfo network error. Check your network/VPN and whether Google services are reachable. (${describeNetworkError(err)})`
      );
    }

    const text = await res.text();
    if (!res.ok) {
      throw new Error(`Google userinfo failed: ${res.status} - ${text.slice(0, 200)}`);
    }

    try {
      return JSON.parse(text);
    } catch {
      throw new Error(`Google userinfo invalid JSON: ${text.slice(0, 200)}`);
    }
  });

  // Google Drive API (appDataFolder) - proxied to avoid CORS/COEP issues in renderer
  ipcMain.handle("netcatty:google:drive:findSyncFile", async (event, payload) => {
    const accessToken = payload?.accessToken;
    const fileName = isNonEmptyString(payload?.fileName) ? payload.fileName : DEFAULT_SYNC_FILE_NAME;
    if (!isNonEmptyString(accessToken)) throw new Error("Missing accessToken");

    const timeoutMs = payload?.timeoutMs || DEFAULT_METADATA_TIMEOUT_MS;
    const abortCtx = createRequestAbortContext({
      requestId: payload?.requestId,
      timeoutMs,
      senderId: event?.sender?.id,
    });
    try {
      const params = new URLSearchParams({
        spaces: "appDataFolder",
        q: `name = '${fileName}'`,
        fields: "files(id, name, modifiedTime)",
      });

      let res;
      try {
        res = await fetchImpl(`${GOOGLE_DRIVE_API}/files?${params.toString()}`, {
          headers: {
            Authorization: `Bearer ${accessToken}`,
            Accept: "application/json",
          },
          signal: abortCtx.signal,
        });
      } catch (err) {
        if (abortCtx.wasCancelled()) throw createSyncCancelledError();
        if (abortCtx.wasTimedOut()) throw createSyncTimeoutError("Google Drive", "initialize", timeoutMs);
        throw new Error(
          `Google Drive network error. Check your network/VPN and whether Google services are reachable. (${describeNetworkError(err)})`
        );
      }

      const text = await res.text();
      if (!res.ok) {
        if (res.status === 403) {
          throw new Error("Google Drive API not enabled. Please enable it in Google Cloud Console.");
        }
        if (res.status === 401) {
          throw new Error("Token expired or invalid. Please reconnect Google Drive.");
        }
        throw new Error(`Google Drive API error: ${describeGoogleApiError(res.status, text)}`);
      }

      const data = safeJsonParse(text);
      const fileId = data?.files?.[0]?.id || null;
      return { fileId };
    } finally {
      abortCtx.cleanup();
    }
  });

  ipcMain.handle("netcatty:google:drive:createSyncFile", async (event, payload) => {
    const accessToken = payload?.accessToken;
    const fileName = isNonEmptyString(payload?.fileName) ? payload.fileName : DEFAULT_SYNC_FILE_NAME;
    const syncedFile = payload?.syncedFile;
    if (!isNonEmptyString(accessToken)) throw new Error("Missing accessToken");
    if (!syncedFile) throw new Error("Missing syncedFile");

    const timeoutMs = payload?.timeoutMs || DEFAULT_TRANSFER_TIMEOUT_MS;
    const abortCtx = createRequestAbortContext({
      requestId: payload?.requestId,
      timeoutMs,
      senderId: event?.sender?.id,
    });
    try {
      const boundary = `----netcatty_${randomUUID()}`;
      const metadata = JSON.stringify({
        name: fileName,
        parents: ["appDataFolder"],
      });
      const content = JSON.stringify(syncedFile, null, 2);

      const body =
        `--${boundary}\r\n` +
        `Content-Type: application/json; charset=UTF-8\r\n\r\n` +
        `${metadata}\r\n` +
        `--${boundary}\r\n` +
        `Content-Type: application/json; charset=UTF-8\r\n\r\n` +
        `${content}\r\n` +
        `--${boundary}--\r\n`;

      let res;
      try {
        res = await fetchImpl(`${GOOGLE_DRIVE_UPLOAD_API}/files?uploadType=multipart`, {
          method: "POST",
          headers: {
            Authorization: `Bearer ${accessToken}`,
            Accept: "application/json",
            "Content-Type": `multipart/related; boundary=${boundary}`,
          },
          body,
          signal: abortCtx.signal,
        });
      } catch (err) {
        if (abortCtx.wasCancelled()) throw createSyncCancelledError();
        if (abortCtx.wasTimedOut()) throw createSyncTimeoutError("Google Drive", "upload", timeoutMs);
        throw new Error(
          `Google Drive upload network error. Check your network/VPN and whether Google services are reachable. (${describeNetworkError(err)})`
        );
      }

      const text = await res.text();
      if (!res.ok) {
        if (res.status === 403) {
          throw new Error("Google Drive API not enabled. Please enable it in Google Cloud Console.");
        }
        if (res.status === 401) {
          throw new Error("Token expired or invalid. Please reconnect Google Drive.");
        }
        throw new Error(`Google Drive upload error: ${describeGoogleApiError(res.status, text)}`);
      }

      const data = safeJsonParse(text);
      const fileId = data?.id;
      if (!isNonEmptyString(fileId)) {
        throw new Error(`Google Drive upload invalid response: ${text.slice(0, 200)}`);
      }

      return { fileId };
    } finally {
      abortCtx.cleanup();
    }
  });

  ipcMain.handle("netcatty:google:drive:updateSyncFile", async (event, payload) => {
    const accessToken = payload?.accessToken;
    const fileId = payload?.fileId;
    const syncedFile = payload?.syncedFile;
    if (!isNonEmptyString(accessToken)) throw new Error("Missing accessToken");
    if (!isNonEmptyString(fileId)) throw new Error("Missing fileId");
    if (!syncedFile) throw new Error("Missing syncedFile");

    const timeoutMs = payload?.timeoutMs || DEFAULT_TRANSFER_TIMEOUT_MS;
    const abortCtx = createRequestAbortContext({
      requestId: payload?.requestId,
      timeoutMs,
      senderId: event?.sender?.id,
    });
    try {
      let res;
      try {
        res = await fetchImpl(`${GOOGLE_DRIVE_UPLOAD_API}/files/${encodeURIComponent(fileId)}?uploadType=media`, {
          method: "PATCH",
          headers: {
            Authorization: `Bearer ${accessToken}`,
            Accept: "application/json",
            "Content-Type": "application/json",
          },
          body: JSON.stringify(syncedFile, null, 2),
          signal: abortCtx.signal,
        });
      } catch (err) {
        if (abortCtx.wasCancelled()) throw createSyncCancelledError();
        if (abortCtx.wasTimedOut()) throw createSyncTimeoutError("Google Drive", "upload", timeoutMs);
        throw new Error(
          `Google Drive update network error. Check your network/VPN and whether Google services are reachable. (${describeNetworkError(err)})`
        );
      }

      const text = await res.text();
      if (!res.ok) {
        if (res.status === 403) {
          throw new Error("Google Drive API not enabled. Please enable it in Google Cloud Console.");
        }
        if (res.status === 401) {
          throw new Error("Token expired or invalid. Please reconnect Google Drive.");
        }
        throw new Error(`Google Drive update error: ${describeGoogleApiError(res.status, text)}`);
      }

      return { ok: true };
    } finally {
      abortCtx.cleanup();
    }
  });

  ipcMain.handle("netcatty:google:drive:downloadSyncFile", async (event, payload) => {
    const accessToken = payload?.accessToken;
    const fileId = payload?.fileId;
    if (!isNonEmptyString(accessToken)) throw new Error("Missing accessToken");
    if (!isNonEmptyString(fileId)) throw new Error("Missing fileId");

    const timeoutMs = payload?.timeoutMs || DEFAULT_TRANSFER_TIMEOUT_MS;
    const abortCtx = createRequestAbortContext({
      requestId: payload?.requestId,
      timeoutMs,
      senderId: event?.sender?.id,
    });
    try {
      let res;
      try {
        res = await fetchImpl(`${GOOGLE_DRIVE_API}/files/${encodeURIComponent(fileId)}?alt=media`, {
          headers: {
            Authorization: `Bearer ${accessToken}`,
            Accept: "application/json",
          },
          signal: abortCtx.signal,
        });
      } catch (err) {
        if (abortCtx.wasCancelled()) throw createSyncCancelledError();
        if (abortCtx.wasTimedOut()) throw createSyncTimeoutError("Google Drive", "download", timeoutMs);
        throw new Error(
          `Google Drive download network error. Check your network/VPN and whether Google services are reachable. (${describeNetworkError(err)})`
        );
      }

      const text = await res.text();
      if (!res.ok) {
        if (res.status === 404) return { syncedFile: null };
        if (res.status === 401) {
          throw new Error("Token expired or invalid. Please reconnect Google Drive.");
        }
        throw new Error(`Google Drive download error: ${describeGoogleApiError(res.status, text)}`);
      }

      const data = safeJsonParse(text);
      if (!data) {
        throw new Error(`Google Drive download invalid JSON: ${text.slice(0, 200)}`);
      }

      return { syncedFile: data };
    } finally {
      abortCtx.cleanup();
    }
  });

  ipcMain.handle("netcatty:google:drive:deleteSyncFile", async (event, payload) => {
    const accessToken = payload?.accessToken;
    const fileId = payload?.fileId;
    if (!isNonEmptyString(accessToken)) throw new Error("Missing accessToken");
    if (!isNonEmptyString(fileId)) throw new Error("Missing fileId");

    const timeoutMs = payload?.timeoutMs || DEFAULT_METADATA_TIMEOUT_MS;
    const abortCtx = createRequestAbortContext({
      requestId: payload?.requestId,
      timeoutMs,
      senderId: event?.sender?.id,
    });
    try {
      let res;
      try {
        res = await fetchImpl(`${GOOGLE_DRIVE_API}/files/${encodeURIComponent(fileId)}`, {
          method: "DELETE",
          headers: {
            Authorization: `Bearer ${accessToken}`,
            Accept: "application/json",
          },
          signal: abortCtx.signal,
        });
      } catch (err) {
        if (abortCtx.wasCancelled()) throw createSyncCancelledError();
        if (abortCtx.wasTimedOut()) throw createSyncTimeoutError("Google Drive", "delete", timeoutMs);
        throw new Error(
          `Google Drive delete network error. Check your network/VPN and whether Google services are reachable. (${describeNetworkError(err)})`
        );
      }

      if (!res.ok && res.status !== 404) {
        const text = await res.text();
        if (res.status === 401) {
          throw new Error("Token expired or invalid. Please reconnect Google Drive.");
        }
        throw new Error(`Google Drive delete error: ${describeGoogleApiError(res.status, text)}`);
      }

      return { ok: true };
    } finally {
      abortCtx.cleanup();
    }
  });
}

module.exports = { registerHandlers };

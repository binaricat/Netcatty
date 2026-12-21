import { usePluginThemeRuntime } from './usePluginThemeRuntime';
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type SetStateAction } from 'react';

import { runThemeTransition, type ThemeTransitionMode } from './themeTransition';
import { publishAppearanceChromeSnapshot } from './appearanceChromeStore';
import {
  publishSettingsChromeSnapshot,
  registerSettingsChromeActions,
} from './settingsChromeStore';
import {
  publishTerminalSettingsSnapshot,
  registerTerminalSettingsActions,
} from './terminalSettingsStore';
import { SyncConfig, TerminalSettings, HotkeyScheme, CustomKeyBindings, DEFAULT_KEY_BINDINGS, UILanguage, SessionLogFormat, normalizeTerminalSettings } from '../../domain/models';
import {
  normalizeAppLockTimeoutMinutes,
  type AppLockSettings,
  type AppLockTimeoutMinutes,
} from '../../domain/appLock';
import {
  DEFAULT_HTTP_NETWORK_PROXY,
  areHttpNetworkProxySettingsEqual,
  normalizeHttpNetworkProxySettings,
  type HttpNetworkProxySettings,
} from '../../domain/httpNetworkProxy';
import {
  STORAGE_KEY_COLOR,
  STORAGE_KEY_SYNC,
  STORAGE_KEY_TERM_THEME,
  STORAGE_KEY_TERM_FOLLOW_APP_THEME,
  STORAGE_KEY_TERM_THEME_DARK,
  STORAGE_KEY_TERM_THEME_LIGHT,
  STORAGE_KEY_THEME,
  STORAGE_KEY_TERM_FONT_FAMILY,
  STORAGE_KEY_TERM_FONT_SIZE,
  STORAGE_KEY_TERM_SETTINGS,
  STORAGE_KEY_HOTKEY_SCHEME,
  STORAGE_KEY_CUSTOM_KEY_BINDINGS,
  STORAGE_KEY_HOTKEY_RECORDING,
  STORAGE_KEY_CUSTOM_CSS,
  STORAGE_KEY_UI_ELEMENT_SIZING,
  STORAGE_KEY_UI_LANGUAGE,
  STORAGE_KEY_ACCENT_MODE,
  STORAGE_KEY_UI_THEME_LIGHT,
  STORAGE_KEY_UI_THEME_DARK,
  STORAGE_KEY_UI_FONT_FAMILY,
  STORAGE_KEY_SFTP_DOUBLE_CLICK_BEHAVIOR,
  STORAGE_KEY_SFTP_AUTO_SYNC,
  STORAGE_KEY_SFTP_SHOW_HIDDEN_FILES,
  STORAGE_KEY_SFTP_USE_COMPRESSED_UPLOAD,
  STORAGE_KEY_SFTP_AUTO_OPEN_SIDEBAR,
  STORAGE_KEY_SFTP_FOLLOW_TERMINAL_CWD,
  STORAGE_KEY_SFTP_TRANSFER_CONCURRENCY,
  STORAGE_KEY_SFTP_SKIP_UNCHANGED,
  STORAGE_KEY_SSH_TRANSPORT_IDLE_TTL_MS,
  STORAGE_KEY_SFTP_TRANSFER_POOL_IDLE_TTL_MS,
  STORAGE_KEY_SFTP_DEFAULT_VIEW_MODE,
  STORAGE_KEY_EDITOR_WORD_WRAP,
  STORAGE_KEY_SESSION_LOGS_ENABLED,
  STORAGE_KEY_RESTORE_PREVIOUS_SESSION,
  STORAGE_KEY_RESTORE_TERMINAL_CWD,
  STORAGE_KEY_STARTUP_LANDING,
  STORAGE_KEY_SESSION_LOGS_DIR,
  STORAGE_KEY_SESSION_LOGS_FORMAT,
  STORAGE_KEY_SESSION_LOGS_TIMESTAMPS_ENABLED,
  STORAGE_KEY_REMOTE_DESKTOP_AUTO_RECORD,
  STORAGE_KEY_REMOTE_DESKTOP_RECORDING_FPS,
  STORAGE_KEY_REMOTE_DESKTOP_RECORDING_INCLUDE_AUDIO,
  STORAGE_KEY_REMOTE_DESKTOP_RECORDING_MAX_MB,
  STORAGE_KEY_REMOTE_DESKTOP_RECORDING_RETENTION_DAYS,
  STORAGE_KEY_SSH_DEBUG_LOGS_ENABLED,
  STORAGE_KEY_SSH_DEEP_LINK_ENABLED,
  STORAGE_KEY_JMS_DEEP_LINK_ENABLED,
  STORAGE_KEY_EXPLORER_CONTEXT_MENU_ENABLED,
  STORAGE_KEY_TOGGLE_WINDOW_HOTKEY,
  STORAGE_KEY_CLOSE_TO_TRAY,
  STORAGE_KEY_SHOW_TRAY_ICON,
  STORAGE_KEY_AUTO_LAUNCH_ENABLED,
  STORAGE_KEY_HTTP_NETWORK_PROXY,
  STORAGE_KEY_GLOBAL_DEFAULT_PROXY_PROFILE,
  STORAGE_KEY_GLOBAL_HOTKEY_ENABLED,
  STORAGE_KEY_WINDOW_OPACITY,
  STORAGE_KEY_WINDOW_BACKGROUND_BLUR,
  STORAGE_KEY_APP_ICON_VARIANT,
  STORAGE_KEY_AUTO_UPDATE_ENABLED,
  STORAGE_KEY_WORKSPACE_FOCUS_STYLE,
  STORAGE_KEY_SHOW_RECENT_HOSTS,
  STORAGE_KEY_HOST_CLICK_BEHAVIOR,
  STORAGE_KEY_SHOW_ONLY_UNGROUPED_HOSTS_IN_ROOT,
  STORAGE_KEY_SHOW_SFTP_TAB,
  STORAGE_KEY_SHOW_HOST_TREE_SIDEBAR,
  STORAGE_KEY_REMOVE_TOP_TABS_DRAG_AREA,
  STORAGE_KEY_TERMINAL_SIDE_PANEL_AUTO_OPEN,
  STORAGE_KEY_TERMINAL_SIDE_PANEL_AUTO_OPEN_TAB,
  STORAGE_KEY_LOCAL_SHELL_SIDE_PANEL_AUTO_OPEN,
  STORAGE_KEY_LOCAL_SHELL_SIDE_PANEL_AUTO_OPEN_TAB,
  STORAGE_KEY_SHELL_ONLY_TAB_NUMBER_SHORTCUTS,
  STORAGE_KEY_SHOW_TAB_NUMBER_BADGES,
  STORAGE_KEY_DISABLE_TERMINAL_FONT_ZOOM,
} from '../../infrastructure/config/storageKeys';
import { applyDocumentLocale, resolveDefaultUiLocale, resolveSupportedLocale } from '../../infrastructure/config/i18n';
import {
  addCustomKeyBindingExtra,
  areCustomKeyBindingsEqual,
  nextCustomKeyBindingsSyncVersion,
  parseCustomKeyBindingsStorageRecord,
  removeCustomKeyBindingExtra,
  resetCustomKeyBinding,
  resolveKeyBindings,
  serializeCustomKeyBindingsStorageRecord,
  shouldApplyIncomingCustomKeyBindingsRecord,
  updateCustomKeyBinding as updateCustomKeyBindingRecord,
  updateCustomKeyBindingExtra,
} from '../../domain/customKeyBindings';
import { resolveGlobalTerminalAppearance, idleThemeUserIntent } from '../../domain/terminalAppearanceRuntime';
import { DEFAULT_FONT_SIZE, TERMINAL_FONT_AUTO } from '../../infrastructure/config/fonts';
import { getUiThemeById } from '../../infrastructure/config/uiThemes';
import { DEFAULT_UI_FONT_ID, withWindowsEmojiFallback } from '../../infrastructure/config/uiFonts';
import { uiFontStore, useUIFontsLoaded } from './uiFontStore';
import { localStorageAdapter } from '../../infrastructure/persistence/localStorageAdapter';
import {
  normalizeGlobalDefaultProxyProfileId,
  publishActiveGlobalDefaultProxyProfileId,
  registerGlobalDefaultProxyProfileSetter,
} from '../../domain/globalDefaultProxy';
import { netcattyBridge } from '../../infrastructure/services/netcattyBridge';
import {
  resolveSftpTransferConcurrency,
  resolveSftpSkipUnchangedEnabled,
} from './sftp/transferConcurrency';
import { resolveSshTransportIdleTtlMs } from '../../infrastructure/config/sshTransportIdleTtl';
import {
  DEFAULT_ACCENT_MODE,
  DEFAULT_DARK_UI_THEME,
  DEFAULT_EDITOR_WORD_WRAP,
  DEFAULT_HOTKEY_SCHEME,
  DEFAULT_LIGHT_UI_THEME,
  DEFAULT_SESSION_LOGS_ENABLED,
  DEFAULT_SESSION_LOGS_FORMAT,
  DEFAULT_SESSION_LOGS_TIMESTAMPS_ENABLED,
  DEFAULT_SFTP_AUTO_OPEN_SIDEBAR,
  DEFAULT_SFTP_FOLLOW_TERMINAL_CWD,
  DEFAULT_SFTP_AUTO_SYNC,
  DEFAULT_SFTP_DEFAULT_VIEW_MODE,
  DEFAULT_SFTP_DOUBLE_CLICK_BEHAVIOR,
  DEFAULT_SFTP_SHOW_HIDDEN_FILES,
  DEFAULT_SFTP_USE_COMPRESSED_UPLOAD,
  DEFAULT_SHOW_ONLY_UNGROUPED_HOSTS_IN_ROOT,
  DEFAULT_SHOW_RECENT_HOSTS,
  DEFAULT_HOST_CLICK_BEHAVIOR,
  DEFAULT_SHOW_SFTP_TAB,
  DEFAULT_SHOW_HOST_TREE_SIDEBAR,
  DEFAULT_REMOVE_TOP_TABS_DRAG_AREA,
  DEFAULT_SHELL_ONLY_TAB_NUMBER_SHORTCUTS,
  DEFAULT_SHOW_TAB_NUMBER_BADGES,
  DEFAULT_DISABLE_TERMINAL_FONT_ZOOM,
  DEFAULT_SSH_DEBUG_LOGS_ENABLED,
  DEFAULT_SSH_DEEP_LINK_ENABLED,
  DEFAULT_JMS_DEEP_LINK_ENABLED,
  DEFAULT_EXPLORER_CONTEXT_MENU_ENABLED,
  DEFAULT_TERMINAL_THEME,
  DEFAULT_THEME,
  DEFAULT_WINDOW_OPACITY,
  applyThemeTokens,
  areTerminalSettingsEqual,
  createCustomKeyBindingsSyncOrigin,
  getSystemPreference,
  isValidHslToken,
  isValidTheme,
  isValidUiFontId,
  isValidUiThemeId,
  migrateIncomingTerminalFontId,
  migrateMaterializedAutoCloseOnExitDefault,
  migrateMaterializedShiftEnterNewlineDefault,
  readStoredString,
  serializeTerminalSettings,
  type HostClickBehavior,
} from './settingsStateDefaults';
import { isHostClickBehavior } from '../../domain/hostClickBehavior';
import {
  resolveStartupLandingSetting,
  type StartupLanding,
} from '../../domain/startupLanding';
import { resolveRestorePreviousSessionSetting, resolveRestoreTerminalCwdSetting } from './sessionRestoreSettings';
import { sessionRestoreStorage } from './sessionRestoreStorage';
import {
  DEFAULT_JUMPSERVER_RDP_LAUNCH_MODE,
  DEFAULT_REMOTE_DESKTOP_AUTO_RECORD,
  DEFAULT_REMOTE_DESKTOP_RECORDING_FPS,
  DEFAULT_REMOTE_DESKTOP_RECORDING_INCLUDE_AUDIO,
  DEFAULT_REMOTE_DESKTOP_RECORDING_MAX_MB,
  DEFAULT_REMOTE_DESKTOP_RECORDING_RETENTION_DAYS,
  isJumpServerRdpLaunchMode,
  normalizeRemoteDesktopRecordingFps,
  normalizeRemoteDesktopRecordingMaxMb,
  normalizeRemoteDesktopRecordingRetentionDays,
  STORAGE_KEY_JUMPSERVER_RDP_LAUNCH_MODE,
  useSettingsStorageSync,
  type JumpServerRdpLaunchMode,
  type RemoteDesktopRecordingFps,
} from './settingsStorageSync';
export {
  DEFAULT_JUMPSERVER_RDP_LAUNCH_MODE,
  DEFAULT_REMOTE_DESKTOP_AUTO_RECORD,
  DEFAULT_REMOTE_DESKTOP_RECORDING_FPS,
  DEFAULT_REMOTE_DESKTOP_RECORDING_INCLUDE_AUDIO,
  DEFAULT_REMOTE_DESKTOP_RECORDING_MAX_MB,
  DEFAULT_REMOTE_DESKTOP_RECORDING_RETENTION_DAYS,
  STORAGE_KEY_JUMPSERVER_RDP_LAUNCH_MODE,
  type JumpServerRdpLaunchMode,
  type RemoteDesktopRecordingFps,
};
import { useSettingsIpcSync } from './settingsIpcSync';
import { TERMINAL_THEME_AUTO } from '../../domain/terminalAppearance';
import { customThemeStore, useCustomThemes } from '../state/customThemeStore';
import { useSystemSettingsEffects } from './systemSettingsEffects';
import { resolveAppIconVariant, type AppIconVariant } from '../../domain/appIconVariant';
import { DEFAULT_APP_ICON_VARIANT } from '../../infrastructure/config/appIconVariants';
import { applyCustomCssToDocument } from '../../lib/customCss';
import { applyUIElementSizingToDocument } from '../../lib/uiElementSizingCss';
import {
  areUIElementSizingSettingsEqual,
  normalizeUIElementSizingSettings,
  type UIElementSizingSettings,
} from '../../domain/uiElementSizing';
import {
  DEFAULT_TERMINAL_SIDE_PANEL_AUTO_OPEN_ENABLED,
  DEFAULT_TERMINAL_SIDE_PANEL_AUTO_OPEN_TAB,
  isTerminalSidePanelAutoOpenTab,
  type TerminalSidePanelAutoOpenTab,
} from '../../domain/terminalSidePanelAutoOpen';
import {
  parseWindowOpacityRecord,
  shouldApplyWindowOpacityRecord,
  updateWindowOpacityRecord,
  toggleWindowOpacityRecord,
  type WindowOpacityMutationSource,
  type WindowOpacityRecord,
} from './windowOpacitySync';
import {
  parseCustomAccentRecord,
  serializeCustomAccentRecord,
  shouldApplyCustomAccentRecord,
  shouldBroadcastCustomAccentChange,
  type CustomAccentMutationSource,
  type CustomAccentRecord,
} from './customAccentSync';
import {
  createLocalTerminalFontSizeRecord,
  createTerminalFontSizeSyncOrigin,
  parseTerminalFontSizeRecord,
  resolveAuthoritativeTerminalFontSizeStorage,
  resolveIncomingTerminalFontSize,
  shouldBroadcastTerminalFontSizeChange,
  type TerminalFontSizeMutationSource,
  type TerminalFontSizeRecord,
} from './terminalFontSizeSync';
import {
  hasPersistedAppearanceChanged,
  resolveAppearanceSyncState,
  shouldPersistAndBroadcastSettingChange,
  type AppearanceMutationSources,
  type AppearanceRenderSnapshot,
  type AppearanceSyncEvent,
  type SettingMutationSource,
} from './appearanceSync';

export const useSettingsState = (options: { enableSettingsSync?: boolean; enableSystemEffects?: boolean } = {}) => {
  const pluginThemeRevision = usePluginThemeRuntime();
  const enableSettingsSync = options.enableSettingsSync !== false;
  const enableSystemEffects = options.enableSystemEffects !== false;
  const initialCustomKeyBindingsRecord =
    parseCustomKeyBindingsStorageRecord(localStorageAdapter.readString(STORAGE_KEY_CUSTOM_KEY_BINDINGS));
  const uiFontsLoaded = useUIFontsLoaded();
  const [theme, setThemeState] = useState<'dark' | 'light' | 'system'>(() => {
    const stored = readStoredString(STORAGE_KEY_THEME);
    return stored && isValidTheme(stored) ? stored : DEFAULT_THEME;
  });
  // Track the OS color scheme preference (updated by matchMedia listener)
  const [systemPreference, setSystemPreference] = useState<'light' | 'dark'>(getSystemPreference);
  // resolvedTheme is always 'light' or 'dark' - derived synchronously from theme + OS preference
  const resolvedTheme: 'light' | 'dark' = theme === 'system' ? systemPreference : theme;
  const [lightUiThemeId, setLightUiThemeIdState] = useState<string>(() => {
    const stored = readStoredString(STORAGE_KEY_UI_THEME_LIGHT);
    return stored && isValidUiThemeId('light', stored) ? stored : DEFAULT_LIGHT_UI_THEME;
  });
  const [darkUiThemeId, setDarkUiThemeIdState] = useState<string>(() => {
    const stored = readStoredString(STORAGE_KEY_UI_THEME_DARK);
    return stored && isValidUiThemeId('dark', stored) ? stored : DEFAULT_DARK_UI_THEME;
  });
  const [customAccentRecord, setCustomAccentRecord] = useState<CustomAccentRecord>(() => {
    return parseCustomAccentRecord(readStoredString(STORAGE_KEY_COLOR));
  });
  const customAccent = customAccentRecord.color;
  const customAccentMutationSourceRef = useRef<CustomAccentMutationSource>('local');
  const setCustomAccent = useCallback((nextValue: SetStateAction<string>) => {
    customAccentMutationSourceRef.current = 'local';
    setCustomAccentRecord((prev) => {
      const candidate = typeof nextValue === 'function'
        ? (nextValue as (prevState: string) => string)(prev.color)
        : nextValue;
      const next = parseCustomAccentRecord(candidate);
      if (next.color === prev.color) return prev;
      return { color: next.color, version: prev.version + 1 };
    });
  }, []);
  const applyIncomingCustomAccent = useCallback((raw: unknown) => {
    const incoming = parseCustomAccentRecord(raw);
    setCustomAccentRecord((prev) => {
      if (!shouldApplyCustomAccentRecord(prev, incoming)) {
        return prev;
      }
      customAccentMutationSourceRef.current = 'incoming';
      return incoming;
    });
  }, []);
  const [accentMode, setAccentModeState] = useState<'theme' | 'custom'>(() => {
    const stored = readStoredString(STORAGE_KEY_ACCENT_MODE);
    if (stored === 'theme' || stored === 'custom') return stored;
    const raw = readStoredString(STORAGE_KEY_COLOR);
    if (!raw) return DEFAULT_ACCENT_MODE;
    if (isValidHslToken(raw.trim())) return 'custom';
    if (raw.trim().startsWith('{')) {
      try {
        const obj = JSON.parse(raw.trim()) as { color?: unknown };
        return typeof obj.color === 'string' && isValidHslToken(obj.color) ? 'custom' : DEFAULT_ACCENT_MODE;
      } catch {
        return DEFAULT_ACCENT_MODE;
      }
    }
    return DEFAULT_ACCENT_MODE;
  });
  const appearanceMutationSourceRef = useRef<AppearanceMutationSources>({
    theme: 'local',
    lightUiThemeId: 'local',
    darkUiThemeId: 'local',
    accentMode: 'local',
  });
  // Latest appearance kept in a ref so sequential keyed IPC updates (one multi-field
  // change -> multiple notifies) can compose without waiting for a React re-render.
  const appearanceStateRef = useRef({
    theme,
    lightUiThemeId,
    darkUiThemeId,
    accentMode,
    customAccent,
    customAccentVersion: customAccentRecord.version,
  });
  appearanceStateRef.current = {
    theme,
    lightUiThemeId,
    darkUiThemeId,
    accentMode,
    customAccent,
    customAccentVersion: customAccentRecord.version,
  };
  const setTheme = useCallback((nextValue: SetStateAction<'dark' | 'light' | 'system'>) => {
    setThemeState((prev) => {
      const next = typeof nextValue === 'function' ? nextValue(prev) : nextValue;
      if (prev === next) return prev;
      appearanceMutationSourceRef.current.theme = 'local';
      return next;
    });
  }, []);
  const applyIncomingTheme = useCallback((next: 'dark' | 'light' | 'system') => {
    if (appearanceStateRef.current.theme !== next) {
      appearanceStateRef.current = { ...appearanceStateRef.current, theme: next };
    }
    setThemeState((prev) => {
      if (prev === next) return prev;
      appearanceMutationSourceRef.current.theme = 'incoming';
      return next;
    });
  }, []);
  const setLightUiThemeId = useCallback((nextValue: SetStateAction<string>) => {
    setLightUiThemeIdState((prev) => {
      const next = typeof nextValue === 'function' ? nextValue(prev) : nextValue;
      if (prev === next) return prev;
      appearanceMutationSourceRef.current.lightUiThemeId = 'local';
      return next;
    });
  }, []);
  const applyIncomingLightUiThemeId = useCallback((next: string) => {
    if (appearanceStateRef.current.lightUiThemeId !== next) {
      appearanceStateRef.current = { ...appearanceStateRef.current, lightUiThemeId: next };
    }
    setLightUiThemeIdState((prev) => {
      if (prev === next) return prev;
      appearanceMutationSourceRef.current.lightUiThemeId = 'incoming';
      return next;
    });
  }, []);
  const setDarkUiThemeId = useCallback((nextValue: SetStateAction<string>) => {
    setDarkUiThemeIdState((prev) => {
      const next = typeof nextValue === 'function' ? nextValue(prev) : nextValue;
      if (prev === next) return prev;
      appearanceMutationSourceRef.current.darkUiThemeId = 'local';
      return next;
    });
  }, []);
  const applyIncomingDarkUiThemeId = useCallback((next: string) => {
    if (appearanceStateRef.current.darkUiThemeId !== next) {
      appearanceStateRef.current = { ...appearanceStateRef.current, darkUiThemeId: next };
    }
    setDarkUiThemeIdState((prev) => {
      if (prev === next) return prev;
      appearanceMutationSourceRef.current.darkUiThemeId = 'incoming';
      return next;
    });
  }, []);
  const setAccentMode = useCallback((nextValue: SetStateAction<'theme' | 'custom'>) => {
    setAccentModeState((prev) => {
      const next = typeof nextValue === 'function' ? nextValue(prev) : nextValue;
      if (prev === next) return prev;
      appearanceMutationSourceRef.current.accentMode = 'local';
      return next;
    });
  }, []);
  const applyIncomingAccentMode = useCallback((next: 'theme' | 'custom') => {
    if (appearanceStateRef.current.accentMode !== next) {
      appearanceStateRef.current = { ...appearanceStateRef.current, accentMode: next };
    }
    setAccentModeState((prev) => {
      if (prev === next) return prev;
      appearanceMutationSourceRef.current.accentMode = 'incoming';
      return next;
    });
  }, []);
  const [uiFontFamilyId, setUiFontFamilyIdState] = useState<string>(() => {
    const stored = readStoredString(STORAGE_KEY_UI_FONT_FAMILY);
    return stored && isValidUiFontId(stored) ? stored : DEFAULT_UI_FONT_ID;
  });
  const uiFontFamilyMutationSourceRef = useRef<SettingMutationSource>('local');
  const setUiFontFamilyId = useCallback((nextValue: SetStateAction<string>) => {
    setUiFontFamilyIdState((prev) => {
      const next = typeof nextValue === 'function' ? nextValue(prev) : nextValue;
      if (prev === next) return prev;
      uiFontFamilyMutationSourceRef.current = 'local';
      return next;
    });
  }, []);
  const applyIncomingUiFontFamilyId = useCallback((next: string) => {
    setUiFontFamilyIdState((prev) => {
      if (prev === next) return prev;
      uiFontFamilyMutationSourceRef.current = 'incoming';
      return next;
    });
  }, []);
  const [syncConfig, setSyncConfig] = useState<SyncConfig | null>(() => localStorageAdapter.read<SyncConfig>(STORAGE_KEY_SYNC));
  const [terminalThemeId, setTerminalThemeIdState] = useState<string>(() => localStorageAdapter.readString(STORAGE_KEY_TERM_THEME) || DEFAULT_TERMINAL_THEME);
  const terminalThemeMutationSourceRef = useRef<SettingMutationSource>('local');
  const setTerminalThemeId = useCallback((nextValue: SetStateAction<string>) => {
    setTerminalThemeIdState((prev) => {
      const next = typeof nextValue === 'function' ? nextValue(prev) : nextValue;
      if (prev === next) return prev;
      terminalThemeMutationSourceRef.current = 'local';
      return next;
    });
  }, []);
  const applyIncomingTerminalThemeId = useCallback((next: string) => {
    setTerminalThemeIdState((prev) => {
      if (prev === next) return prev;
      terminalThemeMutationSourceRef.current = 'incoming';
      return next;
    });
  }, []);
  const [followAppTerminalTheme, setFollowAppTerminalThemeState] = useState<boolean>(() => {
    const stored = localStorageAdapter.readString(STORAGE_KEY_TERM_FOLLOW_APP_THEME);
    if (stored !== null) return stored === 'true';
    // First time seeing this key. For genuinely fresh installs (no existing
    // terminal theme in storage) default ON so the terminal matches the app
    // theme out of the box. For upgrades from an older version (existing
    // terminal theme present) default OFF to avoid silently overriding the
    // user's manual choice.
    const isUpgrade = !!localStorageAdapter.readString(STORAGE_KEY_TERM_THEME);
    return !isUpgrade;
  });
  const followAppTerminalThemeMutationSourceRef = useRef<SettingMutationSource>('local');
  const setFollowAppTerminalTheme = useCallback((nextValue: SetStateAction<boolean>) => {
    setFollowAppTerminalThemeState((prev) => {
      const next = typeof nextValue === 'function' ? nextValue(prev) : nextValue;
      if (prev === next) return prev;
      followAppTerminalThemeMutationSourceRef.current = 'local';
      return next;
    });
  }, []);
  const applyIncomingFollowAppTerminalTheme = useCallback((next: boolean) => {
    setFollowAppTerminalThemeState((prev) => {
      if (prev === next) return prev;
      followAppTerminalThemeMutationSourceRef.current = 'incoming';
      return next;
    });
  }, []);
  const [terminalThemeDarkId, setTerminalThemeDarkIdState] = useState<string>(
    () => localStorageAdapter.readString(STORAGE_KEY_TERM_THEME_DARK) || TERMINAL_THEME_AUTO,
  );
  const terminalThemeDarkMutationSourceRef = useRef<SettingMutationSource>('local');
  const setTerminalThemeDarkId = useCallback((nextValue: SetStateAction<string>) => {
    setTerminalThemeDarkIdState((prev) => {
      const next = typeof nextValue === 'function' ? nextValue(prev) : nextValue;
      if (prev === next) return prev;
      terminalThemeDarkMutationSourceRef.current = 'local';
      return next;
    });
  }, []);
  const applyIncomingTerminalThemeDarkId = useCallback((next: string) => {
    setTerminalThemeDarkIdState((prev) => {
      if (prev === next) return prev;
      terminalThemeDarkMutationSourceRef.current = 'incoming';
      return next;
    });
  }, []);
  const [terminalThemeLightId, setTerminalThemeLightIdState] = useState<string>(
    () => localStorageAdapter.readString(STORAGE_KEY_TERM_THEME_LIGHT) || TERMINAL_THEME_AUTO,
  );
  const terminalThemeLightMutationSourceRef = useRef<SettingMutationSource>('local');
  const setTerminalThemeLightId = useCallback((nextValue: SetStateAction<string>) => {
    setTerminalThemeLightIdState((prev) => {
      const next = typeof nextValue === 'function' ? nextValue(prev) : nextValue;
      if (prev === next) return prev;
      terminalThemeLightMutationSourceRef.current = 'local';
      return next;
    });
  }, []);
  const applyIncomingTerminalThemeLightId = useCallback((next: string) => {
    setTerminalThemeLightIdState((prev) => {
      if (prev === next) return prev;
      terminalThemeLightMutationSourceRef.current = 'incoming';
      return next;
    });
  }, []);
  const [terminalFontFamilyId, setTerminalFontFamilyIdState] = useState<string>(() => {
    const stored = localStorageAdapter.readString(STORAGE_KEY_TERM_FONT_FAMILY);
    return migrateIncomingTerminalFontId(stored) ?? TERMINAL_FONT_AUTO;
  });
  const terminalFontFamilyMutationSourceRef = useRef<SettingMutationSource>('local');
  const setTerminalFontFamilyId = useCallback((nextValue: SetStateAction<string>) => {
    setTerminalFontFamilyIdState((prev) => {
      const next = typeof nextValue === 'function' ? nextValue(prev) : nextValue;
      if (prev === next) return prev;
      terminalFontFamilyMutationSourceRef.current = 'local';
      return next;
    });
  }, []);
  const applyIncomingTerminalFontFamilyId = useCallback((next: string) => {
    setTerminalFontFamilyIdState((prev) => {
      if (prev === next) return prev;
      terminalFontFamilyMutationSourceRef.current = 'incoming';
      return next;
    });
  }, []);
  const [terminalFontSizeRecord, setTerminalFontSizeRecord] = useState<TerminalFontSizeRecord>(() => {
    const stored = readStoredString(STORAGE_KEY_TERM_FONT_SIZE);
    if (stored === null) {
      return { fontSize: DEFAULT_FONT_SIZE, version: 0, origin: 'legacy' };
    }
    return parseTerminalFontSizeRecord(stored);
  });
  const terminalFontSize = terminalFontSizeRecord.fontSize;
  const terminalFontSizeRecordRef = useRef(terminalFontSizeRecord);
  const terminalFontSizeMutationSourceRef = useRef<TerminalFontSizeMutationSource>('local');
  const terminalFontSizeLocalOriginRef = useRef(createTerminalFontSizeSyncOrigin());
  const setTerminalFontSize = useCallback((nextValue: SetStateAction<number>) => {
    terminalFontSizeMutationSourceRef.current = 'local';
    const persistedRaw = localStorageAdapter.readString(STORAGE_KEY_TERM_FONT_SIZE);
    const current = terminalFontSizeRecordRef.current;
    const candidate = typeof nextValue === 'function'
      ? (nextValue as (prevState: number) => number)(current.fontSize)
      : nextValue;
    const next = createLocalTerminalFontSizeRecord(
      current,
      persistedRaw,
      candidate,
      terminalFontSizeLocalOriginRef.current,
    );
    if (next === current) return;
    terminalFontSizeRecordRef.current = next;
    setTerminalFontSizeRecord(next);
  }, []);
  const applyIncomingTerminalFontSize = useCallback((raw: unknown) => {
    const resolution = resolveIncomingTerminalFontSize(
      terminalFontSizeRecordRef.current,
      raw,
      localStorageAdapter.readString(STORAGE_KEY_TERM_FONT_SIZE),
    );
    if (resolution.repairSerializedRecord !== null) {
      localStorageAdapter.writeString(
        STORAGE_KEY_TERM_FONT_SIZE,
        resolution.repairSerializedRecord,
      );
    }
    if (!resolution.shouldUpdate) return;
    terminalFontSizeMutationSourceRef.current = 'incoming';
    terminalFontSizeRecordRef.current = resolution.record;
    setTerminalFontSizeRecord(resolution.record);
  }, []);
  const [uiLanguage, setUiLanguageState] = useState<UILanguage>(() => {
    const stored = readStoredString(STORAGE_KEY_UI_LANGUAGE);
    return resolveDefaultUiLocale(stored);
  });
  const uiLanguageMutationSourceRef = useRef<SettingMutationSource>('local');
  const setUiLanguage = useCallback((nextValue: SetStateAction<UILanguage>) => {
    setUiLanguageState((prev) => {
      const next = typeof nextValue === 'function' ? nextValue(prev) : nextValue;
      if (prev === next) return prev;
      uiLanguageMutationSourceRef.current = 'local';
      return next;
    });
  }, []);
  const applyIncomingUiLanguage = useCallback((next: UILanguage) => {
    setUiLanguageState((prev) => {
      if (prev === next) return prev;
      uiLanguageMutationSourceRef.current = 'incoming';
      return next;
    });
  }, []);
  const [appLockSettings, setAppLockSettingsState] = useState<AppLockSettings>({
    enabled: false,
    timeoutMinutes: 15,
    systemUnlockEnabled: false,
    systemUnlockAutoPromptEnabled: false,
    passwordVerifier: null,
  });
  const [terminalSettings, setTerminalSettingsState] = useState<TerminalSettings>(() => {
    // One-time reset of the pre-flip materialized autoCloseOnExit: true before
    // it is ingested; afterwards stored values are the user's own and win.
    migrateMaterializedAutoCloseOnExitDefault();
    migrateMaterializedShiftEnterNewlineDefault();
    const stored = localStorageAdapter.read<TerminalSettings>(STORAGE_KEY_TERM_SETTINGS);
    return normalizeTerminalSettings(stored);
  });
  const [hotkeyScheme, setHotkeyScheme] = useState<HotkeyScheme>(() => {
    const stored = localStorageAdapter.readString(STORAGE_KEY_HOTKEY_SCHEME);
    // Validate stored value is a valid HotkeyScheme
    if (stored === 'disabled' || stored === 'mac' || stored === 'pc') {
      return stored;
    }
    return DEFAULT_HOTKEY_SCHEME;
  });
  const [customKeyBindings, setCustomKeyBindingsState] = useState<CustomKeyBindings>(() =>
    initialCustomKeyBindingsRecord?.bindings || {}
  );
  const [isHotkeyRecording, setIsHotkeyRecordingState] = useState(false);
  const [customCSS, setCustomCSSState] = useState<string>(() =>
    localStorageAdapter.readString(STORAGE_KEY_CUSTOM_CSS) || ''
  );
  const customCssMutationSourceRef = useRef<SettingMutationSource>('local');
  const setCustomCSS = useCallback((nextValue: SetStateAction<string>) => {
    setCustomCSSState((prev) => {
      const next = typeof nextValue === 'function' ? nextValue(prev) : nextValue;
      if (prev === next) return prev;
      customCssMutationSourceRef.current = 'local';
      return next;
    });
  }, []);
  const applyIncomingCustomCSS = useCallback((next: string) => {
    setCustomCSSState((prev) => {
      if (prev === next) return prev;
      customCssMutationSourceRef.current = 'incoming';
      return next;
    });
  }, []);
  const [uiElementSizing, setUiElementSizingState] = useState<UIElementSizingSettings>(() =>
    normalizeUIElementSizingSettings(localStorageAdapter.read(STORAGE_KEY_UI_ELEMENT_SIZING))
  );
  const uiElementSizingMutationSourceRef = useRef<SettingMutationSource>('local');
  const setUiElementSizing = useCallback((nextValue: SetStateAction<UIElementSizingSettings>) => {
    setUiElementSizingState((prev) => {
      const candidate = typeof nextValue === 'function' ? nextValue(prev) : nextValue;
      const next = normalizeUIElementSizingSettings(candidate);
      if (areUIElementSizingSettingsEqual(prev, next)) return prev;
      uiElementSizingMutationSourceRef.current = 'local';
      return next;
    });
  }, []);
  const applyIncomingUiElementSizing = useCallback((nextRaw: unknown) => {
    const next = normalizeUIElementSizingSettings(nextRaw);
    setUiElementSizingState((prev) => {
      if (areUIElementSizingSettingsEqual(prev, next)) return prev;
      uiElementSizingMutationSourceRef.current = 'incoming';
      return next;
    });
  }, []);
  const [sftpDoubleClickBehavior, setSftpDoubleClickBehavior] = useState<'open' | 'transfer'>(() => {
    const stored = readStoredString(STORAGE_KEY_SFTP_DOUBLE_CLICK_BEHAVIOR);
    return (stored === 'open' || stored === 'transfer') ? stored : DEFAULT_SFTP_DOUBLE_CLICK_BEHAVIOR;
  });
  const [sftpAutoSync, setSftpAutoSync] = useState<boolean>(() => {
    const stored = readStoredString(STORAGE_KEY_SFTP_AUTO_SYNC);
    return stored === 'true' ? true : DEFAULT_SFTP_AUTO_SYNC;
  });
  const [sftpShowHiddenFiles, setSftpShowHiddenFiles] = useState<boolean>(() => {
    const stored = readStoredString(STORAGE_KEY_SFTP_SHOW_HIDDEN_FILES);
    return stored === 'true' ? true : DEFAULT_SFTP_SHOW_HIDDEN_FILES;
  });
  const [sftpUseCompressedUpload, setSftpUseCompressedUpload] = useState<boolean>(() => {
    const stored = readStoredString(STORAGE_KEY_SFTP_USE_COMPRESSED_UPLOAD);
    // 兼容旧的设置值
    if (stored === 'true' || stored === 'enabled' || stored === 'ask') return true;
    if (stored === 'false' || stored === 'disabled') return false;
    return DEFAULT_SFTP_USE_COMPRESSED_UPLOAD;
  });
  const [sftpAutoOpenSidebar, setSftpAutoOpenSidebar] = useState<boolean>(() => {
    const stored = readStoredString(STORAGE_KEY_SFTP_AUTO_OPEN_SIDEBAR);
    return stored === 'true' ? true : DEFAULT_SFTP_AUTO_OPEN_SIDEBAR;
  });
  const [sftpFollowTerminalCwd, setSftpFollowTerminalCwd] = useState<boolean>(() => {
    const stored = readStoredString(STORAGE_KEY_SFTP_FOLLOW_TERMINAL_CWD);
    return stored === 'true' ? true : DEFAULT_SFTP_FOLLOW_TERMINAL_CWD;
  });
  const [sftpDefaultViewMode, setSftpDefaultViewMode] = useState<'list' | 'tree'>(() => {
    const stored = readStoredString(STORAGE_KEY_SFTP_DEFAULT_VIEW_MODE);
    return (stored === 'list' || stored === 'tree') ? stored : DEFAULT_SFTP_DEFAULT_VIEW_MODE;
  });
  const [showRecentHosts, setShowRecentHostsState] = useState<boolean>(() => {
    const stored = localStorageAdapter.readBoolean(STORAGE_KEY_SHOW_RECENT_HOSTS);
    return stored ?? DEFAULT_SHOW_RECENT_HOSTS;
  });
  const [hostClickBehavior, setHostClickBehaviorState] = useState<HostClickBehavior>(() => {
    const stored = readStoredString(STORAGE_KEY_HOST_CLICK_BEHAVIOR);
    return isHostClickBehavior(stored) ? stored : DEFAULT_HOST_CLICK_BEHAVIOR;
  });
  const [showOnlyUngroupedHostsInRoot, setShowOnlyUngroupedHostsInRootState] = useState<boolean>(() => {
    const stored = localStorageAdapter.readBoolean(STORAGE_KEY_SHOW_ONLY_UNGROUPED_HOSTS_IN_ROOT);
    return stored ?? DEFAULT_SHOW_ONLY_UNGROUPED_HOSTS_IN_ROOT;
  });
  const [showSftpTab, setShowSftpTabState] = useState<boolean>(() => {
    const stored = localStorageAdapter.readBoolean(STORAGE_KEY_SHOW_SFTP_TAB);
    return stored ?? DEFAULT_SHOW_SFTP_TAB;
  });
  const [showHostTreeSidebar, setShowHostTreeSidebarState] = useState<boolean>(() => {
    const stored = localStorageAdapter.readBoolean(STORAGE_KEY_SHOW_HOST_TREE_SIDEBAR);
    return stored ?? DEFAULT_SHOW_HOST_TREE_SIDEBAR;
  });
  const [removeTopTabsDragArea, setRemoveTopTabsDragAreaState] = useState<boolean>(() => {
    const stored = localStorageAdapter.readBoolean(STORAGE_KEY_REMOVE_TOP_TABS_DRAG_AREA);
    return stored ?? DEFAULT_REMOVE_TOP_TABS_DRAG_AREA;
  });
  const [terminalSidePanelAutoOpen, setTerminalSidePanelAutoOpenState] = useState<boolean>(() => {
    const stored = localStorageAdapter.readBoolean(STORAGE_KEY_TERMINAL_SIDE_PANEL_AUTO_OPEN);
    return stored ?? DEFAULT_TERMINAL_SIDE_PANEL_AUTO_OPEN_ENABLED;
  });
  const [terminalSidePanelAutoOpenTab, setTerminalSidePanelAutoOpenTabState] = useState<TerminalSidePanelAutoOpenTab>(() => {
    const stored = readStoredString(STORAGE_KEY_TERMINAL_SIDE_PANEL_AUTO_OPEN_TAB);
    return isTerminalSidePanelAutoOpenTab(stored) ? stored : DEFAULT_TERMINAL_SIDE_PANEL_AUTO_OPEN_TAB;
  });
  const [localShellSidePanelAutoOpen, setLocalShellSidePanelAutoOpenState] = useState<boolean>(() => {
    const stored = localStorageAdapter.readBoolean(STORAGE_KEY_LOCAL_SHELL_SIDE_PANEL_AUTO_OPEN);
    return stored ?? false;
  });
  const [localShellSidePanelAutoOpenTab, setLocalShellSidePanelAutoOpenTabState] = useState<TerminalSidePanelAutoOpenTab>(() => {
    const stored = readStoredString(STORAGE_KEY_LOCAL_SHELL_SIDE_PANEL_AUTO_OPEN_TAB);
    return isTerminalSidePanelAutoOpenTab(stored) ? stored : 'scripts';
  });
  const [shellOnlyTabNumberShortcuts, setShellOnlyTabNumberShortcutsState] = useState<boolean>(() => {
    const stored = localStorageAdapter.readBoolean(STORAGE_KEY_SHELL_ONLY_TAB_NUMBER_SHORTCUTS);
    return stored ?? DEFAULT_SHELL_ONLY_TAB_NUMBER_SHORTCUTS;
  });
  const [showTabNumberBadges, setShowTabNumberBadgesState] = useState<boolean>(() => {
    const stored = localStorageAdapter.readBoolean(STORAGE_KEY_SHOW_TAB_NUMBER_BADGES);
    return stored ?? DEFAULT_SHOW_TAB_NUMBER_BADGES;
  });
  const [disableTerminalFontZoom, setDisableTerminalFontZoomState] = useState<boolean>(() => {
    const stored = localStorageAdapter.readBoolean(STORAGE_KEY_DISABLE_TERMINAL_FONT_ZOOM);
    return stored ?? DEFAULT_DISABLE_TERMINAL_FONT_ZOOM;
  });
  const [restorePreviousSession, setRestorePreviousSessionState] = useState<boolean>(() => {
    const stored = localStorageAdapter.readBoolean(STORAGE_KEY_RESTORE_PREVIOUS_SESSION);
    return resolveRestorePreviousSessionSetting(stored);
  });
  const [restoreTerminalCwd, setRestoreTerminalCwdState] = useState<boolean>(() => {
    const stored = localStorageAdapter.readBoolean(STORAGE_KEY_RESTORE_TERMINAL_CWD);
    return resolveRestoreTerminalCwdSetting(stored);
  });
  const [startupLanding, setStartupLandingState] = useState<StartupLanding>(() => {
    return resolveStartupLandingSetting(readStoredString(STORAGE_KEY_STARTUP_LANDING));
  });
  const [sftpTransferConcurrency, setSftpTransferConcurrencyState] = useState<number>(() => {
    return resolveSftpTransferConcurrency(() =>
      localStorageAdapter.readNumber(STORAGE_KEY_SFTP_TRANSFER_CONCURRENCY),
    );
  });
  // Folder transfer concurrency is renderer-only (runSftpTransferWorkers).
  // Do not push it into main-process host admission - that made multi-select
  // top-level files queue against each other and against folder children.
  const [sftpSkipUnchanged, setSftpSkipUnchanged] = useState<boolean>(() =>
    resolveSftpSkipUnchangedEnabled(() => localStorageAdapter.readBoolean(STORAGE_KEY_SFTP_SKIP_UNCHANGED)),
  );

  const [sshTransportIdleTtlMs, setSshTransportIdleTtlMsState] = useState<number>(() => {
    // Prefer the new SSH transport key; if absent (upgrade), migrate the legacy
    // transfer-pool keep-alive value so users do not silently fall back to 5m.
    return resolveSshTransportIdleTtlMs(() => {
      const next = localStorageAdapter.readNumber(STORAGE_KEY_SSH_TRANSPORT_IDLE_TTL_MS);
      if (next != null) return next;
      const legacy = localStorageAdapter.readNumber(STORAGE_KEY_SFTP_TRANSFER_POOL_IDLE_TTL_MS);
      if (legacy != null) {
        try {
          localStorageAdapter.writeString(STORAGE_KEY_SSH_TRANSPORT_IDLE_TTL_MS, String(legacy));
        } catch {
          // ignore migration write failures
        }
      }
      return legacy;
    });
  });

  // Editor Settings
  const [editorWordWrap, setEditorWordWrapState] = useState<boolean>(() => {
    const stored = readStoredString(STORAGE_KEY_EDITOR_WORD_WRAP);
    return stored === 'true' ? true : DEFAULT_EDITOR_WORD_WRAP;
  });

  // Session Logs Settings
  const [sessionLogsEnabled, setSessionLogsEnabled] = useState<boolean>(() => {
    const stored = readStoredString(STORAGE_KEY_SESSION_LOGS_ENABLED);
    return stored === 'true' ? true : DEFAULT_SESSION_LOGS_ENABLED;
  });
  const [sessionLogsDir, setSessionLogsDir] = useState<string>(() => {
    return readStoredString(STORAGE_KEY_SESSION_LOGS_DIR) || '';
  });
  const [sessionLogsFormat, setSessionLogsFormat] = useState<SessionLogFormat>(() => {
    const stored = readStoredString(STORAGE_KEY_SESSION_LOGS_FORMAT);
    if (stored === 'txt' || stored === 'raw' || stored === 'html') return stored;
    return DEFAULT_SESSION_LOGS_FORMAT;
  });
  const [sessionLogsTimestampsEnabled, setSessionLogsTimestampsEnabled] = useState<boolean>(() => {
    const stored = readStoredString(STORAGE_KEY_SESSION_LOGS_TIMESTAMPS_ENABLED);
    return stored === 'true' ? true : DEFAULT_SESSION_LOGS_TIMESTAMPS_ENABLED;
  });
  // Remote Desktop Session Recordings Settings (device-local)
  const [remoteDesktopAutoRecord, setRemoteDesktopAutoRecordState] = useState<boolean>(() => {
    const stored = readStoredString(STORAGE_KEY_REMOTE_DESKTOP_AUTO_RECORD);
    if (stored === null) return DEFAULT_REMOTE_DESKTOP_AUTO_RECORD;
    return stored === 'true';
  });
  const [remoteDesktopRecordingFps, setRemoteDesktopRecordingFpsState] = useState<RemoteDesktopRecordingFps>(() => {
    const stored = readStoredString(STORAGE_KEY_REMOTE_DESKTOP_RECORDING_FPS);
    return stored === null
      ? DEFAULT_REMOTE_DESKTOP_RECORDING_FPS
      : normalizeRemoteDesktopRecordingFps(stored);
  });
  const [remoteDesktopRecordingIncludeAudio, setRemoteDesktopRecordingIncludeAudioState] = useState<boolean>(() => {
    const stored = readStoredString(STORAGE_KEY_REMOTE_DESKTOP_RECORDING_INCLUDE_AUDIO);
    if (stored === null) return DEFAULT_REMOTE_DESKTOP_RECORDING_INCLUDE_AUDIO;
    return stored === 'true';
  });
  const [remoteDesktopRecordingMaxMb, setRemoteDesktopRecordingMaxMbState] = useState<number>(() => {
    const stored = readStoredString(STORAGE_KEY_REMOTE_DESKTOP_RECORDING_MAX_MB);
    return stored === null
      ? DEFAULT_REMOTE_DESKTOP_RECORDING_MAX_MB
      : normalizeRemoteDesktopRecordingMaxMb(stored);
  });
  const [remoteDesktopRecordingRetentionDays, setRemoteDesktopRecordingRetentionDaysState] = useState<number>(() => {
    const stored = readStoredString(STORAGE_KEY_REMOTE_DESKTOP_RECORDING_RETENTION_DAYS);
    return stored === null
      ? DEFAULT_REMOTE_DESKTOP_RECORDING_RETENTION_DAYS
      : normalizeRemoteDesktopRecordingRetentionDays(stored);
  });
  const [sshDebugLogsEnabled, setSshDebugLogsEnabled] = useState<boolean>(() => {
    const stored = readStoredString(STORAGE_KEY_SSH_DEBUG_LOGS_ENABLED);
    return stored === 'true' ? true : DEFAULT_SSH_DEBUG_LOGS_ENABLED;
  });
  const [sshDeepLinkEnabled, setSshDeepLinkEnabledState] = useState<boolean>(() => {
    const stored = localStorageAdapter.readBoolean(STORAGE_KEY_SSH_DEEP_LINK_ENABLED);
    return stored ?? DEFAULT_SSH_DEEP_LINK_ENABLED;
  });
  const [jmsDeepLinkEnabled, setJmsDeepLinkEnabledState] = useState<boolean>(() => {
    const stored = localStorageAdapter.readBoolean(STORAGE_KEY_JMS_DEEP_LINK_ENABLED);
    return stored ?? DEFAULT_JMS_DEEP_LINK_ENABLED;
  });
  const [jumpServerRdpLaunchMode, setJumpServerRdpLaunchModeState] = useState<JumpServerRdpLaunchMode>(() => {
    const stored = readStoredString(STORAGE_KEY_JUMPSERVER_RDP_LAUNCH_MODE);
    return isJumpServerRdpLaunchMode(stored) ? stored : DEFAULT_JUMPSERVER_RDP_LAUNCH_MODE;
  });
  const [explorerContextMenuEnabled, setExplorerContextMenuEnabledState] = useState<boolean>(() => {
    const stored = localStorageAdapter.readBoolean(STORAGE_KEY_EXPLORER_CONTEXT_MENU_ENABLED);
    return stored ?? DEFAULT_EXPLORER_CONTEXT_MENU_ENABLED;
  });
  const [explorerContextMenuSupported, setExplorerContextMenuSupported] = useState<boolean>(() => {
    if (typeof navigator === 'undefined') return false;
    return /Win/i.test(navigator.platform) || /Windows/i.test(navigator.userAgent);
  });

  // Global Toggle Window Settings (Quake Mode)
  const [toggleWindowHotkey, setToggleWindowHotkey] = useState<string>(() => {
    const stored = readStoredString(STORAGE_KEY_TOGGLE_WINDOW_HOTKEY);
    if (stored !== null) return stored;
    // Default: Ctrl+` (Control+backtick) - similar to VS Code terminal toggle
    const isMac = typeof navigator !== 'undefined' && /Mac/i.test(navigator.platform);
    return isMac ? '⌃ + `' : 'Ctrl + `';
  });
  const [closeToTray, setCloseToTray] = useState<boolean>(() => {
    const stored = readStoredString(STORAGE_KEY_CLOSE_TO_TRAY);
    // Default to true (enabled)
    if (stored === null) return true;
    return stored === 'true';
  });
  // Preserve the old tray visibility for existing users until they set this
  // independently. Fresh installs still default to showing the icon.
  const [showTrayIcon, setShowTrayIcon] = useState<boolean>(() => {
    const stored = readStoredString(STORAGE_KEY_SHOW_TRAY_ICON);
    if (stored === null) return closeToTray;
    return stored === 'true';
  });
  // Optimistic cache for first paint; useSystemSettingsEffects hydrates this
  // from app.getLoginItemSettings() (the real source of truth) on mount.
  const [autoLaunchEnabled, setAutoLaunchEnabled] = useState<boolean>(() => {
    const stored = readStoredString(STORAGE_KEY_AUTO_LAUNCH_ENABLED);
    return stored === 'true';
  });
  const [autoLaunchSupported, setAutoLaunchSupported] = useState<boolean>(true);
  const [httpNetworkProxy, setHttpNetworkProxyState] = useState<HttpNetworkProxySettings>(() => {
    const stored = localStorageAdapter.read<unknown>(STORAGE_KEY_HTTP_NETWORK_PROXY);
    return normalizeHttpNetworkProxySettings(stored ?? DEFAULT_HTTP_NETWORK_PROXY);
  });
  const [globalDefaultProxyProfileId, setGlobalDefaultProxyProfileIdState] = useState<string | undefined>(() => {
    const next = normalizeGlobalDefaultProxyProfileId(
      localStorageAdapter.readString(STORAGE_KEY_GLOBAL_DEFAULT_PROXY_PROFILE),
    );
    publishActiveGlobalDefaultProxyProfileId(next);
    return next;
  });
  const setHttpNetworkProxy = useCallback((nextValue: SetStateAction<HttpNetworkProxySettings>) => {
    setHttpNetworkProxyState((prev) => {
      const candidate = typeof nextValue === 'function'
        ? (nextValue as (prevState: HttpNetworkProxySettings) => HttpNetworkProxySettings)(prev)
        : nextValue;
      // Preserve the previous object when values are unchanged so cross-window
      // settings:changed IPC does not rebroadcast forever via useSystemSettingsEffects.
      const next = normalizeHttpNetworkProxySettings(candidate);
      return areHttpNetworkProxySettingsEqual(prev, next) ? prev : next;
    });
  }, []);
  const [autoUpdateEnabled, setAutoUpdateEnabled] = useState<boolean>(() => {
    const stored = readStoredString(STORAGE_KEY_AUTO_UPDATE_ENABLED);
    if (stored === null) return true; // Default to enabled
    return stored === 'true';
  });
  const [hotkeyRegistrationError, setHotkeyRegistrationError] = useState<string | null>(null);
  const [globalHotkeyEnabled, setGlobalHotkeyEnabled] = useState<boolean>(() => {
    const stored = readStoredString(STORAGE_KEY_GLOBAL_HOTKEY_ENABLED);
    if (stored === null) return true; // Default to enabled
    return stored === 'true';
  });
  const [windowOpacityRecord, setWindowOpacityRecord] = useState<WindowOpacityRecord>(() => {
    const stored = readStoredString(STORAGE_KEY_WINDOW_OPACITY);
    if (stored === null) return { opacity: DEFAULT_WINDOW_OPACITY, version: 0 };
    return parseWindowOpacityRecord(stored);
  });
  const windowOpacity = windowOpacityRecord.opacity;
  const windowOpacityMutationSourceRef = useRef<WindowOpacityMutationSource>('local');
  const setWindowOpacity = useCallback((nextValue: SetStateAction<number>) => {
    windowOpacityMutationSourceRef.current = 'local';
    setWindowOpacityRecord((prev) => {
      const candidate = typeof nextValue === 'function'
        ? (nextValue as (prevState: number) => number)(prev.opacity)
        : nextValue;
      return updateWindowOpacityRecord(prev, candidate);
    });
  }, []);
  const applyIncomingWindowOpacity = useCallback((raw: unknown) => {
    const incoming = parseWindowOpacityRecord(raw);
    // Version gate so stale IPC/storage echoes cannot clobber a newer local
    // drag revision (see #2018).
    setWindowOpacityRecord((prev) => {
      if (!shouldApplyWindowOpacityRecord(prev, incoming)) {
        return prev;
      }
      windowOpacityMutationSourceRef.current = 'incoming';
      return incoming;
    });
  }, []);
  const toggleWindowOpacity = useCallback(() => {
    windowOpacityMutationSourceRef.current = 'local';
    setWindowOpacityRecord(toggleWindowOpacityRecord);
  }, []);
  const [windowBackgroundBlur, setWindowBackgroundBlur] = useState<boolean>(() => {
    return readStoredString(STORAGE_KEY_WINDOW_BACKGROUND_BLUR) === 'true';
  });
  const [appIconVariant, setAppIconVariantState] = useState<AppIconVariant>(() => {
    const stored = readStoredString(STORAGE_KEY_APP_ICON_VARIANT);
    return resolveAppIconVariant(stored ?? DEFAULT_APP_ICON_VARIANT);
  });
  const setAppIconVariant = useCallback((nextValue: SetStateAction<AppIconVariant>) => {
    setAppIconVariantState((prev) => {
      const candidate = typeof nextValue === 'function'
        ? (nextValue as (prevState: AppIconVariant) => AppIconVariant)(prev)
        : nextValue;
      return resolveAppIconVariant(candidate);
    });
  }, []);
  const incomingTerminalSettingsSignatureRef = useRef<string | null>(null);
  const localTerminalSettingsVersionRef = useRef(0);
  const broadcastedLocalTerminalSettingsVersionRef = useRef(0);
  const customKeyBindingsVersionRef = useRef(initialCustomKeyBindingsRecord?.version || 0);
  const customKeyBindingsOriginRef = useRef(initialCustomKeyBindingsRecord?.origin || 'legacy');
  const customKeyBindingsLocalOriginRef = useRef(createCustomKeyBindingsSyncOrigin());
  const customKeyBindingsMutationSourceRef = useRef<'local' | 'incoming'>('local');
  const sshDeepLinkMutationSourceRef = useRef<'local' | 'incoming'>('local');
  const sshDeepLinkEnabledRef = useRef(sshDeepLinkEnabled);
  const sshDeepLinkSetRequestIdRef = useRef(0);
  const jmsDeepLinkMutationSourceRef = useRef<'local' | 'incoming'>('local');
  const jmsDeepLinkEnabledRef = useRef(jmsDeepLinkEnabled);
  const jmsDeepLinkSetRequestIdRef = useRef(0);
  const explorerContextMenuMutationSourceRef = useRef<'local' | 'incoming'>('local');
  const explorerContextMenuEnabledRef = useRef(explorerContextMenuEnabled);
  const explorerContextMenuSetRequestIdRef = useRef(0);

  // Fix 1: Mount guard - skip redundant IPC broadcasts & localStorage writes on initial mount.
  // Set to true by the LAST useEffect declaration; all persist effects see false on first render.
  const persistMountedRef = useRef(false);
  const appearanceTransitionModeRef = useRef<ThemeTransitionMode>('view');
  const previousAppearanceRenderRef = useRef<AppearanceRenderSnapshot | null>(null);
  const previousUiFontFamilyIdRef = useRef<string | null>(null);

  const setTerminalSettings = useCallback((nextValue: SetStateAction<TerminalSettings>) => {
    setTerminalSettingsState((prev) => {
      const candidate = typeof nextValue === 'function'
        ? (nextValue as (prevState: TerminalSettings) => TerminalSettings)(prev)
        : nextValue;
      const next = normalizeTerminalSettings(candidate);
      if (areTerminalSettingsEqual(prev, next)) {
        return prev;
      }
      localTerminalSettingsVersionRef.current += 1;
      return next;
    });
  }, []);

  const mergeIncomingTerminalSettings = useCallback((incoming: Partial<TerminalSettings>) => {
    setTerminalSettingsState((prev) => {
      const merged: Partial<TerminalSettings> = { ...prev, ...incoming };
      if (
        !Object.prototype.hasOwnProperty.call(incoming, 'middleClickBehavior') &&
        Object.prototype.hasOwnProperty.call(incoming, 'middleClickPaste')
      ) {
        delete merged.middleClickBehavior;
      }
      const next = normalizeTerminalSettings(merged);
      if (areTerminalSettingsEqual(prev, next)) {
        return prev;
      }
      // Mark the exact incoming snapshot so only this state is skipped for IPC rebroadcast.
      incomingTerminalSettingsSignatureRef.current = serializeTerminalSettings(next);
      return next;
    });
  }, []);

  const setCustomKeyBindings = useCallback((nextValue: SetStateAction<CustomKeyBindings>) => {
    setCustomKeyBindingsState((prev) => {
      const candidate = typeof nextValue === 'function'
        ? (nextValue as (prevState: CustomKeyBindings) => CustomKeyBindings)(prev)
        : nextValue;
      if (areCustomKeyBindingsEqual(prev, candidate)) {
        return prev;
      }
      customKeyBindingsVersionRef.current = nextCustomKeyBindingsSyncVersion(
        customKeyBindingsVersionRef.current,
      );
      customKeyBindingsOriginRef.current = customKeyBindingsLocalOriginRef.current;
      customKeyBindingsMutationSourceRef.current = 'local';
      return candidate;
    });
  }, []);

  const applyIncomingCustomKeyBindings = useCallback((incoming: {
    bindings: CustomKeyBindings;
    version: number;
    origin: string;
  }) => {
    setCustomKeyBindingsState((prev) => {
      if (!shouldApplyIncomingCustomKeyBindingsRecord(
        {
          version: customKeyBindingsVersionRef.current,
          origin: customKeyBindingsOriginRef.current,
        },
        {
          version: incoming.version,
          origin: incoming.origin,
        },
      )) {
        return prev;
      }
      customKeyBindingsVersionRef.current = incoming.version;
      customKeyBindingsOriginRef.current = incoming.origin;
      customKeyBindingsMutationSourceRef.current = 'incoming';
      if (areCustomKeyBindingsEqual(prev, incoming.bindings)) {
        return prev;
      }
      return incoming.bindings;
    });
  }, []);

  const applyIncomingSshDeepLinkEnabled = useCallback((enabled: boolean) => {
    sshDeepLinkSetRequestIdRef.current += 1;
    setSshDeepLinkEnabledState((prev) => {
      if (prev === enabled) return prev;
      sshDeepLinkMutationSourceRef.current = 'incoming';
      return enabled;
    });
  }, []);

  const applyIncomingJmsDeepLinkEnabled = useCallback((enabled: boolean) => {
    jmsDeepLinkSetRequestIdRef.current += 1;
    setJmsDeepLinkEnabledState((prev) => {
      if (prev === enabled) return prev;
      jmsDeepLinkMutationSourceRef.current = 'incoming';
      return enabled;
    });
  }, []);

  const applyIncomingExplorerContextMenuEnabled = useCallback((enabled: boolean) => {
    explorerContextMenuSetRequestIdRef.current += 1;
    setExplorerContextMenuEnabledState((prev) => {
      if (prev === enabled) return prev;
      explorerContextMenuMutationSourceRef.current = 'incoming';
      return enabled;
    });
  }, []);

  // Helper to notify other windows about settings changes via IPC
  const notifySettingsChanged = useCallback((key: string, value: unknown) => {
    if (!enableSettingsSync && key !== STORAGE_KEY_WINDOW_OPACITY) return;
    try {
      netcattyBridge.get()?.notifySettingsChanged?.({ key, value });
    } catch {
      // ignore - bridge may not be available
    }
  }, [enableSettingsSync]);

  const setGlobalDefaultProxyProfileId = useCallback((value: string | undefined) => {
    const next = normalizeGlobalDefaultProxyProfileId(value);
    setGlobalDefaultProxyProfileIdState(next);
    localStorageAdapter.writeString(STORAGE_KEY_GLOBAL_DEFAULT_PROXY_PROFILE, next ?? '');
    publishActiveGlobalDefaultProxyProfileId(next);
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_GLOBAL_DEFAULT_PROXY_PROFILE, next ?? '');
  }, [notifySettingsChanged]);

  useLayoutEffect(() => {
    publishActiveGlobalDefaultProxyProfileId(globalDefaultProxyProfileId);
  }, [globalDefaultProxyProfileId]);

  useEffect(
    () => registerGlobalDefaultProxyProfileSetter(setGlobalDefaultProxyProfileId),
    [setGlobalDefaultProxyProfileId],
  );

  // Peer session windows set enableSettingsSync false, which skips IPC sync.
  // This setting still has to follow localStorage or an already-open session
  // window keeps the proxy id it read at mount.
  useEffect(() => {
    const onStorage = (event: StorageEvent) => {
      if (event.key !== STORAGE_KEY_GLOBAL_DEFAULT_PROXY_PROFILE) return;
      const next = normalizeGlobalDefaultProxyProfileId(event.newValue);
      publishActiveGlobalDefaultProxyProfileId(next);
      setGlobalDefaultProxyProfileIdState((prev) => (prev === next ? prev : next));
    };
    window.addEventListener('storage', onStorage);
    return () => window.removeEventListener('storage', onStorage);
  }, []);

  const setSftpTransferConcurrency = useCallback((value: number) => {
    const clamped = Math.max(1, Math.min(16, Math.round(value)));
    setSftpTransferConcurrencyState(clamped);
    localStorageAdapter.writeString(STORAGE_KEY_SFTP_TRANSFER_CONCURRENCY, String(clamped));
    // Intentionally not calling setGlobalTransferConcurrency - this setting
    // only caps files inside a single folder transfer job.
    notifySettingsChanged(STORAGE_KEY_SFTP_TRANSFER_CONCURRENCY, clamped);
  }, [notifySettingsChanged]);

  const setSshTransportIdleTtlMs = useCallback((value: number) => {
    const next = resolveSshTransportIdleTtlMs(() => value);
    setSshTransportIdleTtlMsState(next);
    localStorageAdapter.writeString(STORAGE_KEY_SSH_TRANSPORT_IDLE_TTL_MS, String(next));
    notifySettingsChanged(STORAGE_KEY_SSH_TRANSPORT_IDLE_TTL_MS, next);
  }, [notifySettingsChanged]);

  // Push idle TTL to the main-process transport registry on load and whenever
  // it changes (including cross-window IPC/storage updates to local state).
  const lastPushedSshTransportIdleTtlRef = useRef<number | null>(null);
  useEffect(() => {
    if (lastPushedSshTransportIdleTtlRef.current === sshTransportIdleTtlMs) return;
    lastPushedSshTransportIdleTtlRef.current = sshTransportIdleTtlMs;
    notifySettingsChanged(STORAGE_KEY_SSH_TRANSPORT_IDLE_TTL_MS, sshTransportIdleTtlMs);
  }, [sshTransportIdleTtlMs, notifySettingsChanged]);

  const [workspaceFocusStyle, setWorkspaceFocusStyleState] = useState<'dim' | 'border'>(() => {
    const stored = localStorageAdapter.readString(STORAGE_KEY_WORKSPACE_FOCUS_STYLE);
    return stored === 'border' ? 'border' : 'dim';
  });
  const setWorkspaceFocusStyle = useCallback((style: 'dim' | 'border') => {
    setWorkspaceFocusStyleState(style);
    localStorageAdapter.writeString(STORAGE_KEY_WORKSPACE_FOCUS_STYLE, style);
    notifySettingsChanged(STORAGE_KEY_WORKSPACE_FOCUS_STYLE, style);
  }, [notifySettingsChanged]);

  const setAppLockTimeoutMinutes = useCallback((timeoutMinutes: AppLockTimeoutMinutes) => {
    void netcattyBridge.get()?.setAppLockTimeoutMinutes?.(normalizeAppLockTimeoutMinutes(timeoutMinutes))
      ?.then((next) => {
        if (next) setAppLockSettingsState(next);
      })
      .catch(() => {});
  }, []);

  const requestAppLockEnable = useCallback(async () => {
    const next = await netcattyBridge.get()?.requestAppLockEnable?.();
    if (next && !('ok' in next)) {
      setAppLockSettingsState(next);
    }
    return next ?? appLockSettings;
  }, [appLockSettings]);

  const requestAppLockDisable = useCallback(async (currentPassword: string) => {
    const next = await netcattyBridge.get()?.requestAppLockDisable?.(currentPassword);
    if (next && !('ok' in next)) {
      setAppLockSettingsState(next);
    }
    return next ?? appLockSettings;
  }, [appLockSettings]);

  const requestAppLockPasswordChange = useCallback(async (input: {
    currentPassword?: string;
    nextPassword: string;
  }) => {
    const next = await netcattyBridge.get()?.requestAppLockPasswordChange?.(input);
    if (next && !('ok' in next)) {
      setAppLockSettingsState(next);
    }
    return next ?? appLockSettings;
  }, [appLockSettings]);

  const setAppLockSystemUnlockEnabled = useCallback(async (input: {
    enabled: boolean;
    currentPassword?: string;
    autoPromptEnabled?: boolean;
  }) => {
    const next = await netcattyBridge.get()?.setAppLockSystemUnlockEnabled?.(input);
    if (next && !('ok' in next)) {
      setAppLockSettingsState(next);
    }
    return next ?? appLockSettings;
  }, [appLockSettings]);

  const syncAppearanceFromStorage = useCallback((incoming?: AppearanceSyncEvent) => {
    const current = appearanceStateRef.current;
    const nextAppearance = resolveAppearanceSyncState(
      current,
      {
        theme: readStoredString(STORAGE_KEY_THEME),
        lightUiThemeId: readStoredString(STORAGE_KEY_UI_THEME_LIGHT),
        darkUiThemeId: readStoredString(STORAGE_KEY_UI_THEME_DARK),
        accentMode: readStoredString(STORAGE_KEY_ACCENT_MODE),
        customAccent: readStoredString(STORAGE_KEY_COLOR),
      },
      incoming,
    );
    const {
      theme: nextTheme,
      lightUiThemeId: nextLightId,
      darkUiThemeId: nextDarkId,
      accentMode: nextAccentMode,
      customAccent: nextAccent,
      customAccentVersion: nextAccentVersion,
    } = nextAppearance;

    // Fix 2: Skip expensive DOM operations if nothing actually changed
    if (
      nextTheme === current.theme &&
      nextLightId === current.lightUiThemeId &&
      nextDarkId === current.darkUiThemeId &&
      nextAccentMode === current.accentMode &&
      nextAccent === current.customAccent &&
      nextAccentVersion === current.customAccentVersion
    ) {
      return;
    }

    // Publish synchronously so a later keyed IPC in the same turn composes on top.
    appearanceStateRef.current = nextAppearance;
    if (
      nextAccent !== current.customAccent
      || nextAccentVersion !== current.customAccentVersion
    ) {
      // Mark incoming so the persist effect does not rebroadcast to the peer that
      // originated this update (color-picker drag ping-pong; see #2743).
      customAccentMutationSourceRef.current = 'incoming';
      setCustomAccentRecord({ color: nextAccent, version: nextAccentVersion });
    }
    if (nextTheme !== current.theme) applyIncomingTheme(nextTheme);
    if (nextLightId !== current.lightUiThemeId) applyIncomingLightUiThemeId(nextLightId);
    if (nextDarkId !== current.darkUiThemeId) applyIncomingDarkUiThemeId(nextDarkId);
    if (nextAccentMode !== current.accentMode) applyIncomingAccentMode(nextAccentMode);

    const effective = nextTheme === 'system' ? getSystemPreference() : nextTheme;
    const tokens = getUiThemeById(effective, effective === 'dark' ? nextDarkId : nextLightId).tokens;
    runThemeTransition(() => {
      applyThemeTokens(nextTheme, effective, tokens, nextAccentMode, nextAccent);
    });
  }, [applyIncomingAccentMode, applyIncomingDarkUiThemeId, applyIncomingLightUiThemeId, applyIncomingTheme]);

  const syncCustomCssFromStorage = useCallback(() => {
    const storedCss = localStorageAdapter.readString(STORAGE_KEY_CUSTOM_CSS) || '';
    applyIncomingCustomCSS(storedCss);
    applyCustomCssToDocument(storedCss);
  }, [applyIncomingCustomCSS]);

  const syncUiElementSizingFromStorage = useCallback(() => {
    const storedSizing = normalizeUIElementSizingSettings(
      localStorageAdapter.read(STORAGE_KEY_UI_ELEMENT_SIZING),
    );
    applyIncomingUiElementSizing(storedSizing);
    applyUIElementSizingToDocument(storedSizing);
  }, [applyIncomingUiElementSizing]);

  const rehydrateAllFromStorage = useCallback(() => {
    // Theme & appearance (already have helper)
    syncAppearanceFromStorage();
    syncCustomCssFromStorage();
    syncUiElementSizingFromStorage();

    // UI Font
    const storedFont = readStoredString(STORAGE_KEY_UI_FONT_FAMILY);
    if (storedFont) applyIncomingUiFontFamilyId(storedFont);

    // Language
    const storedLang = readStoredString(STORAGE_KEY_UI_LANGUAGE);
    if (storedLang) {
      applyIncomingUiLanguage(storedLang as UILanguage);
      // Restores bypass the local write path; ordinary IPC listeners must not echo this.
      if (document.documentElement.lang !== storedLang) {
        netcattyBridge.get()?.setLanguage?.(storedLang as UILanguage);
      }
    }

    void netcattyBridge.get()?.getAppLockSettings?.().then((next) => {
      if (next) setAppLockSettingsState(next);
    }).catch(() => {});

    // Terminal
    const storedTermTheme = readStoredString(STORAGE_KEY_TERM_THEME);
    if (storedTermTheme) applyIncomingTerminalThemeId(storedTermTheme);
    // Cloud sync writes follow-app via applySyncableSettings; without this the
    // open window keeps the pre-sync flag while terminalThemeId updates, which
    // flickers between the local default theme and the synced one (#2757).
    const storedFollowAppTermTheme = readStoredString(STORAGE_KEY_TERM_FOLLOW_APP_THEME);
    if (storedFollowAppTermTheme === 'true' || storedFollowAppTermTheme === 'false') {
      applyIncomingFollowAppTerminalTheme(storedFollowAppTermTheme === 'true');
    }
    const storedTermThemeDark = readStoredString(STORAGE_KEY_TERM_THEME_DARK);
    if (storedTermThemeDark) applyIncomingTerminalThemeDarkId(storedTermThemeDark);
    const storedTermThemeLight = readStoredString(STORAGE_KEY_TERM_THEME_LIGHT);
    if (storedTermThemeLight) applyIncomingTerminalThemeLightId(storedTermThemeLight);
    const storedTermFont = readStoredString(STORAGE_KEY_TERM_FONT_FAMILY);
    const migratedTermFont = migrateIncomingTerminalFontId(storedTermFont);
    if (migratedTermFont) applyIncomingTerminalFontFamilyId(migratedTermFont);
    const storedTermSize = readStoredString(STORAGE_KEY_TERM_FONT_SIZE);
    if (storedTermSize != null) applyIncomingTerminalFontSize(storedTermSize);
    const storedTermSettings = readStoredString(STORAGE_KEY_TERM_SETTINGS);
    if (storedTermSettings) {
      try {
        const parsed = JSON.parse(storedTermSettings);
        setTerminalSettings(parsed);
      } catch { /* ignore */ }
    }

    // Keyboard
    const storedKb = parseCustomKeyBindingsStorageRecord(
      localStorageAdapter.readString(STORAGE_KEY_CUSTOM_KEY_BINDINGS),
    );
    if (storedKb) {
      applyIncomingCustomKeyBindings(storedKb);
    }

    // Editor
    const storedWrap = readStoredString(STORAGE_KEY_EDITOR_WORD_WRAP);
    if (storedWrap === 'true' || storedWrap === 'false') setEditorWordWrapState(storedWrap === 'true');

    // SSH diagnostics
    const storedSshDebugLogsEnabled = readStoredString(STORAGE_KEY_SSH_DEBUG_LOGS_ENABLED);
    if (storedSshDebugLogsEnabled === 'true' || storedSshDebugLogsEnabled === 'false') {
      setSshDebugLogsEnabled(storedSshDebugLogsEnabled === 'true');
    }
    const storedRdAutoRecord = readStoredString(STORAGE_KEY_REMOTE_DESKTOP_AUTO_RECORD);
    setRemoteDesktopAutoRecordState(
      storedRdAutoRecord === null ? DEFAULT_REMOTE_DESKTOP_AUTO_RECORD : storedRdAutoRecord === 'true',
    );
    const storedRdFps = readStoredString(STORAGE_KEY_REMOTE_DESKTOP_RECORDING_FPS);
    setRemoteDesktopRecordingFpsState(
      storedRdFps === null ? DEFAULT_REMOTE_DESKTOP_RECORDING_FPS : normalizeRemoteDesktopRecordingFps(storedRdFps),
    );
    const storedRdAudio = readStoredString(STORAGE_KEY_REMOTE_DESKTOP_RECORDING_INCLUDE_AUDIO);
    setRemoteDesktopRecordingIncludeAudioState(
      storedRdAudio === null ? DEFAULT_REMOTE_DESKTOP_RECORDING_INCLUDE_AUDIO : storedRdAudio === 'true',
    );
    const storedRdMaxMb = readStoredString(STORAGE_KEY_REMOTE_DESKTOP_RECORDING_MAX_MB);
    setRemoteDesktopRecordingMaxMbState(
      storedRdMaxMb === null ? DEFAULT_REMOTE_DESKTOP_RECORDING_MAX_MB : normalizeRemoteDesktopRecordingMaxMb(storedRdMaxMb),
    );
    const storedRdRetention = readStoredString(STORAGE_KEY_REMOTE_DESKTOP_RECORDING_RETENTION_DAYS);
    setRemoteDesktopRecordingRetentionDaysState(
      storedRdRetention === null
        ? DEFAULT_REMOTE_DESKTOP_RECORDING_RETENTION_DAYS
        : normalizeRemoteDesktopRecordingRetentionDays(storedRdRetention),
    );
    const storedSshDeepLinkEnabled = localStorageAdapter.readBoolean(STORAGE_KEY_SSH_DEEP_LINK_ENABLED);
    applyIncomingSshDeepLinkEnabled(storedSshDeepLinkEnabled ?? DEFAULT_SSH_DEEP_LINK_ENABLED);
    const storedJmsDeepLinkEnabled = localStorageAdapter.readBoolean(STORAGE_KEY_JMS_DEEP_LINK_ENABLED);
    applyIncomingJmsDeepLinkEnabled(storedJmsDeepLinkEnabled ?? DEFAULT_JMS_DEEP_LINK_ENABLED);
    const storedJumpServerRdpLaunchMode = readStoredString(STORAGE_KEY_JUMPSERVER_RDP_LAUNCH_MODE);
    setJumpServerRdpLaunchModeState(
      isJumpServerRdpLaunchMode(storedJumpServerRdpLaunchMode)
        ? storedJumpServerRdpLaunchMode
        : DEFAULT_JUMPSERVER_RDP_LAUNCH_MODE,
    );
    const storedExplorerContextMenuEnabled = localStorageAdapter.readBoolean(STORAGE_KEY_EXPLORER_CONTEXT_MENU_ENABLED);
    applyIncomingExplorerContextMenuEnabled(storedExplorerContextMenuEnabled ?? DEFAULT_EXPLORER_CONTEXT_MENU_ENABLED);

    // SFTP
    const storedDblClick = readStoredString(STORAGE_KEY_SFTP_DOUBLE_CLICK_BEHAVIOR);
    if (storedDblClick === 'open' || storedDblClick === 'transfer') setSftpDoubleClickBehavior(storedDblClick);
    const storedAutoSync = readStoredString(STORAGE_KEY_SFTP_AUTO_SYNC);
    if (storedAutoSync === 'true' || storedAutoSync === 'false') setSftpAutoSync(storedAutoSync === 'true');
    const storedHidden = readStoredString(STORAGE_KEY_SFTP_SHOW_HIDDEN_FILES);
    if (storedHidden === 'true' || storedHidden === 'false') setSftpShowHiddenFiles(storedHidden === 'true');
    const storedCompress = readStoredString(STORAGE_KEY_SFTP_USE_COMPRESSED_UPLOAD);
    if (storedCompress === 'true' || storedCompress === 'false') setSftpUseCompressedUpload(storedCompress === 'true');
    const storedSkipUnchanged = localStorageAdapter.readBoolean(STORAGE_KEY_SFTP_SKIP_UNCHANGED);
    if (storedSkipUnchanged != null) setSftpSkipUnchanged(storedSkipUnchanged);
    const storedAutoOpenSidebar = readStoredString(STORAGE_KEY_SFTP_AUTO_OPEN_SIDEBAR);
    if (storedAutoOpenSidebar === 'true' || storedAutoOpenSidebar === 'false') setSftpAutoOpenSidebar(storedAutoOpenSidebar === 'true');
    const storedFollowTerminalCwd = readStoredString(STORAGE_KEY_SFTP_FOLLOW_TERMINAL_CWD);
    if (storedFollowTerminalCwd === 'true' || storedFollowTerminalCwd === 'false') {
      setSftpFollowTerminalCwd(storedFollowTerminalCwd === 'true');
    }
    const storedDefaultViewMode = readStoredString(STORAGE_KEY_SFTP_DEFAULT_VIEW_MODE);
    if (storedDefaultViewMode === 'list' || storedDefaultViewMode === 'tree') setSftpDefaultViewMode(storedDefaultViewMode);
    const storedShowRecentHosts = localStorageAdapter.readBoolean(STORAGE_KEY_SHOW_RECENT_HOSTS);
    setShowRecentHostsState(storedShowRecentHosts ?? DEFAULT_SHOW_RECENT_HOSTS);
    const storedHostClickBehavior = readStoredString(STORAGE_KEY_HOST_CLICK_BEHAVIOR);
    setHostClickBehaviorState(
      isHostClickBehavior(storedHostClickBehavior) ? storedHostClickBehavior : DEFAULT_HOST_CLICK_BEHAVIOR,
    );
    const storedShowOnlyUngroupedHostsInRoot = localStorageAdapter.readBoolean(STORAGE_KEY_SHOW_ONLY_UNGROUPED_HOSTS_IN_ROOT);
    setShowOnlyUngroupedHostsInRootState(storedShowOnlyUngroupedHostsInRoot ?? DEFAULT_SHOW_ONLY_UNGROUPED_HOSTS_IN_ROOT);
    const storedShowSftpTab = localStorageAdapter.readBoolean(STORAGE_KEY_SHOW_SFTP_TAB);
    setShowSftpTabState(storedShowSftpTab ?? DEFAULT_SHOW_SFTP_TAB);
    const storedShowHostTreeSidebar = localStorageAdapter.readBoolean(STORAGE_KEY_SHOW_HOST_TREE_SIDEBAR);
    setShowHostTreeSidebarState(storedShowHostTreeSidebar ?? DEFAULT_SHOW_HOST_TREE_SIDEBAR);
    const storedRemoveTopTabsDragArea = localStorageAdapter.readBoolean(STORAGE_KEY_REMOVE_TOP_TABS_DRAG_AREA);
    setRemoveTopTabsDragAreaState(storedRemoveTopTabsDragArea ?? DEFAULT_REMOVE_TOP_TABS_DRAG_AREA);
    const storedTerminalSidePanelAutoOpen = localStorageAdapter.readBoolean(STORAGE_KEY_TERMINAL_SIDE_PANEL_AUTO_OPEN);
    setTerminalSidePanelAutoOpenState(storedTerminalSidePanelAutoOpen ?? DEFAULT_TERMINAL_SIDE_PANEL_AUTO_OPEN_ENABLED);
    const storedTerminalSidePanelAutoOpenTab = readStoredString(STORAGE_KEY_TERMINAL_SIDE_PANEL_AUTO_OPEN_TAB);
    setTerminalSidePanelAutoOpenTabState(
      isTerminalSidePanelAutoOpenTab(storedTerminalSidePanelAutoOpenTab)
        ? storedTerminalSidePanelAutoOpenTab
        : DEFAULT_TERMINAL_SIDE_PANEL_AUTO_OPEN_TAB,
    );
    const storedLocalShellSidePanelAutoOpen = localStorageAdapter.readBoolean(STORAGE_KEY_LOCAL_SHELL_SIDE_PANEL_AUTO_OPEN);
    setLocalShellSidePanelAutoOpenState(storedLocalShellSidePanelAutoOpen ?? false);
    const storedLocalShellSidePanelAutoOpenTab = readStoredString(STORAGE_KEY_LOCAL_SHELL_SIDE_PANEL_AUTO_OPEN_TAB);
    setLocalShellSidePanelAutoOpenTabState(
      isTerminalSidePanelAutoOpenTab(storedLocalShellSidePanelAutoOpenTab)
        ? storedLocalShellSidePanelAutoOpenTab
        : 'scripts',
    );
    const storedShellOnlyTabNumberShortcuts = localStorageAdapter.readBoolean(STORAGE_KEY_SHELL_ONLY_TAB_NUMBER_SHORTCUTS);
    setShellOnlyTabNumberShortcutsState(storedShellOnlyTabNumberShortcuts ?? DEFAULT_SHELL_ONLY_TAB_NUMBER_SHORTCUTS);
    const storedShowTabNumberBadges = localStorageAdapter.readBoolean(STORAGE_KEY_SHOW_TAB_NUMBER_BADGES);
    setShowTabNumberBadgesState(storedShowTabNumberBadges ?? DEFAULT_SHOW_TAB_NUMBER_BADGES);
    const storedDisableTerminalFontZoom = localStorageAdapter.readBoolean(STORAGE_KEY_DISABLE_TERMINAL_FONT_ZOOM);
    setDisableTerminalFontZoomState(storedDisableTerminalFontZoom ?? DEFAULT_DISABLE_TERMINAL_FONT_ZOOM);
    const storedRestorePreviousSession = localStorageAdapter.readBoolean(STORAGE_KEY_RESTORE_PREVIOUS_SESSION);
    setRestorePreviousSessionState(resolveRestorePreviousSessionSetting(storedRestorePreviousSession));
    const storedRestoreTerminalCwd = localStorageAdapter.readBoolean(STORAGE_KEY_RESTORE_TERMINAL_CWD);
    setRestoreTerminalCwdState(resolveRestoreTerminalCwdSetting(storedRestoreTerminalCwd));
    setStartupLandingState(resolveStartupLandingSetting(readStoredString(STORAGE_KEY_STARTUP_LANDING)));

    // Workspace focus style
    const storedFocusStyle = readStoredString(STORAGE_KEY_WORKSPACE_FOCUS_STYLE);
    if (storedFocusStyle === 'dim' || storedFocusStyle === 'border') setWorkspaceFocusStyleState(storedFocusStyle);

    // App-level HTTP(S) network proxy
    setHttpNetworkProxyState(
      normalizeHttpNetworkProxySettings(
        localStorageAdapter.read(STORAGE_KEY_HTTP_NETWORK_PROXY) ?? DEFAULT_HTTP_NETWORK_PROXY,
      ),
    );
    const nextGlobalDefaultProxyProfileId = normalizeGlobalDefaultProxyProfileId(
      localStorageAdapter.readString(STORAGE_KEY_GLOBAL_DEFAULT_PROXY_PROFILE),
    );
    publishActiveGlobalDefaultProxyProfileId(nextGlobalDefaultProxyProfileId);
    setGlobalDefaultProxyProfileIdState(nextGlobalDefaultProxyProfileId);

    // Custom terminal themes
    customThemeStore.loadFromStorage();
  }, [
    applyIncomingCustomKeyBindings,
    applyIncomingExplorerContextMenuEnabled,
    applyIncomingFollowAppTerminalTheme,
    applyIncomingJmsDeepLinkEnabled,
    applyIncomingSshDeepLinkEnabled,
    applyIncomingTerminalFontFamilyId,
    applyIncomingTerminalFontSize,
    applyIncomingTerminalThemeDarkId,
    applyIncomingTerminalThemeId,
    applyIncomingTerminalThemeLightId,
    applyIncomingUiFontFamilyId,
    applyIncomingUiLanguage,
    syncAppearanceFromStorage,
    syncCustomCssFromStorage,
    syncUiElementSizingFromStorage,
    setTerminalSettings,
  ]);

  useLayoutEffect(() => {
    const appearanceRender: AppearanceRenderSnapshot = {
      theme,
      resolvedTheme,
      lightUiThemeId,
      darkUiThemeId,
      accentMode,
      customAccent,
      customAccentVersion: customAccentRecord.version,
    };
    // Capture previous snapshot before overwrite so we can notify only the
    // appearance fields that actually changed on this render.
    const previousAppearance = previousAppearanceRenderRef.current;
    const persistedAppearanceChanged = previousAppearance === null
      || hasPersistedAppearanceChanged(previousAppearance, appearanceRender);
    previousAppearanceRenderRef.current = appearanceRender;
    // Terminal leaves subscribe here so accent drag does not rebuild TerminalLayer.
    publishAppearanceChromeSnapshot({ accentMode, customAccent });
    const tokens = getUiThemeById(resolvedTheme, resolvedTheme === 'dark' ? darkUiThemeId : lightUiThemeId).tokens;
    const apply = () => applyThemeTokens(theme, resolvedTheme, tokens, accentMode, customAccent);
    const transitionMode = appearanceTransitionModeRef.current;
    appearanceTransitionModeRef.current = 'instant';
    if (persistMountedRef.current) {
      runThemeTransition(apply, { mode: transitionMode });
    } else {
      apply();
    }
    if (!persistedAppearanceChanged && persistMountedRef.current) return;
    const themeChanged = !previousAppearance || previousAppearance.theme !== theme;
    const lightUiThemeChanged = !previousAppearance || previousAppearance.lightUiThemeId !== lightUiThemeId;
    const darkUiThemeChanged = !previousAppearance || previousAppearance.darkUiThemeId !== darkUiThemeId;
    const accentModeChanged = !previousAppearance || previousAppearance.accentMode !== accentMode;
    const customAccentChanged =
      !previousAppearance
      || previousAppearance.customAccent !== customAccent
      || previousAppearance.customAccentVersion !== customAccentRecord.version;

    const themeDecision = themeChanged
      ? shouldPersistAndBroadcastSettingChange(
          appearanceMutationSourceRef.current.theme,
          persistMountedRef.current,
        )
      : null;
    if (themeDecision) {
      appearanceMutationSourceRef.current.theme = themeDecision.nextSource;
      if (themeDecision.shouldPersist) {
        localStorageAdapter.writeString(STORAGE_KEY_THEME, theme);
      }
    }
    const lightUiThemeDecision = lightUiThemeChanged
      ? shouldPersistAndBroadcastSettingChange(
          appearanceMutationSourceRef.current.lightUiThemeId,
          persistMountedRef.current,
        )
      : null;
    if (lightUiThemeDecision) {
      appearanceMutationSourceRef.current.lightUiThemeId = lightUiThemeDecision.nextSource;
      if (lightUiThemeDecision.shouldPersist) {
        localStorageAdapter.writeString(STORAGE_KEY_UI_THEME_LIGHT, lightUiThemeId);
      }
    }
    const darkUiThemeDecision = darkUiThemeChanged
      ? shouldPersistAndBroadcastSettingChange(
          appearanceMutationSourceRef.current.darkUiThemeId,
          persistMountedRef.current,
        )
      : null;
    if (darkUiThemeDecision) {
      appearanceMutationSourceRef.current.darkUiThemeId = darkUiThemeDecision.nextSource;
      if (darkUiThemeDecision.shouldPersist) {
        localStorageAdapter.writeString(STORAGE_KEY_UI_THEME_DARK, darkUiThemeId);
      }
    }
    const accentModeDecision = accentModeChanged
      ? shouldPersistAndBroadcastSettingChange(
          appearanceMutationSourceRef.current.accentMode,
          persistMountedRef.current,
        )
      : null;
    if (accentModeDecision) {
      appearanceMutationSourceRef.current.accentMode = accentModeDecision.nextSource;
      if (accentModeDecision.shouldPersist) {
        localStorageAdapter.writeString(STORAGE_KEY_ACCENT_MODE, accentMode);
      }
    }
    const customAccentDecision = customAccentChanged
      ? shouldBroadcastCustomAccentChange(
          customAccentMutationSourceRef.current,
          persistMountedRef.current,
        )
      : null;
    if (customAccentDecision) {
      customAccentMutationSourceRef.current = customAccentDecision.nextSource;
      // Never let an incoming update or stale effect overwrite a newer revision already on disk.
      if (!persistMountedRef.current || customAccentDecision.shouldBroadcast) {
        const storedAccent = parseCustomAccentRecord(
          localStorageAdapter.readString(STORAGE_KEY_COLOR),
        );
        if (
          shouldApplyCustomAccentRecord(storedAccent, customAccentRecord)
          || storedAccent.version === customAccentRecord.version
        ) {
          localStorageAdapter.writeString(
            STORAGE_KEY_COLOR,
            serializeCustomAccentRecord(customAccentRecord),
          );
        }
      }
    }
    // Fix 1: Skip IPC broadcast on initial mount (values already match localStorage)
    if (!persistMountedRef.current) return;
    // Emit a keyed IPC notification for each locally changed appearance field so the
    // receiver can apply the payload value even if shared storage is still stale.
    // Incoming updates skip both storage write-back and IPC echo (#4565).
    if (themeDecision?.shouldBroadcast) {
      notifySettingsChanged(STORAGE_KEY_THEME, theme);
    }
    if (lightUiThemeDecision?.shouldBroadcast) {
      notifySettingsChanged(STORAGE_KEY_UI_THEME_LIGHT, lightUiThemeId);
    }
    if (darkUiThemeDecision?.shouldBroadcast) {
      notifySettingsChanged(STORAGE_KEY_UI_THEME_DARK, darkUiThemeId);
    }
    if (accentModeDecision?.shouldBroadcast) {
      notifySettingsChanged(STORAGE_KEY_ACCENT_MODE, accentMode);
    }
    if (customAccentDecision?.shouldBroadcast) {
      notifySettingsChanged(STORAGE_KEY_COLOR, customAccentRecord);
    }
  }, [theme, resolvedTheme, lightUiThemeId, darkUiThemeId, accentMode, customAccent, customAccentRecord, notifySettingsChanged, pluginThemeRevision]);

  // Listen for OS color scheme changes to keep systemPreference in sync
  useEffect(() => {
    if (typeof window === 'undefined' || !window.matchMedia) return;
    const mql = window.matchMedia('(prefers-color-scheme: dark)');
    const handler = (e: MediaQueryListEvent) => {
      setSystemPreference(e.matches ? 'dark' : 'light');
    };
    mql.addEventListener('change', handler);
    return () => mql.removeEventListener('change', handler);
  }, []);

  // Listen for system theme changes from main process (fallback when matchMedia doesn't fire)
  useEffect(() => {
    const bridge = netcattyBridge.get();
    if (!bridge?.onSystemThemeChanged) return;
    return bridge.onSystemThemeChanged((payload) => {
      setSystemPreference(payload.isDark ? 'dark' : 'light');
    });
  }, []);

  useLayoutEffect(() => {
    applyDocumentLocale(document.documentElement, uiLanguage);
    const decision = shouldPersistAndBroadcastSettingChange(
      uiLanguageMutationSourceRef.current,
      persistMountedRef.current,
    );
    uiLanguageMutationSourceRef.current = decision.nextSource;
    if (decision.shouldPersist) {
      localStorageAdapter.writeString(STORAGE_KEY_UI_LANGUAGE, uiLanguage);
      netcattyBridge.get()?.setLanguage?.(uiLanguage);
    }
    // Fix 1: Skip IPC broadcast on initial mount and incoming sync updates
    if (decision.shouldBroadcast) {
      notifySettingsChanged(STORAGE_KEY_UI_LANGUAGE, uiLanguage);
    }
  }, [uiLanguage, notifySettingsChanged]);

  // Apply and persist UI font family
  // Re-run when fonts finish loading to get correct family for local fonts
  useLayoutEffect(() => {
    const font = uiFontStore.getFontById(uiFontFamilyId);
    document.documentElement.style.setProperty('--font-sans', withWindowsEmojiFallback(font.family));
    const uiFontChanged = previousUiFontFamilyIdRef.current === null
      || previousUiFontFamilyIdRef.current !== uiFontFamilyId;
    previousUiFontFamilyIdRef.current = uiFontFamilyId;
    if (!uiFontChanged && persistMountedRef.current) return;
    const decision = shouldPersistAndBroadcastSettingChange(
      uiFontFamilyMutationSourceRef.current,
      persistMountedRef.current,
    );
    uiFontFamilyMutationSourceRef.current = decision.nextSource;
    if (decision.shouldPersist) {
      localStorageAdapter.writeString(STORAGE_KEY_UI_FONT_FAMILY, uiFontFamilyId);
    }
    // Fix 1: Skip IPC broadcast on initial mount and incoming sync updates
    if (decision.shouldBroadcast) {
      notifySettingsChanged(STORAGE_KEY_UI_FONT_FAMILY, uiFontFamilyId);
    }
  }, [uiFontFamilyId, uiFontsLoaded, notifySettingsChanged]);

  useSettingsIpcSync({
    enabled: enableSettingsSync,
    syncAppearanceFromStorage,
    syncCustomCssFromStorage,
    syncUiElementSizingFromStorage,
    setUiLanguage: applyIncomingUiLanguage,
    setUiFontFamilyId: applyIncomingUiFontFamilyId,
    setTerminalThemeId: applyIncomingTerminalThemeId,
    setTerminalThemeDarkId: applyIncomingTerminalThemeDarkId,
    setTerminalThemeLightId: applyIncomingTerminalThemeLightId,
    setFollowAppTerminalThemeState: applyIncomingFollowAppTerminalTheme,
    setTerminalFontFamilyId: applyIncomingTerminalFontFamilyId,
    setTerminalFontSize: applyIncomingTerminalFontSize,
    mergeIncomingTerminalSettings,
    setEditorWordWrapState,
    setSessionLogsEnabled,
    setSessionLogsDir,
    setSessionLogsFormat,
    setSessionLogsTimestampsEnabled,
    setSshDebugLogsEnabled,
    setSshDeepLinkEnabledState: applyIncomingSshDeepLinkEnabled,
    setJmsDeepLinkEnabledState: applyIncomingJmsDeepLinkEnabled,
    setJumpServerRdpLaunchModeState,
    setExplorerContextMenuEnabledState: applyIncomingExplorerContextMenuEnabled,
    setHotkeyScheme,
    applyIncomingCustomKeyBindings,
    setIsHotkeyRecordingState,
    setGlobalHotkeyEnabled,
    setWindowOpacity: applyIncomingWindowOpacity,
    setWindowBackgroundBlur,
    setAppIconVariant,
    setAutoUpdateEnabled,
    setAutoLaunchEnabled,
    setHttpNetworkProxy,
    setGlobalDefaultProxyProfileIdState,
    setSftpAutoOpenSidebar,
    setSftpFollowTerminalCwd,
    setSftpDefaultViewMode,
    setWorkspaceFocusStyleState,
    setShowHostTreeSidebarState,
    setTerminalSidePanelAutoOpenState,
    setTerminalSidePanelAutoOpenTabState,
    setLocalShellSidePanelAutoOpenState,
    setLocalShellSidePanelAutoOpenTabState,
    setDisableTerminalFontZoomState,
    setRestorePreviousSessionState,
    setRestoreTerminalCwdState,
    setStartupLandingState,
    setSftpTransferConcurrencyState,
    setSshTransportIdleTtlMsState,
  });

  // Detached sessions share window chrome (opacity, background blur) and the
  // shortcut configuration needed to operate it. Keep general settings
  // listeners and OS effects disabled there.
  useEffect(() => {
    if (enableSettingsSync) return;
    const applySharedWindowSetting = (key: string, value: unknown) => {
      if (key === STORAGE_KEY_WINDOW_OPACITY) applyIncomingWindowOpacity(value);
      if (key === STORAGE_KEY_WINDOW_BACKGROUND_BLUR) {
        // Storage events deliver the raw string; IPC delivers a boolean.
        const incoming = typeof value === 'boolean' ? value : value === 'true';
        setWindowBackgroundBlur(incoming);
      }
      if (key === STORAGE_KEY_HOTKEY_SCHEME && (value === 'disabled' || value === 'mac' || value === 'pc')) {
        setHotkeyScheme(value);
      }
      if (key === STORAGE_KEY_CUSTOM_KEY_BINDINGS) {
        const incoming = parseCustomKeyBindingsStorageRecord(value);
        if (incoming) applyIncomingCustomKeyBindings(incoming);
      }
      if (key === STORAGE_KEY_HOTKEY_RECORDING && typeof value === 'boolean') {
        setIsHotkeyRecordingState(value);
      }
    };
    const unsubscribe = netcattyBridge.get()?.onSettingsChanged?.(({ key, value }) => {
      applySharedWindowSetting(key, value);
    });
    const onStorage = (event: StorageEvent) => {
      if (event.key !== null && event.newValue !== null) {
        applySharedWindowSetting(event.key, event.newValue);
      }
    };
    window.addEventListener('storage', onStorage);
    return () => {
      unsubscribe?.();
      window.removeEventListener('storage', onStorage);
    };
  }, [enableSettingsSync, applyIncomingWindowOpacity, applyIncomingCustomKeyBindings]);

  useEffect(() => {
    if (!enableSettingsSync) return;
    const bridge = netcattyBridge.get();
    if (!bridge?.onLanguageChanged) return;
    const unsubscribe = bridge.onLanguageChanged((language) => {
      if (typeof language !== 'string' || !language.length) return;
      const next = resolveSupportedLocale(language);
      applyIncomingUiLanguage(next as UILanguage);
    });
    return () => {
      try {
        unsubscribe?.();
      } catch {
        // ignore
      }
    };
  }, [enableSettingsSync, applyIncomingUiLanguage]);

  useEffect(() => {
    const bridge = netcattyBridge.get();
    let sawPushedSettings = false;

    const unsubscribe = bridge?.onAppLockSettingsChanged?.((next) => {
      sawPushedSettings = true;
      setAppLockSettingsState(next);
    }) ?? (() => {});

    void bridge?.getAppLockSettings?.().then((next) => {
      if (!next || sawPushedSettings) return;
      setAppLockSettingsState(next);
    }).catch(() => {});

    return () => {
      unsubscribe();
    };
  }, []);

  useSettingsStorageSync({
    enabled: enableSettingsSync,
    theme, lightUiThemeId, darkUiThemeId, accentMode, customAccent,
    customAccentVersion: customAccentRecord.version,
    customCSS, uiFontFamilyId, hotkeyScheme, uiLanguage,
    terminalThemeId, followAppTerminalTheme, terminalFontFamilyId, terminalFontSize,
    sftpDoubleClickBehavior, sftpAutoSync, sftpShowHiddenFiles,
    sftpUseCompressedUpload, sftpSkipUnchanged, sftpAutoOpenSidebar, sftpFollowTerminalCwd, sftpDefaultViewMode,
    showRecentHosts, hostClickBehavior, showOnlyUngroupedHostsInRoot, showSftpTab, showHostTreeSidebar, removeTopTabsDragArea, terminalSidePanelAutoOpen, terminalSidePanelAutoOpenTab, localShellSidePanelAutoOpen, localShellSidePanelAutoOpenTab, shellOnlyTabNumberShortcuts, showTabNumberBadges, disableTerminalFontZoom, restorePreviousSession, restoreTerminalCwd, startupLanding,
    editorWordWrap, sessionLogsEnabled, sessionLogsDir, sessionLogsFormat, sessionLogsTimestampsEnabled,
    remoteDesktopAutoRecord, remoteDesktopRecordingFps, remoteDesktopRecordingIncludeAudio, remoteDesktopRecordingMaxMb, remoteDesktopRecordingRetentionDays,
    sshDebugLogsEnabled, sshDeepLinkEnabled, jmsDeepLinkEnabled, jumpServerRdpLaunchMode, explorerContextMenuEnabled,
    globalHotkeyEnabled, autoUpdateEnabled, windowOpacity, windowBackgroundBlur, appIconVariant,
    setTheme: applyIncomingTheme,
    setLightUiThemeId: applyIncomingLightUiThemeId,
    setDarkUiThemeId: applyIncomingDarkUiThemeId,
    setAccentMode: applyIncomingAccentMode,
    applyIncomingCustomAccent,
    setCustomCSS: applyIncomingCustomCSS,
    setUiFontFamilyId: applyIncomingUiFontFamilyId,
    setHotkeyScheme,
    setUiLanguage: applyIncomingUiLanguage,
    setTerminalThemeId: applyIncomingTerminalThemeId,
    setTerminalThemeDarkId: applyIncomingTerminalThemeDarkId,
    setTerminalThemeLightId: applyIncomingTerminalThemeLightId,
    setFollowAppTerminalThemeState: applyIncomingFollowAppTerminalTheme,
    setTerminalFontFamilyId: applyIncomingTerminalFontFamilyId,
    setTerminalFontSize: applyIncomingTerminalFontSize,
    setSftpDoubleClickBehavior, setSftpAutoSync, setSftpShowHiddenFiles,
    setSftpUseCompressedUpload, setSftpSkipUnchanged, setSftpAutoOpenSidebar, setSftpFollowTerminalCwd, setSftpDefaultViewMode,
    setShowRecentHostsState, setHostClickBehaviorState, setShowOnlyUngroupedHostsInRootState, setShowSftpTabState, setShowHostTreeSidebarState, setRemoveTopTabsDragAreaState, setTerminalSidePanelAutoOpenState, setTerminalSidePanelAutoOpenTabState, setLocalShellSidePanelAutoOpenState, setLocalShellSidePanelAutoOpenTabState, setShellOnlyTabNumberShortcutsState, setShowTabNumberBadgesState, setDisableTerminalFontZoomState, setRestorePreviousSessionState, setRestoreTerminalCwdState, setStartupLandingState,
    setEditorWordWrapState, setSessionLogsEnabled, setSessionLogsDir, setSessionLogsFormat, setSessionLogsTimestampsEnabled,
    setRemoteDesktopAutoRecordState, setRemoteDesktopRecordingFpsState, setRemoteDesktopRecordingIncludeAudioState, setRemoteDesktopRecordingMaxMbState, setRemoteDesktopRecordingRetentionDaysState,
    setSshDebugLogsEnabled, setSshDeepLinkEnabledState: applyIncomingSshDeepLinkEnabled, setJmsDeepLinkEnabledState: applyIncomingJmsDeepLinkEnabled, setJumpServerRdpLaunchModeState, setExplorerContextMenuEnabledState: applyIncomingExplorerContextMenuEnabled,
    setGlobalHotkeyEnabled, setWindowOpacity: applyIncomingWindowOpacity, setWindowBackgroundBlur, setAppIconVariant, setAutoUpdateEnabled, setWorkspaceFocusStyleState,
    setSftpTransferConcurrencyState, setSshTransportIdleTtlMsState,
    applyIncomingCustomKeyBindings, mergeIncomingTerminalSettings,
  });

  useEffect(() => {
    const decision = shouldPersistAndBroadcastSettingChange(
      terminalThemeMutationSourceRef.current,
      persistMountedRef.current,
    );
    terminalThemeMutationSourceRef.current = decision.nextSource;
    if (decision.shouldPersist) {
      localStorageAdapter.writeString(STORAGE_KEY_TERM_THEME, terminalThemeId);
    }
    if (decision.shouldBroadcast) {
      notifySettingsChanged(STORAGE_KEY_TERM_THEME, terminalThemeId);
    }
  }, [terminalThemeId, notifySettingsChanged]);

  useEffect(() => {
    const decision = shouldPersistAndBroadcastSettingChange(
      followAppTerminalThemeMutationSourceRef.current,
      persistMountedRef.current,
    );
    followAppTerminalThemeMutationSourceRef.current = decision.nextSource;
    if (decision.shouldPersist) {
      localStorageAdapter.writeString(STORAGE_KEY_TERM_FOLLOW_APP_THEME, String(followAppTerminalTheme));
    }
    if (decision.shouldBroadcast) {
      notifySettingsChanged(STORAGE_KEY_TERM_FOLLOW_APP_THEME, String(followAppTerminalTheme));
    }
  }, [followAppTerminalTheme, notifySettingsChanged]);

  useEffect(() => {
    const decision = shouldPersistAndBroadcastSettingChange(
      terminalThemeDarkMutationSourceRef.current,
      persistMountedRef.current,
    );
    terminalThemeDarkMutationSourceRef.current = decision.nextSource;
    if (decision.shouldPersist) {
      localStorageAdapter.writeString(STORAGE_KEY_TERM_THEME_DARK, terminalThemeDarkId);
    }
    if (decision.shouldBroadcast) {
      notifySettingsChanged(STORAGE_KEY_TERM_THEME_DARK, terminalThemeDarkId);
    }
  }, [terminalThemeDarkId, notifySettingsChanged]);

  useEffect(() => {
    const decision = shouldPersistAndBroadcastSettingChange(
      terminalThemeLightMutationSourceRef.current,
      persistMountedRef.current,
    );
    terminalThemeLightMutationSourceRef.current = decision.nextSource;
    if (decision.shouldPersist) {
      localStorageAdapter.writeString(STORAGE_KEY_TERM_THEME_LIGHT, terminalThemeLightId);
    }
    if (decision.shouldBroadcast) {
      notifySettingsChanged(STORAGE_KEY_TERM_THEME_LIGHT, terminalThemeLightId);
    }
  }, [terminalThemeLightId, notifySettingsChanged]);

  useEffect(() => {
    const decision = shouldPersistAndBroadcastSettingChange(
      terminalFontFamilyMutationSourceRef.current,
      persistMountedRef.current,
    );
    terminalFontFamilyMutationSourceRef.current = decision.nextSource;
    if (decision.shouldPersist) {
      localStorageAdapter.writeString(STORAGE_KEY_TERM_FONT_FAMILY, terminalFontFamilyId);
    }
    if (decision.shouldBroadcast) {
      notifySettingsChanged(STORAGE_KEY_TERM_FONT_FAMILY, terminalFontFamilyId);
    }
  }, [terminalFontFamilyId, notifySettingsChanged]);

  useEffect(() => {
    const resolution = resolveAuthoritativeTerminalFontSizeStorage(
      terminalFontSizeRecordRef,
      localStorageAdapter.readString(STORAGE_KEY_TERM_FONT_SIZE),
    );
    // If another window already published a newer winner, adopt it instead of
    // displaying and broadcasting a local value that peers will reject.
    if (resolution.shouldAdopt) {
      terminalFontSizeMutationSourceRef.current = 'incoming';
      terminalFontSizeRecordRef.current = resolution.record;
      setTerminalFontSizeRecord(resolution.record);
      return;
    }
    if (resolution.shouldPersist) {
      localStorageAdapter.writeString(
        STORAGE_KEY_TERM_FONT_SIZE,
        resolution.serializedRecord,
      );
    }
    const decision = shouldBroadcastTerminalFontSizeChange(
      terminalFontSizeMutationSourceRef.current,
      persistMountedRef.current,
    );
    terminalFontSizeMutationSourceRef.current = decision.nextSource;
    if (!decision.shouldBroadcast) return;
    notifySettingsChanged(STORAGE_KEY_TERM_FONT_SIZE, resolution.record);
  }, [terminalFontSizeRecord, notifySettingsChanged]);

  useEffect(() => {
    localStorageAdapter.write(STORAGE_KEY_TERM_SETTINGS, terminalSettings);
    if (!persistMountedRef.current) return;
    const currentSignature = serializeTerminalSettings(terminalSettings);
    const hasPendingUnbroadcastLocalChanges =
      localTerminalSettingsVersionRef.current !== broadcastedLocalTerminalSettingsVersionRef.current;
    if (incomingTerminalSettingsSignatureRef.current === currentSignature && !hasPendingUnbroadcastLocalChanges) {
      incomingTerminalSettingsSignatureRef.current = null;
      return;
    }
    incomingTerminalSettingsSignatureRef.current = null;
    notifySettingsChanged(STORAGE_KEY_TERM_SETTINGS, terminalSettings);
    broadcastedLocalTerminalSettingsVersionRef.current = localTerminalSettingsVersionRef.current;
  }, [terminalSettings, notifySettingsChanged]);

  useEffect(() => {
    localStorageAdapter.writeString(STORAGE_KEY_HOTKEY_SCHEME, hotkeyScheme);
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_HOTKEY_SCHEME, hotkeyScheme);
  }, [hotkeyScheme, notifySettingsChanged]);

  useEffect(() => {
    const payload = serializeCustomKeyBindingsStorageRecord({
      version: customKeyBindingsVersionRef.current,
      origin: customKeyBindingsOriginRef.current,
      bindings: customKeyBindings,
    });
    if (localStorageAdapter.readString(STORAGE_KEY_CUSTOM_KEY_BINDINGS) !== payload) {
      localStorageAdapter.writeString(STORAGE_KEY_CUSTOM_KEY_BINDINGS, payload);
    }
    if (!persistMountedRef.current) return;
    if (customKeyBindingsMutationSourceRef.current === 'incoming') return;
    notifySettingsChanged(STORAGE_KEY_CUSTOM_KEY_BINDINGS, {
      version: customKeyBindingsVersionRef.current,
      origin: customKeyBindingsOriginRef.current,
      bindings: customKeyBindings,
    });
  }, [customKeyBindings, notifySettingsChanged]);

  const setIsHotkeyRecording = useCallback((isRecording: boolean) => {
    setIsHotkeyRecordingState(isRecording);
    notifySettingsChanged(STORAGE_KEY_HOTKEY_RECORDING, isRecording);
  }, [notifySettingsChanged]);

  const setShowRecentHosts = useCallback((enabled: boolean) => {
    setShowRecentHostsState(enabled);
    localStorageAdapter.writeBoolean(STORAGE_KEY_SHOW_RECENT_HOSTS, enabled);
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_SHOW_RECENT_HOSTS, enabled);
  }, [notifySettingsChanged]);

  const setHostClickBehavior = useCallback((behavior: HostClickBehavior) => {
    setHostClickBehaviorState(behavior);
    localStorageAdapter.writeString(STORAGE_KEY_HOST_CLICK_BEHAVIOR, behavior);
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_HOST_CLICK_BEHAVIOR, behavior);
  }, [notifySettingsChanged]);

  const setShowOnlyUngroupedHostsInRoot = useCallback((enabled: boolean) => {
    setShowOnlyUngroupedHostsInRootState(enabled);
    localStorageAdapter.writeBoolean(STORAGE_KEY_SHOW_ONLY_UNGROUPED_HOSTS_IN_ROOT, enabled);
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_SHOW_ONLY_UNGROUPED_HOSTS_IN_ROOT, enabled);
  }, [notifySettingsChanged]);

  const setShowSftpTab = useCallback((enabled: boolean) => {
    setShowSftpTabState(enabled);
    localStorageAdapter.writeBoolean(STORAGE_KEY_SHOW_SFTP_TAB, enabled);
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_SHOW_SFTP_TAB, enabled);
  }, [notifySettingsChanged]);

  const setShowHostTreeSidebar = useCallback((enabled: boolean) => {
    setShowHostTreeSidebarState(enabled);
    localStorageAdapter.writeBoolean(STORAGE_KEY_SHOW_HOST_TREE_SIDEBAR, enabled);
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_SHOW_HOST_TREE_SIDEBAR, enabled);
  }, [notifySettingsChanged]);

  const setRemoveTopTabsDragArea = useCallback((enabled: boolean) => {
    setRemoveTopTabsDragAreaState(enabled);
    localStorageAdapter.writeBoolean(STORAGE_KEY_REMOVE_TOP_TABS_DRAG_AREA, enabled);
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_REMOVE_TOP_TABS_DRAG_AREA, enabled);
  }, [notifySettingsChanged]);

  const setTerminalSidePanelAutoOpen = useCallback((enabled: boolean) => {
    setTerminalSidePanelAutoOpenState(enabled);
    localStorageAdapter.writeBoolean(STORAGE_KEY_TERMINAL_SIDE_PANEL_AUTO_OPEN, enabled);
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_TERMINAL_SIDE_PANEL_AUTO_OPEN, enabled);
  }, [notifySettingsChanged]);

  const setTerminalSidePanelAutoOpenTab = useCallback((tab: TerminalSidePanelAutoOpenTab) => {
    const next = isTerminalSidePanelAutoOpenTab(tab) ? tab : DEFAULT_TERMINAL_SIDE_PANEL_AUTO_OPEN_TAB;
    setTerminalSidePanelAutoOpenTabState(next);
    localStorageAdapter.writeString(STORAGE_KEY_TERMINAL_SIDE_PANEL_AUTO_OPEN_TAB, next);
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_TERMINAL_SIDE_PANEL_AUTO_OPEN_TAB, next);
  }, [notifySettingsChanged]);

  const setLocalShellSidePanelAutoOpen = useCallback((enabled: boolean) => {
    setLocalShellSidePanelAutoOpenState(enabled);
    localStorageAdapter.writeBoolean(STORAGE_KEY_LOCAL_SHELL_SIDE_PANEL_AUTO_OPEN, enabled);
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_LOCAL_SHELL_SIDE_PANEL_AUTO_OPEN, enabled);
  }, [notifySettingsChanged]);

  const setLocalShellSidePanelAutoOpenTab = useCallback((tab: TerminalSidePanelAutoOpenTab) => {
    const next = isTerminalSidePanelAutoOpenTab(tab) ? tab : 'scripts';
    setLocalShellSidePanelAutoOpenTabState(next);
    localStorageAdapter.writeString(STORAGE_KEY_LOCAL_SHELL_SIDE_PANEL_AUTO_OPEN_TAB, next);
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_LOCAL_SHELL_SIDE_PANEL_AUTO_OPEN_TAB, next);
  }, [notifySettingsChanged]);

  const setShellOnlyTabNumberShortcuts = useCallback((enabled: boolean) => {
    setShellOnlyTabNumberShortcutsState(enabled);
    localStorageAdapter.writeBoolean(STORAGE_KEY_SHELL_ONLY_TAB_NUMBER_SHORTCUTS, enabled);
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_SHELL_ONLY_TAB_NUMBER_SHORTCUTS, enabled);
  }, [notifySettingsChanged]);

  const setShowTabNumberBadges = useCallback((enabled: boolean) => {
    setShowTabNumberBadgesState(enabled);
    localStorageAdapter.writeBoolean(STORAGE_KEY_SHOW_TAB_NUMBER_BADGES, enabled);
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_SHOW_TAB_NUMBER_BADGES, enabled);
  }, [notifySettingsChanged]);

  const setDisableTerminalFontZoom = useCallback((enabled: boolean) => {
    setDisableTerminalFontZoomState(enabled);
    localStorageAdapter.writeBoolean(STORAGE_KEY_DISABLE_TERMINAL_FONT_ZOOM, enabled);
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_DISABLE_TERMINAL_FONT_ZOOM, enabled);
  }, [notifySettingsChanged]);

  const setRestorePreviousSession = useCallback((enabled: boolean) => {
    setRestorePreviousSessionState(enabled);
    localStorageAdapter.writeBoolean(STORAGE_KEY_RESTORE_PREVIOUS_SESSION, enabled);
    if (!enabled) {
      sessionRestoreStorage.clear();
    }
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_RESTORE_PREVIOUS_SESSION, enabled);
  }, [notifySettingsChanged]);

  const setRestoreTerminalCwd = useCallback((enabled: boolean) => {
    setRestoreTerminalCwdState(enabled);
    localStorageAdapter.writeBoolean(STORAGE_KEY_RESTORE_TERMINAL_CWD, enabled);
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_RESTORE_TERMINAL_CWD, enabled);
  }, [notifySettingsChanged]);

  const setStartupLanding = useCallback((landing: StartupLanding) => {
    setStartupLandingState(landing);
    localStorageAdapter.writeString(STORAGE_KEY_STARTUP_LANDING, landing);
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_STARTUP_LANDING, landing);
  }, [notifySettingsChanged]);

  // Apply and persist custom CSS
  useEffect(() => {
    applyCustomCssToDocument(customCSS);
    const decision = shouldPersistAndBroadcastSettingChange(
      customCssMutationSourceRef.current,
      persistMountedRef.current,
    );
    customCssMutationSourceRef.current = decision.nextSource;
    if (decision.shouldPersist) {
      localStorageAdapter.writeString(STORAGE_KEY_CUSTOM_CSS, customCSS);
    }
    if (decision.shouldBroadcast) {
      notifySettingsChanged(STORAGE_KEY_CUSTOM_CSS, customCSS);
    }
  }, [customCSS, notifySettingsChanged]);

  // Apply and persist device-local UI element sizing (excluded from cloud sync)
  useEffect(() => {
    applyUIElementSizingToDocument(uiElementSizing);
    const decision = shouldPersistAndBroadcastSettingChange(
      uiElementSizingMutationSourceRef.current,
      persistMountedRef.current,
    );
    uiElementSizingMutationSourceRef.current = decision.nextSource;
    if (decision.shouldPersist) {
      localStorageAdapter.write(STORAGE_KEY_UI_ELEMENT_SIZING, uiElementSizing);
    }
    if (decision.shouldBroadcast) {
      notifySettingsChanged(STORAGE_KEY_UI_ELEMENT_SIZING, uiElementSizing);
    }
  }, [uiElementSizing, notifySettingsChanged]);

  // Persist SFTP double-click behavior
  useEffect(() => {
    localStorageAdapter.writeString(STORAGE_KEY_SFTP_DOUBLE_CLICK_BEHAVIOR, sftpDoubleClickBehavior);
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_SFTP_DOUBLE_CLICK_BEHAVIOR, sftpDoubleClickBehavior);
  }, [sftpDoubleClickBehavior, notifySettingsChanged]);

  // Persist SFTP auto-sync setting
  useEffect(() => {
    localStorageAdapter.writeString(STORAGE_KEY_SFTP_AUTO_SYNC, sftpAutoSync ? 'true' : 'false');
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_SFTP_AUTO_SYNC, sftpAutoSync);
  }, [sftpAutoSync, notifySettingsChanged]);

  // Persist SFTP show hidden files setting
  useEffect(() => {
    localStorageAdapter.writeString(STORAGE_KEY_SFTP_SHOW_HIDDEN_FILES, sftpShowHiddenFiles ? 'true' : 'false');
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_SFTP_SHOW_HIDDEN_FILES, sftpShowHiddenFiles);
  }, [sftpShowHiddenFiles, notifySettingsChanged]);

  // Persist SFTP compressed upload setting
  useEffect(() => {
    localStorageAdapter.writeString(STORAGE_KEY_SFTP_USE_COMPRESSED_UPLOAD, sftpUseCompressedUpload ? 'true' : 'false');
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_SFTP_USE_COMPRESSED_UPLOAD, sftpUseCompressedUpload);
  }, [sftpUseCompressedUpload, notifySettingsChanged]);

  useEffect(() => {
    localStorageAdapter.writeBoolean(STORAGE_KEY_SFTP_SKIP_UNCHANGED, sftpSkipUnchanged);
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_SFTP_SKIP_UNCHANGED, sftpSkipUnchanged);
  }, [sftpSkipUnchanged, notifySettingsChanged]);

  // Persist SFTP auto-open sidebar setting
  useEffect(() => {
    localStorageAdapter.writeString(STORAGE_KEY_SFTP_AUTO_OPEN_SIDEBAR, sftpAutoOpenSidebar ? 'true' : 'false');
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_SFTP_AUTO_OPEN_SIDEBAR, sftpAutoOpenSidebar);
  }, [sftpAutoOpenSidebar, notifySettingsChanged]);

  // Persist SFTP follow terminal cwd setting
  useEffect(() => {
    localStorageAdapter.writeString(STORAGE_KEY_SFTP_FOLLOW_TERMINAL_CWD, sftpFollowTerminalCwd ? 'true' : 'false');
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_SFTP_FOLLOW_TERMINAL_CWD, sftpFollowTerminalCwd);
  }, [sftpFollowTerminalCwd, notifySettingsChanged]);

  // Persist SFTP default view mode
  useEffect(() => {
    localStorageAdapter.writeString(STORAGE_KEY_SFTP_DEFAULT_VIEW_MODE, sftpDefaultViewMode);
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_SFTP_DEFAULT_VIEW_MODE, sftpDefaultViewMode);
  }, [sftpDefaultViewMode, notifySettingsChanged]);

  // Persist Session Logs settings
  useEffect(() => {
    localStorageAdapter.writeString(STORAGE_KEY_SESSION_LOGS_ENABLED, sessionLogsEnabled ? 'true' : 'false');
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_SESSION_LOGS_ENABLED, sessionLogsEnabled);
  }, [sessionLogsEnabled, notifySettingsChanged]);

  useEffect(() => {
    localStorageAdapter.writeString(STORAGE_KEY_SESSION_LOGS_DIR, sessionLogsDir);
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_SESSION_LOGS_DIR, sessionLogsDir);
  }, [sessionLogsDir, notifySettingsChanged]);

  useEffect(() => {
    localStorageAdapter.writeString(STORAGE_KEY_SESSION_LOGS_FORMAT, sessionLogsFormat);
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_SESSION_LOGS_FORMAT, sessionLogsFormat);
  }, [sessionLogsFormat, notifySettingsChanged]);

  useEffect(() => {
    localStorageAdapter.writeString(STORAGE_KEY_SESSION_LOGS_TIMESTAMPS_ENABLED, sessionLogsTimestampsEnabled ? 'true' : 'false');
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_SESSION_LOGS_TIMESTAMPS_ENABLED, sessionLogsTimestampsEnabled);
  }, [sessionLogsTimestampsEnabled, notifySettingsChanged]);

  // Persist Remote Desktop Recordings settings (device-local)
  const setRemoteDesktopAutoRecord = useCallback((enabled: boolean) => {
    setRemoteDesktopAutoRecordState(Boolean(enabled));
  }, []);
  const setRemoteDesktopRecordingFps = useCallback((fps: RemoteDesktopRecordingFps) => {
    setRemoteDesktopRecordingFpsState(normalizeRemoteDesktopRecordingFps(fps));
  }, []);
  const setRemoteDesktopRecordingIncludeAudio = useCallback((enabled: boolean) => {
    setRemoteDesktopRecordingIncludeAudioState(Boolean(enabled));
  }, []);
  const setRemoteDesktopRecordingMaxMb = useCallback((maxMb: number) => {
    setRemoteDesktopRecordingMaxMbState(normalizeRemoteDesktopRecordingMaxMb(maxMb));
  }, []);
  const setRemoteDesktopRecordingRetentionDays = useCallback((days: number) => {
    setRemoteDesktopRecordingRetentionDaysState(normalizeRemoteDesktopRecordingRetentionDays(days));
  }, []);

  useEffect(() => {
    localStorageAdapter.writeString(STORAGE_KEY_REMOTE_DESKTOP_AUTO_RECORD, remoteDesktopAutoRecord ? 'true' : 'false');
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_REMOTE_DESKTOP_AUTO_RECORD, remoteDesktopAutoRecord);
  }, [remoteDesktopAutoRecord, notifySettingsChanged]);

  useEffect(() => {
    localStorageAdapter.writeString(STORAGE_KEY_REMOTE_DESKTOP_RECORDING_FPS, String(remoteDesktopRecordingFps));
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_REMOTE_DESKTOP_RECORDING_FPS, remoteDesktopRecordingFps);
  }, [remoteDesktopRecordingFps, notifySettingsChanged]);

  useEffect(() => {
    localStorageAdapter.writeString(
      STORAGE_KEY_REMOTE_DESKTOP_RECORDING_INCLUDE_AUDIO,
      remoteDesktopRecordingIncludeAudio ? 'true' : 'false',
    );
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_REMOTE_DESKTOP_RECORDING_INCLUDE_AUDIO, remoteDesktopRecordingIncludeAudio);
  }, [remoteDesktopRecordingIncludeAudio, notifySettingsChanged]);

  useEffect(() => {
    localStorageAdapter.writeString(STORAGE_KEY_REMOTE_DESKTOP_RECORDING_MAX_MB, String(remoteDesktopRecordingMaxMb));
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_REMOTE_DESKTOP_RECORDING_MAX_MB, remoteDesktopRecordingMaxMb);
  }, [remoteDesktopRecordingMaxMb, notifySettingsChanged]);

  useEffect(() => {
    localStorageAdapter.writeString(
      STORAGE_KEY_REMOTE_DESKTOP_RECORDING_RETENTION_DAYS,
      String(remoteDesktopRecordingRetentionDays),
    );
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_REMOTE_DESKTOP_RECORDING_RETENTION_DAYS, remoteDesktopRecordingRetentionDays);
  }, [remoteDesktopRecordingRetentionDays, notifySettingsChanged]);

  useEffect(() => {
    localStorageAdapter.writeString(STORAGE_KEY_SSH_DEBUG_LOGS_ENABLED, sshDebugLogsEnabled ? 'true' : 'false');
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_SSH_DEBUG_LOGS_ENABLED, sshDebugLogsEnabled);
  }, [sshDebugLogsEnabled, notifySettingsChanged]);

  useEffect(() => {
    sshDeepLinkEnabledRef.current = sshDeepLinkEnabled;
  }, [sshDeepLinkEnabled]);

  useEffect(() => {
    let cancelled = false;
    const requestIdAtStart = sshDeepLinkSetRequestIdRef.current;
    const bridge = netcattyBridge.get();
    if (!bridge?.getSshDeepLinkEnabled) return;
    void bridge.getSshDeepLinkEnabled().then((enabled) => {
      if (cancelled || typeof enabled !== 'boolean') return;
      if (sshDeepLinkSetRequestIdRef.current !== requestIdAtStart) return;
      sshDeepLinkMutationSourceRef.current = 'incoming';
      setSshDeepLinkEnabledState((prev) => (prev === enabled ? prev : enabled));
      localStorageAdapter.writeBoolean(STORAGE_KEY_SSH_DEEP_LINK_ENABLED, enabled);
    }).catch(() => {
      // The renderer can still use its cached setting when the bridge is unavailable.
    });
    return () => {
      cancelled = true;
    };
  }, []);

  const setSshDeepLinkEnabled = useCallback((enabled: boolean) => {
    const previous = sshDeepLinkEnabledRef.current;
    const requestId = sshDeepLinkSetRequestIdRef.current + 1;
    sshDeepLinkSetRequestIdRef.current = requestId;
    sshDeepLinkMutationSourceRef.current = 'local';
    setSshDeepLinkEnabledState(enabled);

    const bridge = netcattyBridge.get();
    if (!bridge?.setSshDeepLinkEnabled) return;
    void bridge.setSshDeepLinkEnabled(enabled).then((result) => {
      if (sshDeepLinkSetRequestIdRef.current !== requestId) return;
      const success = typeof result === 'object' ? result.success : result;
      if (success !== false) return;
      const finalEnabled = typeof result === 'object' && typeof result.enabled === 'boolean'
        ? result.enabled
        : previous;
      sshDeepLinkMutationSourceRef.current = 'incoming';
      setSshDeepLinkEnabledState(finalEnabled);
      localStorageAdapter.writeBoolean(STORAGE_KEY_SSH_DEEP_LINK_ENABLED, finalEnabled);
    }).catch(() => {
      if (sshDeepLinkSetRequestIdRef.current !== requestId) return;
      sshDeepLinkMutationSourceRef.current = 'incoming';
      setSshDeepLinkEnabledState(previous);
      localStorageAdapter.writeBoolean(STORAGE_KEY_SSH_DEEP_LINK_ENABLED, previous);
    });
  }, []);

  useEffect(() => {
    localStorageAdapter.writeBoolean(STORAGE_KEY_SSH_DEEP_LINK_ENABLED, sshDeepLinkEnabled);
    if (sshDeepLinkMutationSourceRef.current === 'incoming') {
      sshDeepLinkMutationSourceRef.current = 'local';
      return;
    }
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_SSH_DEEP_LINK_ENABLED, sshDeepLinkEnabled);
  }, [sshDeepLinkEnabled, notifySettingsChanged]);

  useEffect(() => {
    jmsDeepLinkEnabledRef.current = jmsDeepLinkEnabled;
  }, [jmsDeepLinkEnabled]);

  useEffect(() => {
    let cancelled = false;
    const requestIdAtStart = jmsDeepLinkSetRequestIdRef.current;
    const bridge = netcattyBridge.get();
    if (!bridge?.getJmsDeepLinkEnabled) return;
    void bridge.getJmsDeepLinkEnabled().then((enabled) => {
      if (cancelled || typeof enabled !== 'boolean') return;
      if (jmsDeepLinkSetRequestIdRef.current !== requestIdAtStart) return;
      jmsDeepLinkMutationSourceRef.current = 'incoming';
      setJmsDeepLinkEnabledState((prev) => (prev === enabled ? prev : enabled));
      localStorageAdapter.writeBoolean(STORAGE_KEY_JMS_DEEP_LINK_ENABLED, enabled);
    }).catch(() => {
      // The renderer can still use its cached setting when the bridge is unavailable.
    });
    return () => {
      cancelled = true;
    };
  }, []);

  const setJmsDeepLinkEnabled = useCallback((enabled: boolean) => {
    const previous = jmsDeepLinkEnabledRef.current;
    const requestId = jmsDeepLinkSetRequestIdRef.current + 1;
    jmsDeepLinkSetRequestIdRef.current = requestId;
    jmsDeepLinkMutationSourceRef.current = 'local';
    setJmsDeepLinkEnabledState(enabled);

    const bridge = netcattyBridge.get();
    if (!bridge?.setJmsDeepLinkEnabled) return;
    void bridge.setJmsDeepLinkEnabled(enabled).then((result) => {
      if (jmsDeepLinkSetRequestIdRef.current !== requestId) return;
      const success = typeof result === 'object' ? result.success : result;
      if (success !== false) return;
      const finalEnabled = typeof result === 'object' && typeof result.enabled === 'boolean'
        ? result.enabled
        : previous;
      jmsDeepLinkMutationSourceRef.current = 'incoming';
      setJmsDeepLinkEnabledState(finalEnabled);
      localStorageAdapter.writeBoolean(STORAGE_KEY_JMS_DEEP_LINK_ENABLED, finalEnabled);
    }).catch(() => {
      if (jmsDeepLinkSetRequestIdRef.current !== requestId) return;
      jmsDeepLinkMutationSourceRef.current = 'incoming';
      setJmsDeepLinkEnabledState(previous);
      localStorageAdapter.writeBoolean(STORAGE_KEY_JMS_DEEP_LINK_ENABLED, previous);
    });
  }, []);

  useEffect(() => {
    localStorageAdapter.writeBoolean(STORAGE_KEY_JMS_DEEP_LINK_ENABLED, jmsDeepLinkEnabled);
    if (jmsDeepLinkMutationSourceRef.current === 'incoming') {
      jmsDeepLinkMutationSourceRef.current = 'local';
      return;
    }
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_JMS_DEEP_LINK_ENABLED, jmsDeepLinkEnabled);
  }, [jmsDeepLinkEnabled, notifySettingsChanged]);

  const setJumpServerRdpLaunchMode = useCallback((mode: JumpServerRdpLaunchMode) => {
    if (!isJumpServerRdpLaunchMode(mode)) return;
    setJumpServerRdpLaunchModeState(mode);
  }, []);

  useEffect(() => {
    localStorageAdapter.writeString(STORAGE_KEY_JUMPSERVER_RDP_LAUNCH_MODE, jumpServerRdpLaunchMode);
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_JUMPSERVER_RDP_LAUNCH_MODE, jumpServerRdpLaunchMode);
  }, [jumpServerRdpLaunchMode, notifySettingsChanged]);

  useEffect(() => {
    explorerContextMenuEnabledRef.current = explorerContextMenuEnabled;
  }, [explorerContextMenuEnabled]);

  useEffect(() => {
    let cancelled = false;
    const requestIdAtStart = explorerContextMenuSetRequestIdRef.current;
    const bridge = netcattyBridge.get();
    if (!bridge?.getExplorerContextMenuEnabled) return;
    void bridge.getExplorerContextMenuEnabled().then((result) => {
      if (cancelled) return;
      if (explorerContextMenuSetRequestIdRef.current !== requestIdAtStart) return;
      const enabled = typeof result === 'object' && result
        ? result.enabled
        : result;
      const supported = typeof result === 'object' && result
        ? result.supported === true
        : false;
      setExplorerContextMenuSupported(supported);
      if (typeof enabled !== 'boolean') return;
      explorerContextMenuMutationSourceRef.current = 'incoming';
      setExplorerContextMenuEnabledState((prev) => (prev === enabled ? prev : enabled));
      localStorageAdapter.writeBoolean(STORAGE_KEY_EXPLORER_CONTEXT_MENU_ENABLED, enabled);
    }).catch(() => {
      // Keep the cached renderer value when the bridge is unavailable.
    });
    return () => {
      cancelled = true;
    };
  }, []);

  const setExplorerContextMenuEnabled = useCallback((enabled: boolean) => {
    const previous = explorerContextMenuEnabledRef.current;
    const requestId = explorerContextMenuSetRequestIdRef.current + 1;
    explorerContextMenuSetRequestIdRef.current = requestId;
    explorerContextMenuMutationSourceRef.current = 'local';
    setExplorerContextMenuEnabledState(enabled);

    const bridge = netcattyBridge.get();
    if (!bridge?.setExplorerContextMenuEnabled) return;
    void bridge.setExplorerContextMenuEnabled(enabled).then((result) => {
      if (explorerContextMenuSetRequestIdRef.current !== requestId) return;
      const success = typeof result === 'object' ? result.success : result;
      if (success !== false) return;
      const finalEnabled = typeof result === 'object' && typeof result.enabled === 'boolean'
        ? result.enabled
        : previous;
      explorerContextMenuMutationSourceRef.current = 'incoming';
      setExplorerContextMenuEnabledState(finalEnabled);
      localStorageAdapter.writeBoolean(STORAGE_KEY_EXPLORER_CONTEXT_MENU_ENABLED, finalEnabled);
    }).catch(() => {
      if (explorerContextMenuSetRequestIdRef.current !== requestId) return;
      explorerContextMenuMutationSourceRef.current = 'incoming';
      setExplorerContextMenuEnabledState(previous);
      localStorageAdapter.writeBoolean(STORAGE_KEY_EXPLORER_CONTEXT_MENU_ENABLED, previous);
    });
  }, []);

  useEffect(() => {
    localStorageAdapter.writeBoolean(STORAGE_KEY_EXPLORER_CONTEXT_MENU_ENABLED, explorerContextMenuEnabled);
    if (explorerContextMenuMutationSourceRef.current === 'incoming') {
      explorerContextMenuMutationSourceRef.current = 'local';
      return;
    }
    if (!persistMountedRef.current) return;
    notifySettingsChanged(STORAGE_KEY_EXPLORER_CONTEXT_MENU_ENABLED, explorerContextMenuEnabled);
  }, [explorerContextMenuEnabled, notifySettingsChanged]);

  useSystemSettingsEffects({
    enabled: enableSystemEffects,
    toggleWindowHotkey,
    globalHotkeyEnabled,
    closeToTray,
    showTrayIcon,
    autoLaunchEnabled,
    windowOpacityRecord,
    windowOpacityMutationSourceRef,
    windowBackgroundBlur,
    appIconVariant,
    autoUpdateEnabled,
    httpNetworkProxy,
    persistMountedRef,
    setHotkeyRegistrationError,
    setAutoUpdateEnabled,
    setAppIconVariant,
    setAutoLaunchEnabled,
    setAutoLaunchSupported,
    notifySettingsChanged,
  });

  // Mark persist effects mounted AFTER all persist useEffects so React runs
  // this last (declaration order). Cleanup clears the latch for remount.
  useEffect(() => {
    persistMountedRef.current = true;
    return () => {
      persistMountedRef.current = false;
    };
  }, []);

  // Get merged key bindings (defaults + custom overrides)
  const keyBindings = useMemo(
    () => resolveKeyBindings(DEFAULT_KEY_BINDINGS, customKeyBindings),
    [customKeyBindings],
  );

  // Update a single key binding
  const updateKeyBinding = useCallback((bindingId: string, scheme: 'mac' | 'pc', newKey: string) => {
    setCustomKeyBindings(prev => updateCustomKeyBindingRecord(prev, bindingId, scheme, newKey));
  }, [setCustomKeyBindings]);

  // Reset a key binding to default
  const resetKeyBinding = useCallback((bindingId: string, scheme?: 'mac' | 'pc') => {
    setCustomKeyBindings(prev => resetCustomKeyBinding(prev, bindingId, scheme));
  }, [setCustomKeyBindings]);

  // Add a secondary chord that triggers the same action as the default binding
  const addKeyBindingExtra = useCallback((bindingId: string, scheme: 'mac' | 'pc', newKey: string) => {
    setCustomKeyBindings(prev => addCustomKeyBindingExtra(prev, bindingId, scheme, newKey));
  }, [setCustomKeyBindings]);

  // Re-record an existing secondary chord
  const updateKeyBindingExtra = useCallback((bindingId: string, index: number, scheme: 'mac' | 'pc', newKey: string) => {
    setCustomKeyBindings(prev => updateCustomKeyBindingExtra(prev, bindingId, index, scheme, newKey));
  }, [setCustomKeyBindings]);

  // Remove a secondary chord
  const removeKeyBindingExtra = useCallback((bindingId: string, index: number) => {
    setCustomKeyBindings(prev => removeCustomKeyBindingExtra(prev, bindingId, index));
  }, [setCustomKeyBindings]);

  // Reset all key bindings to defaults
  const resetAllKeyBindings = useCallback(() => {
    setCustomKeyBindings({});
  }, [setCustomKeyBindings]);

  const updateSyncConfig = useCallback((config: SyncConfig | null) => {
    setSyncConfig(config);
    localStorageAdapter.write(STORAGE_KEY_SYNC, config);
  }, []);

  // Subscribe to custom theme changes so editing in-place triggers re-render
  const customThemes = useCustomThemes();

  const settledTerminalTheme = useMemo(() => resolveGlobalTerminalAppearance({
    userIntent: idleThemeUserIntent(),
    settings: {
      terminalThemeId,
      terminalThemeDarkId,
      terminalThemeLightId,
      followAppTerminalTheme,
      resolvedTheme,
      lightUiThemeId,
      darkUiThemeId,
      accentMode,
      customAccent,
    },
    customThemes,
  }).theme, [terminalThemeId, terminalThemeDarkId, terminalThemeLightId, customThemes,
      followAppTerminalTheme, resolvedTheme, lightUiThemeId, darkUiThemeId,
      accentMode, customAccent]);

  const currentTerminalTheme = settledTerminalTheme;

  const updateTerminalSetting = useCallback(<K extends keyof TerminalSettings>(
    key: K,
    value: TerminalSettings[K]
  ) => {
    setTerminalSettings(prev => ({ ...prev, [key]: value }));
  }, [setTerminalSettings]);

  const applyAppTheme = useCallback(() => {
    void pluginThemeRevision; // Invalidate the closure when host theme data changes.
    const tokens = getUiThemeById(resolvedTheme, resolvedTheme === 'dark' ? darkUiThemeId : lightUiThemeId).tokens;
    applyThemeTokens(theme, resolvedTheme, tokens, accentMode, customAccent);
  }, [theme, resolvedTheme, lightUiThemeId, darkUiThemeId, accentMode, customAccent, pluginThemeRevision]);

  const setEditorWordWrap = useCallback((enabled: boolean) => {
    setEditorWordWrapState(enabled);
    localStorageAdapter.writeString(STORAGE_KEY_EDITOR_WORD_WRAP, String(enabled));
    notifySettingsChanged(STORAGE_KEY_EDITOR_WORD_WRAP, enabled);
  }, [notifySettingsChanged]);

  // Main-window chrome subscribes to this slice instead of receiving the whole
  // settings object through the App domain bags. The store dedupes field by
  // field, so unrelated settings churn never notifies chrome consumers.
  useLayoutEffect(() => {
    publishSettingsChromeSnapshot({
      theme,
      resolvedTheme,
      lightUiThemeId,
      darkUiThemeId,
      uiLanguage,
      windowOpacity,
      showSftpTab,
      showHostTreeSidebar,
      removeTopTabsDragArea,
      showRecentHosts,
      hostClickBehavior,
      showOnlyUngroupedHostsInRoot,
      dynamicTabTitleMode: terminalSettings.dynamicTabTitleMode,
      disableTerminalFontZoom,
      hotkeyScheme,
      shellOnlyTabNumberShortcuts,
      showTabNumberBadges,
      restoreTerminalCwd,
      terminalSidePanelAutoOpen,
      terminalSidePanelAutoOpenTab,
      localShellSidePanelAutoOpen,
      localShellSidePanelAutoOpenTab,
    });
  }, [
    darkUiThemeId,
    disableTerminalFontZoom,
    hostClickBehavior,
    hotkeyScheme,
    lightUiThemeId,
    resolvedTheme,
    restoreTerminalCwd,
    shellOnlyTabNumberShortcuts,
    showHostTreeSidebar,
    removeTopTabsDragArea,
    showOnlyUngroupedHostsInRoot,
    showRecentHosts,
    showSftpTab,
    showTabNumberBadges,
    terminalSettings.dynamicTabTitleMode,
    terminalSidePanelAutoOpen,
    terminalSidePanelAutoOpenTab,
    theme,
    uiLanguage,
    windowOpacity,
    localShellSidePanelAutoOpen,
    localShellSidePanelAutoOpenTab,
  ]);

  useLayoutEffect(() => {
    registerSettingsChromeActions({ setTheme, setWindowOpacity });
    return () => {
      registerSettingsChromeActions(null);
    };
  }, [setTheme, setWindowOpacity]);

  // TerminalHost / terminal domain bags subscribe here instead of receiving
  // settings through the App mega-subscriber.
  useLayoutEffect(() => {
    publishTerminalSettingsSnapshot({
      terminalThemeId,
      terminalThemeDarkId,
      terminalThemeLightId,
      followAppTerminalTheme,
      terminalFontFamilyId,
      terminalFontSize,
      terminalSettings,
      hotkeyScheme,
      keyBindings,
      isHotkeyRecording,
      sftpDoubleClickBehavior,
      sftpAutoSync,
      sftpShowHiddenFiles,
      sftpUseCompressedUpload,
      sftpAutoOpenSidebar,
      sftpFollowTerminalCwd,
      sftpDefaultViewMode,
      editorWordWrap,
      sessionLogsEnabled,
      sessionLogsDir,
      sessionLogsFormat,
      sessionLogsTimestampsEnabled,
      sshDebugLogsEnabled,
    });
  }, [
    editorWordWrap,
    followAppTerminalTheme,
    hotkeyScheme,
    isHotkeyRecording,
    keyBindings,
    sessionLogsDir,
    sessionLogsEnabled,
    sessionLogsFormat,
    sessionLogsTimestampsEnabled,
    sftpAutoOpenSidebar,
    sftpAutoSync,
    sftpDefaultViewMode,
    sftpDoubleClickBehavior,
    sftpFollowTerminalCwd,
    sftpShowHiddenFiles,
    sftpUseCompressedUpload,
    sshDebugLogsEnabled,
    terminalFontFamilyId,
    terminalFontSize,
    terminalSettings,
    terminalThemeDarkId,
    terminalThemeId,
    terminalThemeLightId,
  ]);

  useLayoutEffect(() => {
    registerTerminalSettingsActions({
      setTerminalThemeId,
      setTerminalThemeDarkId,
      setTerminalThemeLightId,
      setFollowAppTerminalTheme,
      setTerminalFontFamilyId,
      setTerminalFontSize,
      updateTerminalSetting,
      setSftpFollowTerminalCwd,
      setEditorWordWrap,
      applyAppTheme,
    });
    return () => {
      registerTerminalSettingsActions(null);
    };
  }, [
    applyAppTheme,
    setEditorWordWrap,
    setFollowAppTerminalTheme,
    setSftpFollowTerminalCwd,
    setTerminalFontFamilyId,
    setTerminalFontSize,
    setTerminalThemeDarkId,
    setTerminalThemeId,
    setTerminalThemeLightId,
    updateTerminalSetting,
  ]);

  return {
    theme,
    setTheme,
    resolvedTheme,
    lightUiThemeId,
    setLightUiThemeId,
    darkUiThemeId,
    setDarkUiThemeId,
    accentMode,
    setAccentMode,
    customAccent,
    setCustomAccent,
    uiFontFamilyId,
    setUiFontFamilyId,
    syncConfig,
    updateSyncConfig,
    uiLanguage,
    setUiLanguage,
    appLockSettings,
    setAppLockTimeoutMinutes,
    requestAppLockEnable,
    requestAppLockDisable,
    requestAppLockPasswordChange,
    setAppLockSystemUnlockEnabled,
    terminalThemeId,
    setTerminalThemeId,
    followAppTerminalTheme,
    setFollowAppTerminalTheme,
    terminalThemeDarkId,
    setTerminalThemeDarkId,
    terminalThemeLightId,
    setTerminalThemeLightId,
    currentTerminalTheme,
    terminalFontFamilyId,
    setTerminalFontFamilyId,
    terminalFontSize,
    setTerminalFontSize,
    terminalSettings,
    setTerminalSettings,
    updateTerminalSetting,
    hotkeyScheme,
    setHotkeyScheme,
    keyBindings,
    customKeyBindings,
    updateKeyBinding,
    updateKeyBindingExtra,
    addKeyBindingExtra,
    removeKeyBindingExtra,
    resetKeyBinding,
    resetAllKeyBindings,
    isHotkeyRecording,
    setIsHotkeyRecording,
    customCSS,
    setCustomCSS,
    sftpDoubleClickBehavior,
    setSftpDoubleClickBehavior,
    sftpAutoSync,
    setSftpAutoSync,
    sftpShowHiddenFiles,
    setSftpShowHiddenFiles,
    sftpUseCompressedUpload,
    setSftpUseCompressedUpload,
    sftpSkipUnchanged,
    setSftpSkipUnchanged,
    sftpAutoOpenSidebar,
    setSftpAutoOpenSidebar,
    sftpFollowTerminalCwd,
    setSftpFollowTerminalCwd,
    sftpDefaultViewMode,
    setSftpDefaultViewMode,
    showRecentHosts,
    setShowRecentHosts,
    hostClickBehavior,
    setHostClickBehavior,
    showOnlyUngroupedHostsInRoot,
    setShowOnlyUngroupedHostsInRoot,
    showSftpTab,
    setShowSftpTab,
    showHostTreeSidebar,
    setShowHostTreeSidebar,
    removeTopTabsDragArea,
    setRemoveTopTabsDragArea,
    terminalSidePanelAutoOpen,
    setTerminalSidePanelAutoOpen,
    terminalSidePanelAutoOpenTab,
    setTerminalSidePanelAutoOpenTab,
    localShellSidePanelAutoOpen,
    setLocalShellSidePanelAutoOpen,
    localShellSidePanelAutoOpenTab,
    setLocalShellSidePanelAutoOpenTab,
    shellOnlyTabNumberShortcuts,
    setShellOnlyTabNumberShortcuts,
    showTabNumberBadges,
    setShowTabNumberBadges,
    disableTerminalFontZoom,
    setDisableTerminalFontZoom,
    restorePreviousSession,
    setRestorePreviousSession,
    restoreTerminalCwd,
    setRestoreTerminalCwd,
    startupLanding,
    setStartupLanding,
    sftpTransferConcurrency,
    setSftpTransferConcurrency,
    sshTransportIdleTtlMs,
    setSshTransportIdleTtlMs,
    // Editor Settings
    editorWordWrap,
    setEditorWordWrap,
    // Session Logs
    sessionLogsEnabled,
    setSessionLogsEnabled,
    sessionLogsDir,
    setSessionLogsDir,
    sessionLogsFormat,
    setSessionLogsFormat,
    sessionLogsTimestampsEnabled,
    setSessionLogsTimestampsEnabled,
    // Remote Desktop Recordings
    remoteDesktopAutoRecord,
    setRemoteDesktopAutoRecord,
    remoteDesktopRecordingFps,
    setRemoteDesktopRecordingFps,
    remoteDesktopRecordingIncludeAudio,
    setRemoteDesktopRecordingIncludeAudio,
    remoteDesktopRecordingMaxMb,
    setRemoteDesktopRecordingMaxMb,
    remoteDesktopRecordingRetentionDays,
    setRemoteDesktopRecordingRetentionDays,
    sshDebugLogsEnabled,
    setSshDebugLogsEnabled,
    sshDeepLinkEnabled,
    setSshDeepLinkEnabled,
    jmsDeepLinkEnabled,
    setJmsDeepLinkEnabled,
    jumpServerRdpLaunchMode,
    setJumpServerRdpLaunchMode,
    explorerContextMenuEnabled,
    setExplorerContextMenuEnabled,
    explorerContextMenuSupported,
    // Global Toggle Window (Quake Mode)
    toggleWindowHotkey,
    setToggleWindowHotkey,
    closeToTray,
    setCloseToTray,
    showTrayIcon,
    setShowTrayIcon,
    autoLaunchEnabled,
    setAutoLaunchEnabled,
    autoLaunchSupported,
    httpNetworkProxy,
    setHttpNetworkProxy,
    globalDefaultProxyProfileId,
    setGlobalDefaultProxyProfileId,
    autoUpdateEnabled,
    setAutoUpdateEnabled,
    hotkeyRegistrationError,
    globalHotkeyEnabled,
    setGlobalHotkeyEnabled,
    windowOpacity,
    setWindowOpacity,
    toggleWindowOpacity,
    windowBackgroundBlur,
    setWindowBackgroundBlur,
    appIconVariant,
    setAppIconVariant,
    rehydrateAllFromStorage,
    applyAppTheme,
    workspaceFocusStyle,
    setWorkspaceFocusStyle,
    uiElementSizing,
    setUiElementSizing,
    // Opaque version that changes when any synced setting changes, used by useAutoSync.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    settingsVersion: useMemo(() => Math.random(), [
      theme, lightUiThemeId, darkUiThemeId, accentMode,
      uiFontFamilyId, uiLanguage, customCSS,
      terminalThemeId, terminalFontFamilyId, terminalFontSize, terminalSettings,
      customKeyBindings, editorWordWrap,
      sftpDoubleClickBehavior, sftpAutoSync, sftpShowHiddenFiles, sftpUseCompressedUpload, sftpSkipUnchanged, sftpAutoOpenSidebar, sftpFollowTerminalCwd, sftpDefaultViewMode,
      showRecentHosts, hostClickBehavior, showOnlyUngroupedHostsInRoot, showSftpTab, showHostTreeSidebar, terminalSidePanelAutoOpen, terminalSidePanelAutoOpenTab, localShellSidePanelAutoOpen, localShellSidePanelAutoOpenTab, shellOnlyTabNumberShortcuts, showTabNumberBadges, disableTerminalFontZoom, globalDefaultProxyProfileId,
      customThemes, workspaceFocusStyle, sessionLogsTimestampsEnabled, sshDebugLogsEnabled, sshDeepLinkEnabled, jmsDeepLinkEnabled, jumpServerRdpLaunchMode, explorerContextMenuEnabled,
    ]),
  };
};

import { useSyncExternalStore } from 'react';
import {
  DEFAULT_TERMINAL_BACKGROUND_IMAGE_SETTINGS,
  TERMINAL_BACKGROUND_IMAGE_MAX_DIMENSION,
  normalizeTerminalBackgroundImageBlur,
  normalizeTerminalBackgroundImageOpacity,
  normalizeTerminalBackgroundImageSettings,
  type TerminalBackgroundImageTarget,
  type TerminalBackgroundImageFitMode,
  type TerminalBackgroundImageSettings,
} from '../../domain/terminalBackgroundImage';
import { STORAGE_KEY_TERM_BACKGROUND_IMAGE } from '../../infrastructure/config/storageKeys';
import { localStorageAdapter } from '../../infrastructure/persistence/localStorageAdapter';

export type TerminalBackgroundImageStatus = 'idle' | 'loading' | 'ready' | 'missing' | 'error';

export type TerminalBackgroundImageErrorCode =
  | 'unsupported'
  | 'too_large'
  | 'unsupported_format'
  | 'decode_failed'
  | 'save_failed'
  | 'load_failed'
  | 'unknown';

export interface TerminalBackgroundImageState extends TerminalBackgroundImageSettings {
  dataUrl: string | null;
  status: TerminalBackgroundImageStatus;
  error?: TerminalBackgroundImageErrorCode;
}

export type TerminalBackgroundImageActionResult = {
  ok: boolean;
  cancelled?: boolean;
  error?: TerminalBackgroundImageErrorCode;
};

type TerminalBackgroundImageSelection = {
  dataUrl: string;
};

type TerminalBackgroundBridge = {
  terminalBackgroundSelectImage?: (title?: string) => Promise<TerminalBackgroundImageSelection | null>;
  terminalBackgroundSaveImage?: (payload: {
    dataUrl: string;
    previousFileName?: string | null;
  }) => Promise<{ fileName: string } | null>;
  terminalBackgroundLoadImage?: (fileName: string) => Promise<
    | { status: 'ready'; dataUrl: string }
    | { status: 'missing' }
    | { status: 'error'; error?: string }
  >;
  terminalBackgroundClearImage?: (fileName: string) => Promise<{ success: boolean }>;
  notifySettingsChanged?: (payload: { key: string; value: unknown }) => void;
  onSettingsChanged?: (cb: (payload: { key: string; value: unknown }) => void) => () => void;
};

const getBridge = (): TerminalBackgroundBridge | undefined => {
  if (typeof window === 'undefined') return undefined;
  return (window as unknown as { netcatty?: TerminalBackgroundBridge }).netcatty;
};

const hasLocalStorage = (): boolean => {
  try {
    return typeof (globalThis as { localStorage?: unknown }).localStorage !== 'undefined';
  } catch {
    return false;
  }
};

const readStoredSettings = (): TerminalBackgroundImageSettings => {
  if (!hasLocalStorage()) return { ...DEFAULT_TERMINAL_BACKGROUND_IMAGE_SETTINGS };
  return normalizeTerminalBackgroundImageSettings(
    localStorageAdapter.read<unknown>(STORAGE_KEY_TERM_BACKGROUND_IMAGE),
  );
};

const toErrorCode = (error: unknown): TerminalBackgroundImageErrorCode => {
  const message = error instanceof Error ? error.message : String(error ?? '');
  if (message.includes('too_large')) return 'too_large';
  if (message.includes('unsupported_format')) return 'unsupported_format';
  if (message.includes('decode_failed')) return 'decode_failed';
  if (message.includes('save_failed')) return 'save_failed';
  if (message.includes('unsupported')) return 'unsupported';
  return 'unknown';
};

const loadImageElement = (dataUrl: string): Promise<HTMLImageElement> =>
  new Promise((resolve, reject) => {
    const image = new Image();
    image.onload = () => resolve(image);
    image.onerror = () => reject(new Error('decode_failed'));
    image.src = dataUrl;
  });

const prepareImage = async (
  selection: TerminalBackgroundImageSelection,
): Promise<TerminalBackgroundImageSelection> => {
  if (typeof Image === 'undefined' || typeof document === 'undefined') return selection;

  const image = await loadImageElement(selection.dataUrl);
  const longestSide = Math.max(image.naturalWidth, image.naturalHeight);
  if (!Number.isFinite(longestSide) || longestSide <= TERMINAL_BACKGROUND_IMAGE_MAX_DIMENSION) {
    return selection;
  }

  const scale = TERMINAL_BACKGROUND_IMAGE_MAX_DIMENSION / longestSide;
  const canvas = document.createElement('canvas');
  canvas.width = Math.max(1, Math.round(image.naturalWidth * scale));
  canvas.height = Math.max(1, Math.round(image.naturalHeight * scale));
  const context = canvas.getContext('2d');
  if (!context) return selection;

  context.drawImage(image, 0, 0, canvas.width, canvas.height);
  const resized = canvas.toDataURL('image/webp', 0.9);
  if (!resized.startsWith('data:image/webp')) return selection;
  return {
    dataUrl: resized,
  };
};

export class TerminalBackgroundImageStore {
  private state: TerminalBackgroundImageState = {
    ...DEFAULT_TERMINAL_BACKGROUND_IMAGE_SETTINGS,
    dataUrl: null,
    status: 'idle',
  };
  private listeners = new Set<() => void>();
  private loaded = false;
  private loadGeneration = 0;
  private broadcastTimer: ReturnType<typeof setTimeout> | null = null;

  constructor() {
    this.state = {
      ...this.state,
      ...readStoredSettings(),
    };
    this.setupCrossWindowSync();
  }

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    this.ensureLoaded();
    return () => {
      this.listeners.delete(listener);
    };
  };

  getSnapshot = (): TerminalBackgroundImageState => this.state;

  ensureLoaded = (): void => {
    if (this.loaded) return;
    this.loaded = true;
    if (this.state.fileName) void this.refreshImage();
  };

  loadFromStorage = (): void => {
    const next = readStoredSettings();
    const fileNameChanged = next.fileName !== this.state.fileName;
    const shouldResetImage = fileNameChanged
      || (!next.fileName && Boolean(this.state.dataUrl));

    if (fileNameChanged) {
      this.loadGeneration += 1;
    }

    this.state = {
      ...this.state,
      ...next,
      ...(shouldResetImage
        ? {
            dataUrl: null,
            status: next.fileName ? 'loading' : 'idle',
            error: undefined,
          }
        : {}),
    };
    this.notify();

    if (fileNameChanged && next.fileName) {
      void this.refreshImage();
    }
  };

  refreshImage = async (): Promise<void> => {
    const fileName = this.state.fileName;
    const generation = ++this.loadGeneration;
    if (!fileName) {
      this.setState({ dataUrl: null, status: 'idle', error: undefined });
      return;
    }

    const bridge = getBridge();
    if (!bridge?.terminalBackgroundLoadImage) {
      this.setState({ dataUrl: null, status: 'error', error: 'unsupported' });
      return;
    }

    this.setState({ status: 'loading', error: undefined });
    try {
      const result = await bridge.terminalBackgroundLoadImage(fileName);
      if (generation !== this.loadGeneration) return;
      if (result.status === 'ready') {
        this.setState({ dataUrl: result.dataUrl, status: 'ready', error: undefined });
      } else if (result.status === 'missing') {
        this.setState({ dataUrl: null, status: 'missing', error: undefined });
      } else {
        this.setState({ dataUrl: null, status: 'error', error: 'load_failed' });
      }
    } catch {
      if (generation === this.loadGeneration) {
        this.setState({ dataUrl: null, status: 'error', error: 'load_failed' });
      }
    }
  };

  selectImage = async (title?: string): Promise<TerminalBackgroundImageActionResult> => {
    const bridge = getBridge();
    if (!bridge?.terminalBackgroundSelectImage || !bridge.terminalBackgroundSaveImage) {
      this.setState({ error: 'unsupported' });
      return { ok: false, error: 'unsupported' };
    }

    const previousStatus = this.state.status;
    const previousDataUrl = this.state.dataUrl;
    this.setState({ status: 'loading', error: undefined });

    try {
      const selection = await bridge.terminalBackgroundSelectImage(title);
      if (!selection) {
        this.setState({ status: previousDataUrl ? 'ready' : previousStatus });
        return { ok: false, cancelled: true };
      }

      const prepared = await prepareImage(selection);
      const previousFileName = this.state.fileName;
      const saved = await bridge.terminalBackgroundSaveImage({
        dataUrl: prepared.dataUrl,
        previousFileName: null,
      });
      if (!saved) throw new Error('save_failed');

      const persisted = this.persistSettings({
        ...this.getPersistedSettings(),
        enabled: true,
        fileName: saved.fileName,
      });
      if (!persisted) {
        const clearImage = bridge.terminalBackgroundClearImage;
        if (clearImage) await clearImage(saved.fileName).catch(() => {});
        throw new Error('save_failed');
      }

      this.commitSettings({
        enabled: true,
        fileName: saved.fileName,
        dataUrl: prepared.dataUrl,
        status: 'ready',
        error: undefined,
      });
      const clearImage = bridge.terminalBackgroundClearImage;
      if (clearImage && previousFileName && previousFileName !== saved.fileName) {
        void clearImage(previousFileName).catch(() => {});
      }
      return { ok: true };
    } catch (error) {
      const code = toErrorCode(error);
      this.setState({
        status: previousDataUrl ? 'ready' : 'error',
        error: code,
      });
      return { ok: false, error: code };
    }
  };

  removeImage = async (): Promise<void> => {
    const fileName = this.state.fileName;
    const bridge = getBridge();
    this.setState({ status: 'loading', error: undefined });

    if (fileName && bridge?.terminalBackgroundClearImage) {
      try {
        await bridge.terminalBackgroundClearImage(fileName);
      } catch {
        // The settings still clear; a leftover file is harmless.
      }
    }

    this.commitSettings({
      enabled: false,
      fileName: null,
      dataUrl: null,
      status: 'idle',
      error: undefined,
    });
  };

  setEnabled = (enabled: boolean): void => {
    if (enabled && !this.state.fileName) return;
    if (this.state.enabled === enabled) return;
    this.commitSettings({ enabled });
    if (enabled && !this.state.dataUrl && this.state.status !== 'loading') {
      void this.refreshImage();
    }
  };

  setOpacity = (value: number): void => {
    const opacity = normalizeTerminalBackgroundImageOpacity(value);
    if (this.state.opacity === opacity) return;
    this.commitSettings({ opacity });
  };

  setBlurPx = (value: number): void => {
    const blurPx = normalizeTerminalBackgroundImageBlur(value);
    if (this.state.blurPx === blurPx) return;
    this.commitSettings({ blurPx });
  };

  setFitMode = (fitMode: TerminalBackgroundImageFitMode): void => {
    if (this.state.fitMode === fitMode) return;
    this.commitSettings({ fitMode });
  };

  setApplyTo = (applyTo: TerminalBackgroundImageTarget): void => {
    if (this.state.applyTo === applyTo) return;
    this.commitSettings({ applyTo });
  };

  private setState = (patch: Partial<TerminalBackgroundImageState>): void => {
    this.state = { ...this.state, ...patch };
    this.notify();
  };

  private commitSettings = (patch: Partial<TerminalBackgroundImageState>): void => {
    this.state = { ...this.state, ...patch };
    this.persist();
    this.broadcastSoon();
    this.notify();
  };

  private notify = (): void => {
    this.listeners.forEach((listener) => listener());
  };

  private getPersistedSettings = (): TerminalBackgroundImageSettings => ({
    enabled: this.state.enabled,
    fileName: this.state.fileName,
    opacity: this.state.opacity,
    blurPx: this.state.blurPx,
    fitMode: this.state.fitMode,
    applyTo: this.state.applyTo,
  });

  private persist = (): boolean => this.persistSettings(this.getPersistedSettings());

  private persistSettings = (settings: TerminalBackgroundImageSettings): boolean => {
    if (!hasLocalStorage()) return true;
    try {
      return localStorageAdapter.write(STORAGE_KEY_TERM_BACKGROUND_IMAGE, settings);
    } catch {
      return false;
    }
  };

  private broadcastSoon = (): void => {
    if (this.broadcastTimer) return;
    this.broadcastTimer = setTimeout(() => {
      this.broadcastTimer = null;
      getBridge()?.notifySettingsChanged?.({
        key: STORAGE_KEY_TERM_BACKGROUND_IMAGE,
        value: this.getPersistedSettings(),
      });
    }, 120);
  };

  private setupCrossWindowSync = (): void => {
    try {
      getBridge()?.onSettingsChanged?.((payload) => {
        if (payload.key === STORAGE_KEY_TERM_BACKGROUND_IMAGE) {
          this.loadFromStorage();
        }
      });
    } catch {
      // Not in Electron, or the bridge is unavailable.
    }
  };
}

export const terminalBackgroundImageStore = new TerminalBackgroundImageStore();

export const getTerminalBackgroundImageState = (): TerminalBackgroundImageState =>
  terminalBackgroundImageStore.getSnapshot();

export const useTerminalBackgroundImage = (): TerminalBackgroundImageState =>
  useSyncExternalStore(
    terminalBackgroundImageStore.subscribe,
    terminalBackgroundImageStore.getSnapshot,
    terminalBackgroundImageStore.getSnapshot,
  );

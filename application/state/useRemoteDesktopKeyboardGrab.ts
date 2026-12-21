import { useCallback, useEffect, useRef, useState, type RefObject } from 'react';
import { getRemoteDesktopBridge } from './useSessionState';
import {
  reduceRemoteDesktopKeyboardGrabChanged,
  type RemoteDesktopKeyboardGrabState,
} from './remoteDesktopKeyboardGrab';

export function useRemoteDesktopKeyboardGrab(
  canvas: RefObject<{ releaseAllInputs: () => void } | null>,
  available: boolean,
) {
  const [state, setState] = useState<RemoteDesktopKeyboardGrabState>('local');
  const current = useRef(state);
  const generation = useRef(0);

  const changeState = useCallback((next: RemoteDesktopKeyboardGrabState) => {
    generation.current++;
    current.current = next;
    setState(next);
  }, []);

  const acquire = useCallback(async () => {
    const bridge = getRemoteDesktopBridge();
    if (!available || !bridge || document.visibilityState === 'hidden') return;
    changeState('remote');
    const request = generation.current;
    const result = await bridge.setKeyboardGrab(true).catch(() => null);
    if (generation.current !== request || (result?.success && result.active)) return;
    canvas.current?.releaseAllInputs();
    changeState('local');
  }, [available, canvas, changeState]);

  const releaseKeyboardGrab = useCallback(() => {
    canvas.current?.releaseAllInputs();
    // Another session in this window may own the keyboard.
    if (current.current === 'local') return;
    changeState('local');
    void getRemoteDesktopBridge()?.setKeyboardGrab(false).catch(() => {});
  }, [canvas, changeState]);

  const handleToggleKeyboardGrab = useCallback(() => {
    if (current.current === 'local') void acquire();
    else releaseKeyboardGrab();
  }, [acquire, releaseKeyboardGrab]);

  useEffect(() => {
    const bridge = getRemoteDesktopBridge();
    return bridge?.onKeyboardGrabChanged?.((payload) => {
      const next = reduceRemoteDesktopKeyboardGrabChanged(current.current, payload);
      if (next === current.current) return;
      canvas.current?.releaseAllInputs();
      changeState(next);
    });
  }, [canvas, changeState]);

  useEffect(() => {
    if (!available) {
      if (current.current !== 'local') releaseKeyboardGrab();
      return;
    }
    if (typeof window === 'undefined') return;
    const restore = () => {
      if (current.current === 'suspended') void acquire();
    };
    const onVisibilityChange = () => {
      if (document.hasFocus()) restore();
    };
    window.addEventListener('focus', restore);
    document.addEventListener('visibilitychange', onVisibilityChange);
    return () => {
      window.removeEventListener('focus', restore);
      document.removeEventListener('visibilitychange', onVisibilityChange);
    };
  }, [acquire, available, releaseKeyboardGrab]);

  useEffect(() => () => {
    generation.current++;
    if (current.current !== 'local') {
      void getRemoteDesktopBridge()?.setKeyboardGrab(false).catch(() => {});
    }
  }, []);

  return {
    keyboardGrabActive: available && state === 'remote',
    keyboardGrabDesired: available && state !== 'local',
    handleToggleKeyboardGrab,
    releaseKeyboardGrab,
  };
}

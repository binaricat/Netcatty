import type { RemoteDesktopKeyboardGrabChangedEvent } from './remoteDesktopHelpers';

/** 短暂失焦只暂停接管，隐藏、断开或主动释放都切回本地。 */
export type RemoteDesktopKeyboardGrabState = 'local' | 'remote' | 'suspended';

export function reduceRemoteDesktopKeyboardGrabChanged(
  current: RemoteDesktopKeyboardGrabState,
  payload: RemoteDesktopKeyboardGrabChangedEvent | null | undefined,
): RemoteDesktopKeyboardGrabState {
  if (!payload || payload.active) {
    return current;
  }
  if (payload.reason === 'blur') {
    return current === 'remote' ? 'suspended' : current;
  }
  return 'local';
}

export function canGrabRemoteDesktopKeyboard(params: {
  isVisible: boolean;
  isFocused: boolean;
  status: 'connecting' | 'connected' | 'disconnected';
  viewOnly: boolean;
}): boolean {
  return params.isVisible && params.isFocused && params.status === 'connected' && !params.viewOnly;
}

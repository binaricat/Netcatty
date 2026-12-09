export interface FocusableElementLike {
  focus: (options?: { preventScroll?: boolean }) => void;
  blur?: () => void;
}

export interface ImeTextareaLike extends FocusableElementLike {
  value: string;
}

export interface ContainerNodeLike<TNode = Node> {
  contains: (node: TNode | null) => boolean;
}

export function focusRemoteDesktopInput(params: {
  keyboardGrabActive: boolean;
  canvas: FocusableElementLike | null | undefined;
  imeInput: FocusableElementLike | null | undefined;
}): 'canvas' | 'ime' | null {
  const { keyboardGrabActive, canvas, imeInput } = params;
  if (keyboardGrabActive) {
    if (!canvas) return null;
    canvas.focus({ preventScroll: true });
    return 'canvas';
  }
  if (!imeInput) return null;
  imeInput.focus({ preventScroll: true });
  return 'ime';
}

export function redirectRemoteDesktopFocus(params: {
  source: 'canvas' | 'ime';
  keyboardGrabActive: boolean;
  canvas: FocusableElementLike | null | undefined;
  imeInput: FocusableElementLike | null | undefined;
}): boolean {
  const { source, keyboardGrabActive, canvas, imeInput } = params;
  if (source === 'canvas' && !keyboardGrabActive) {
    if (!imeInput) return false;
    imeInput.focus({ preventScroll: true });
    return true;
  }
  if (source === 'ime' && keyboardGrabActive) {
    if (!canvas) return false;
    canvas.focus({ preventScroll: true });
    return true;
  }
  return false;
}

export function syncRemoteDesktopImeFocus<TNode = Node>(params: {
  keyboardGrabActive: boolean;
  isVisible: boolean;
  canvas: FocusableElementLike | null | undefined;
  imeInput: ImeTextareaLike | null | undefined;
  container: ContainerNodeLike<TNode> | null | undefined;
  activeElement: TNode | null;
}): 'canvas' | 'ime' | null {
  const { keyboardGrabActive, isVisible, canvas, imeInput, container, activeElement } = params;
  const activeRef: unknown = activeElement;

  if (keyboardGrabActive) {
    if (imeInput) {
      if (activeRef === imeInput) {
        imeInput.blur?.();
      }
      if (imeInput.value) {
        imeInput.value = '';
      }
    }
    if (isVisible && canvas) {
      canvas.focus({ preventScroll: true });
      return 'canvas';
    }
    return null;
  }

  const focusInsideView = Boolean(
    activeElement !== null
      && (activeRef === canvas || activeRef === imeInput || container?.contains(activeElement)),
  );
  if (focusInsideView && activeRef === canvas && isVisible && imeInput) {
    imeInput.focus({ preventScroll: true });
    return 'ime';
  }
  return null;
}

export function shouldSkipImeKeyDown(params: {
  keyboardGrabActive: boolean;
  isComposing: boolean;
  key: string;
}): boolean {
  if (params.keyboardGrabActive) return false;
  return params.isComposing || params.key === 'Process';
}

export function shouldIgnoreCompositionEnd(params: {
  viewOnly: boolean;
  keyboardGrabActive: boolean;
}): boolean {
  return params.viewOnly || params.keyboardGrabActive;
}

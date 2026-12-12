import React from 'react';

import { useTerminalSettingsStore } from '../../application/state/terminalSettingsStore';
import { getMenuShortcut } from '../../domain/activeKeyBindings';
import { ContextMenuShortcut } from './context-menu';

export function BoundMenuShortcut({ action, whenDisabled }: { action: string; whenDisabled?: string }) {
  const { hotkeyScheme, keyBindings } = useTerminalSettingsStore();
  const label = hotkeyScheme === 'disabled' ? whenDisabled : getMenuShortcut(action, hotkeyScheme, keyBindings);
  return <ContextMenuShortcut>{label}</ContextMenuShortcut>;
}

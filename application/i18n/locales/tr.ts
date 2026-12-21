import { trMonitorMessages } from './tr/monitor';
import type { Messages } from './types';
import { trCoreMessages } from './tr/core';
import { trVaultMessages } from './tr/vault';
import { trTerminalMessages } from './tr/terminal';
import { trAiMessages } from './tr/ai';
import { trSystemManagerMessages } from './tr/systemManager';
import { trScriptsMessages } from './tr/scripts';

export type { Messages } from './types';

const tr: Messages = {
  ...trMonitorMessages,
  ...trCoreMessages,
  ...trVaultMessages,
  ...trTerminalMessages,
  ...trAiMessages,
  ...trSystemManagerMessages,
  ...trScriptsMessages,
};

export default tr;

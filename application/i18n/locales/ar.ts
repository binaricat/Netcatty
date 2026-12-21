import { arMonitorMessages } from './ar/monitor';
import type { Messages } from './types';
import { arCoreMessages } from './ar/core';
import { arVaultMessages } from './ar/vault';
import { arTerminalMessages } from './ar/terminal';
import { arAiMessages } from './ar/ai';
import { arSystemManagerMessages } from './ar/systemManager';
import { arScriptsMessages } from './ar/scripts';

export type { Messages } from './types';

const ar: Messages = {
  ...arMonitorMessages,
  ...arCoreMessages,
  ...arVaultMessages,
  ...arTerminalMessages,
  ...arAiMessages,
  ...arSystemManagerMessages,
  ...arScriptsMessages,
};

export default ar;

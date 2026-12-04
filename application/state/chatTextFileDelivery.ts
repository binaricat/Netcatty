import type { ChatTextFile } from '../../domain/chatTextFile.shared.mjs';
import { netcattyBridge } from '../../infrastructure/services/netcattyBridge';

export async function saveDeliveredChatTextFile(file: ChatTextFile): Promise<
  'saved' | 'cancelled' | 'exists' | 'failed' | 'unavailable'
> {
  const bridge = netcattyBridge.get();
  if (!bridge?.aiChatSaveTextFile) return 'unavailable';
  try {
    const { status } = await bridge.aiChatSaveTextFile(file);
    return status === 'invalid' ? 'failed' : status;
  } catch {
    return 'failed';
  }
}

// 记录已排队或正在获取连接的任务，防止恢复时把它们当作重启后中断的流重复启动。
const preStreamIds = new Set<string>();

export function registerPreStreamTransfer(taskId: string): void {
  if (!taskId) return;
  preStreamIds.add(taskId);
}

export function unregisterPreStreamTransfer(taskId: string): void {
  if (!taskId) return;
  preStreamIds.delete(taskId);
}

export function isTransferPreStream(taskId: string): boolean {
  return preStreamIds.has(taskId);
}

export function resetPreStreamTransfersForTests(): void {
  preStreamIds.clear();
}

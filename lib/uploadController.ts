import type { UploadBridge } from "./uploadService.types";

type CancelListener = (taskId?: string) => void;

export class UploadController {
  private cancelled = false;
  private cancelledTaskIds = new Set<string>();
  private activeFiles = new Map<string, string | undefined>();
  private activeCompressionIds = new Set<string>();
  private bridge: UploadBridge | null = null;
  private cancelListeners = new Set<CancelListener>();

  /** 扫描和冲突对话框只跟随整批取消。 */
  addCancelListener(listener: () => void): () => void {
    return this.addAnyCancelListener((taskId) => {
      if (taskId === undefined) listener();
    });
  }

  /** 单项取消携带任务 ID，整批取消时不传 ID。 */
  addAnyCancelListener(listener: CancelListener): () => void {
    this.cancelListeners.add(listener);
    return () => this.cancelListeners.delete(listener);
  }

  private notifyCancel(taskId?: string): void {
    for (const listener of [...this.cancelListeners]) {
      try {
        listener(taskId);
      } catch {
        // 单个监听器失败时，仍需通知其余任务并取消底层传输。
      }
    }
  }

  private async cancelCompression(id: string): Promise<void> {
    try {
      const { cancelCompressedUpload } = await import("../infrastructure/services/compressUploadService");
      await cancelCompressedUpload(id);
    } catch {
      // 后端通过传输事件同步最终状态。
    }
  }

  private async stopFile(id: string): Promise<void> {
    // 暂存和流传输可能刚完成交接，前者失败也要通知后者。
    await Promise.allSettled([
      this.bridge?.cancelStagedUploadFile?.(id),
      this.bridge?.cancelTransfer?.(id),
    ]);
  }

  async cancel(): Promise<void> {
    this.cancelled = true;
    this.notifyCancel();
    await Promise.all([
      ...Array.from(this.activeCompressionIds, (id) => this.cancelCompression(id)),
      ...Array.from(this.activeFiles.keys(), (id) => this.stopFile(id)),
    ]);
  }

  async cancelGroup(groupId: string): Promise<void> {
    if (!groupId) return;
    this.cancelledTaskIds.add(groupId);
    this.notifyCancel(groupId);
    if (this.activeCompressionIds.has(groupId)) {
      await this.cancelCompression(groupId);
    }
    // 活跃文件数受并发上限约束，直接按父任务过滤即可。
    const children = [...this.activeFiles].filter(([, parentId]) => parentId === groupId);
    await Promise.all(children.map(([id]) => this.stopFile(id)));
  }

  async cancelFile(transferId: string): Promise<void> {
    this.cancelledTaskIds.add(transferId);
    this.notifyCancel(transferId);
    await this.stopFile(transferId);
  }

  isGroupCancelled(groupId?: string | null): boolean {
    return this.cancelled || (!!groupId && this.cancelledTaskIds.has(groupId));
  }

  isCancelled(fileId?: string, groupId?: string | null): boolean {
    return this.cancelled
      || (!!fileId && this.cancelledTaskIds.has(fileId))
      || (!!groupId && this.cancelledTaskIds.has(groupId));
  }

  getActiveTransferIds(): string[] {
    return [...this.activeFiles.keys(), ...this.activeCompressionIds];
  }

  reset(): void {
    this.cancelled = false;
    this.cancelledTaskIds.clear();
    this.cancelListeners.clear();
    this.prepareForEntries();
  }

  /** 从扫描转入上传时保留取消标记和已有监听器。 */
  prepareForEntries(): void {
    this.activeFiles.clear();
    this.activeCompressionIds.clear();
  }

  setBridge(bridge: UploadBridge): void {
    this.bridge = bridge;
  }

  addActiveTransfer(id: string, groupId?: string): void {
    this.activeFiles.set(id, groupId);
  }

  removeActiveTransfer(id: string): void {
    this.activeFiles.delete(id);
  }

  addActiveCompression(id: string): void {
    this.activeCompressionIds.add(id);
  }

  removeActiveCompression(id: string): void {
    this.activeCompressionIds.delete(id);
  }
}

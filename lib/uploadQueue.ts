import type { DropEntry } from "./sftpFileUtils";
import type { UploadController } from "./uploadController";
import type { UploadConfig } from "./uploadService.types";

const QUEUE_HIGH_WATER = 2_000;
const QUEUE_LOW_WATER = 500;

type UploadJob = {
  entry: DropEntry;
  /** 独立文件或所属目录的 ID，目录子任务在出队后才创建。 */
  taskId: string;
};

/** 普通上传和边扫描边上传共用。每个暂停任务只等待一次，恢复时放回就绪队列。 */
export function createUploadQueue(
  { isPaused, waitWhilePaused }: Pick<UploadConfig, "isPaused" | "waitWhilePaused">,
  controller?: UploadController,
  signal?: AbortSignal,
) {
  let ready: UploadJob[] = [];
  let head = 0;
  let finished = false;
  let waitError: Error | undefined;
  const parked = new Map<string, UploadJob[]>();
  const waiters = new Set<() => void>();
  const scanWaiters = new Set<() => void>();

  const wake = () => {
    for (const resolve of waiters) resolve();
    waiters.clear();
  };

  const wakeScan = () => {
    for (const resolve of scanWaiters) resolve();
    scanWaiters.clear();
  };

  const stop = () => {
    wake();
    wakeScan();
  };

  const release = (taskId: string) => {
    const jobs = parked.get(taskId);
    if (!jobs) return;
    parked.delete(taskId);
    for (const job of jobs) ready.push(job);
    wake();
  };

  const detachCancel = controller?.addAnyCancelListener((id) => {
    if (id) release(id);
    else stop();
  });
  signal?.addEventListener("abort", stop);

  const take = async (): Promise<UploadJob | undefined> => {
    while (!controller?.isCancelled() && !signal?.aborted) {
      if (waitError) throw waitError;
      if (head === ready.length) {
        if (finished && parked.size === 0) return;
        await new Promise<void>((resolve) => waiters.add(resolve));
        continue;
      }

      const job = ready[head++];
      if (ready.length - head <= QUEUE_LOW_WATER && scanWaiters.size) wakeScan();
      // 使用游标出队，定期释放已经处理的文件引用。
      if (head === ready.length || (head >= 1024 && head * 2 >= ready.length)) {
        ready = ready.slice(head);
        head = 0;
      }
      const { taskId } = job;
      if (!isPaused?.(taskId) || controller?.isCancelled(taskId) || !waitWhilePaused) {
        return job;
      }
      const held = parked.get(taskId);
      if (held) {
        held.push(job);
      } else {
        parked.set(taskId, [job]);
        void waitWhilePaused(taskId).then(() => release(taskId), (error: unknown) => {
          waitError = error instanceof Error ? error : new Error(String(error));
          stop();
        });
      }
    }
  };

  return {
    get length() { return ready.length - head; },
    get full() { return ready.length - head >= QUEUE_HIGH_WATER; },
    async waitForSpace() {
      while (ready.length - head >= QUEUE_HIGH_WATER && !controller?.isCancelled() && !signal?.aborted) {
        if (waitError) throw waitError;
        await new Promise<void>((resolve) => scanWaiters.add(resolve));
      }
    },
    push(entry: DropEntry, taskId: string) {
      ready.push({ entry, taskId });
      wake();
    },
    take,
    finish() {
      finished = true;
      wake();
    },
    dispose() {
      detachCancel?.();
      signal?.removeEventListener("abort", stop);
      parked.clear();
      ready = [];
      head = 0;
      finished = true;
      stop();
    },
  };
}

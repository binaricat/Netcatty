export const DEFAULT_SFTP_FILE_TRANSFER_CONCURRENCY = 6;
export const MIN_SFTP_FILE_TRANSFER_CONCURRENCY = 1;
export const MAX_SFTP_FILE_TRANSFER_CONCURRENCY = 16;

export function resolveSftpTransferConcurrency(
  readStoredValue: () => number | null | undefined,
): number {
  const stored = readStoredValue();
  return Number.isInteger(stored) &&
    stored != null &&
    stored >= MIN_SFTP_FILE_TRANSFER_CONCURRENCY &&
    stored <= MAX_SFTP_FILE_TRANSFER_CONCURRENCY
    ? stored
    : DEFAULT_SFTP_FILE_TRANSFER_CONCURRENCY;
}

/** 限制并发，一旦失败就停止领取新任务，等待在途操作结束后再抛错。 */
export async function runBoundedConcurrency<T>(
  items: T[],
  concurrency: number,
  worker: (item: T, index: number) => Promise<void>,
  options?: {
    beforeClaim?: () => Promise<void>;
  },
): Promise<void> {
  const limit = Math.max(1, Math.min(Math.floor(concurrency) || 1, items.length || 1));
  if (items.length === 0) return;
  let nextIndex = 0;
  let failed = false;
  let firstError: unknown;
  const runNext = async () => {
    while (!failed && nextIndex < items.length) {
      try {
        if (options?.beforeClaim) {
          await options.beforeClaim();
        }
        // 等待期间其他并发任务可能已失败。
        if (failed || nextIndex >= items.length) return;
        const index = nextIndex++;
        await worker(items[index], index);
      } catch (err) {
        if (!failed) {
          failed = true;
          firstError = err;
        }
        return;
      }
    }
  };
  await Promise.all(Array.from({ length: limit }, runNext));
  if (failed) throw firstError;
}

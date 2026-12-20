import type { TransferTask } from "./models";

export function isTransferStoreResuming(
  task: Pick<TransferTask, "status" | "reconnectRequired" | "error">,
): boolean {
  return task.reconnectRequired === true
    && ["pending", "queued", "transferring"].includes(task.status)
    && !task.error;
}

export function isTransferTaskPausable(
  task: Pick<
    TransferTask,
    "status" | "resumable" | "pauseUnavailableReason" | "ownerId" | "reconnectRequired" | "error" | "controlKind"
  >,
): boolean {
  if (task.controlKind === "packed-download") return false;
  if (task.resumable === false) return false;
  if (isTransferStoreResuming(task)) return false;
  if (task.ownerId === "dedicated-resume" && task.reconnectRequired) return false;
  return (
    ["pending", "queued", "transferring"].includes(task.status)
    || (task.status === "pausing" && !!task.pauseUnavailableReason)
  );
}

export function isTransferTaskResumable(
  task: Pick<
    TransferTask,
    "status" | "resumable" | "pauseUnavailableReason" | "conflict" | "checkpointBytes" | "reconnectRequired" | "error" | "controlKind"
  >,
): boolean {
  if (task.controlKind === "packed-download") return false;
  if (task.conflict) return false;
  if (task.resumable === false) return false;
  if (isTransferStoreResuming(task)) return false;
  return (
    ["paused", "interrupted", "attention"].includes(task.status)
    || (task.status === "pausing" && !!task.pauseUnavailableReason)
    || (task.status === "failed" && (task.checkpointBytes ?? 0) > 0)
  );
}

export function getGlobalTransferBatchEligibility(tasks: readonly TransferTask[]) {
  return {
    cancellableCount: listGloballyCancellableTransferIds(tasks).length,
    pausableCount: listGloballyPausableTransferIds(tasks).length,
    resumableCount: listGloballyResumableTransferIds(tasks).length,
  };
}

export function listGloballyCancellableTransferIds(tasks: readonly TransferTask[]): string[] {
  return tasks.filter((task) => (
    !task.parentTaskId
    && ["pending", "queued", "transferring", "pausing", "paused", "interrupted", "attention"].includes(task.status)
  )).map((task) => task.id);
}

export function listGloballyPausableTransferIds(tasks: readonly TransferTask[]): string[] {
  return tasks.filter((task) => (
    !task.parentTaskId
    && isTransferTaskPausable(task)
  )).map((task) => task.id);
}

export function listGloballyResumableTransferIds(tasks: readonly TransferTask[]): string[] {
  return tasks.filter((task) => (
    !task.parentTaskId
    && isTransferTaskResumable(task)
  )).map((task) => task.id);
}

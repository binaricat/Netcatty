import type { UploadController } from "../../../lib/uploadService";
import { unregisterPreStreamTransfer } from "./transferPreStreamRegistry";

export type ExternalUploadScope = "file" | "folder" | "batch";

// External folder uploads start in a React panel, but their work is not owned
// by that panel. Keep the controller registry at module scope so closing the
// terminal only removes the view; the global transfer runtime can still cancel
// the upload, and the upload's own finally block releases these entries.
const uploads = new Map<string, { controller: UploadController; scope: ExternalUploadScope }>();
const taskIdsByController = new Map<UploadController, Set<string>>();

export function registerExternalUploadController(
  taskId: string,
  controller: UploadController,
  scope: ExternalUploadScope = "batch",
): void {
  if (!taskId) return;
  const previous = uploads.get(taskId);
  if (previous?.controller === controller && previous.scope === scope) return;
  if (previous) unregisterExternalUploadTask(taskId);
  uploads.set(taskId, { controller, scope });
  const taskIds = taskIdsByController.get(controller) ?? new Set<string>();
  taskIds.add(taskId);
  taskIdsByController.set(controller, taskIds);
}

/** 长时间上传大目录时，已结算的子项立即释放，避免整批结束前一直持有任务 ID。 */
export function unregisterExternalUploadTask(taskId: string): void {
  const upload = uploads.get(taskId);
  if (!upload) return;
  uploads.delete(taskId);
  unregisterPreStreamTransfer(taskId);
  const taskIds = taskIdsByController.get(upload.controller);
  taskIds?.delete(taskId);
  if (taskIds?.size === 0) taskIdsByController.delete(upload.controller);
}

export function unregisterExternalUploadController(controller: UploadController): string[] {
  const taskIds = taskIdsByController.get(controller);
  if (!taskIds) return [];
  for (const taskId of taskIds) {
    uploads.delete(taskId);
    unregisterPreStreamTransfer(taskId);
  }
  taskIdsByController.delete(controller);
  return [...taskIds];
}

export function getExternalUploadController(taskId: string): UploadController | undefined {
  return uploads.get(taskId)?.controller;
}

export function getExternalUploadScope(taskId: string): ExternalUploadScope | undefined {
  return uploads.get(taskId)?.scope;
}

export async function cancelExternalUploadRuntime(taskId?: string): Promise<boolean> {
  if (taskId) {
    const upload = uploads.get(taskId);
    if (!upload) return false;
    const { controller, scope } = upload;
    if (scope === "file") {
      await controller.cancelFile(taskId);
      return true;
    }
    if (scope === "folder") {
      await controller.cancelGroup(taskId);
      return true;
    }
    await controller.cancel();
    return true;
  }
  const controllers = [...taskIdsByController.keys()];
  if (controllers.length === 0) return false;
  await Promise.all(controllers.map((controller) => controller.cancel()));
  return true;
}

export function resetExternalUploadRuntimeForTests(): void {
  uploads.clear();
  taskIdsByController.clear();
}

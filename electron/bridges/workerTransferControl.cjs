"use strict";

/** 主进程回退控制操作后，后续进度仍须沿用同一窗口可见的最新序号。 */
function resolveWorkerEpoch(lifecycles, transferId, workerEpoch) {
  const entry = lifecycles.get(transferId);
  const incoming = Number(workerEpoch);
  if (!entry) return Number.isFinite(incoming) ? incoming : undefined;
  if (Number.isFinite(incoming) && incoming > entry.epoch) entry.epoch = incoming;
  return entry.epoch;
}

/** 普通传输和压缩上传共用主进程的控制顺序，所有窗口只接收最新请求的结果。 */
function createWorkerTransferControl({ lifecycles, broadcast, pauseDetails }) {
  const requests = new Map();

  function start(transferId, initialEpoch, run) {
    if (!transferId) return Promise.resolve(run());
    const entry = { epoch: Math.max(0, Number(initialEpoch) || 0) };
    lifecycles.set(transferId, entry);
    requests.delete(transferId);
    const release = () => {
      if (lifecycles.get(transferId) !== entry) return;
      lifecycles.delete(transferId);
      requests.delete(transferId);
    };
    try {
      return Promise.resolve(run()).finally(release);
    } catch (error) {
      release();
      throw error;
    }
  }

  function nextEpoch(transferId, suggestedEpoch) {
    const entry = lifecycles.get(transferId);
    const current = entry?.epoch ?? 0;
    const suggested = Number(suggestedEpoch);
    const next = Number.isFinite(suggested) && suggested > current ? suggested : current + 1;
    if (entry) entry.epoch = next;
    return next;
  }

  async function control(transferId, action, run) {
    const token = Symbol(action);
    const state = requests.get(transferId) ?? { pending: 0 };
    state.token = token;
    state.action = action;
    state.pending += 1;
    requests.set(transferId, state);
    const isCurrent = () => requests.get(transferId)?.token === token;
    const superseded = () => ({ success: false, superseded: true, supersededBy: state.action });
    const publishResume = (suggestedEpoch) => {
      const lifecycleEpoch = nextEpoch(transferId, suggestedEpoch);
      broadcast({ type: "resumed", transferId, lifecycleEpoch, lifecycleState: "transferring" });
      return lifecycleEpoch;
    };
    const rollback = () => {
      if (action === "pause") {
        state.action = "resume";
        publishResume();
      } else if (action === "resume") {
        state.action = "pause";
      }
    };

    try {
      let lifecycleEpoch;
      if (action === "pause") {
        lifecycleEpoch = nextEpoch(transferId);
        broadcast({ type: "pausing", transferId, lifecycleEpoch, lifecycleState: "pausing" });
      }
      const result = await run();
      if (action === "cancel") return result;
      if (!isCurrent()) return superseded();
      if (!result?.success) {
        if (!result?.superseded) rollback();
        return result;
      }
      if (action === "resume") {
        lifecycleEpoch = publishResume(result.lifecycleEpoch);
      } else {
        const lifecycleState = result.deferred ? "pausing" : "paused";
        broadcast({ type: lifecycleState, transferId, ...pauseDetails?.(result), lifecycleEpoch, lifecycleState });
      }
      return { ...result, lifecycleEpoch };
    } catch (error) {
      if (!isCurrent()) return superseded();
      rollback();
      throw error;
    } finally {
      // 旧请求可能最后返回，在它结束前保留最新操作及失败回退的方向。
      state.pending -= 1;
      if (state.pending === 0 && requests.get(transferId) === state) requests.delete(transferId);
    }
  }

  return { start, control };
}

module.exports = { createWorkerTransferControl, resolveWorkerEpoch };

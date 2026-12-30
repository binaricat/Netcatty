// Times are Unix seconds. Adjacent and overlapping purchases form a single
// uninterrupted listing window. Money stays on individual, immutable IDs.
export const nowSeconds = () => Math.floor(Date.now() / 1000);
export function windowAt(row, now) {
  if (row.terms == null) return { active: true, legacy: true };
  let end = null,
    next = null;
  for (const t of [...row.terms].sort((a, b) => a.start - b.start)) {
    if (t.end <= now) continue;
    if (t.start > (end ?? now)) {
      next = t.start;
      break;
    }
    end = Math.max(end ?? 0, t.end);
  }
  return { active: end !== null, end, next };
}

export function listing(row, now) {
  const w = windowAt(row, now);
  const state = !row.enabled
    ? '已下架'
    : w.legacy
      ? '待补录'
      : w.active
        ? w.end - now <= 7 * 86400
          ? '即将到期'
          : '展示中'
        : w.next
          ? '未开始'
          : row.terms.length
            ? '已到期'
            : '待登记';
  return { ...w, state, visible: row.enabled && w.active };
}

export function validateTerms(terms) {
  if (!Array.isArray(terms) || terms.length > 500) throw Error('请检查赞助记录，单家最多 500 笔');
  const seen = new Set();
  return terms
    .map(({ id, start, end, minor, currency, note }) => {
      if (typeof id !== 'string' || !/^[a-zA-Z0-9-]{1,64}$/.test(id) || seen.has(id))
        throw Error('赞助记录编号无效或重复');
      seen.add(id);
      if (
        !Number.isSafeInteger(start) ||
        !Number.isSafeInteger(end) ||
        start < 0 ||
        end > 253402300799 ||
        start >= end
      )
        throw Error('结束时间必须晚于开始时间');
      if (
        !['CNY', 'USD', 'HKD', 'EUR', 'USDT'].includes(currency) ||
        !Number.isSafeInteger(minor) ||
        minor < 0 ||
        minor > 999999999999
      )
        throw Error('请检查赞助金额及币种');
      if (typeof note !== 'string' || note.length > 300) throw Error('每笔备注限 300 字');
      return { id, start, end, minor, currency, note: note.trim() };
    })
    .sort((a, b) => a.start - b.start);
}

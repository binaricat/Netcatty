export const TOOL_OUTPUT_READ_MAX_CHARS = 12_000;
const SEARCH_CONTEXT_CHARS = 320;
const SEARCH_MAX_MATCHES = 20;

function splitsPair(text, offset) {
  const before = text.charCodeAt(offset - 1);
  const after = text.charCodeAt(offset);
  return before >= 0xd800 && before <= 0xdbff && after >= 0xdc00 && after <= 0xdfff;
}

// İ 的完整小写映射为两个码元，搜索使用等长映射，让游标始终指向原文。
function foldForSearch(text) {
  return text.replace(/İ/g, 'i').toLowerCase();
}

function searchOutput(content, query, startOffset, maxChars) {
  const matchOffsets = [];
  const excerpts = [];
  const needle = foldForSearch(query);
  const haystack = needle ? foldForSearch(content) : '';
  let match = needle ? haystack.indexOf(needle, startOffset) : -1;
  let remaining = maxChars;
  let nextOffset = needle ? content.length : 0;

  while (match >= 0 && matchOffsets.length < SEARCH_MAX_MATCHES && remaining > 0) {
    let start = Math.max(0, match - SEARCH_CONTEXT_CHARS);
    if (splitsPair(content, start)) start -= 1;
    let end = Math.min(content.length, match + query.length + SEARCH_CONTEXT_CHARS);
    if (splitsPair(content, end)) end -= 1;
    const label = `[match offset=${match}]\n`;
    if (excerpts.length && label.length + end - start > remaining) break;
    // 第一条过长时仍给出匹配位置。后续分页只跳过已返回的匹配。
    end = Math.min(end, start + Math.max(0, remaining - label.length));
    if (splitsPair(content, end)) end -= 1;
    const excerpt = label.slice(0, remaining) + content.slice(start, end);
    excerpts.push(excerpt);
    matchOffsets.push(match);
    remaining -= excerpt.length + 2;
    nextOffset = match + needle.length;
    match = haystack.indexOf(needle, nextOffset);
  }

  const miss = query ? 'No matches found.' : 'Search query is required.';
  return {
    content: excerpts.join('\n\n') || miss.slice(0, maxChars),
    startOffset,
    endOffset: nextOffset,
    nextOffset,
    hasMore: match >= 0,
    matchOffsets,
  };
}

/** 内存和落盘输出共用同一套 UTF-16 游标，先对齐起点再计算本页长度。 */
export function readToolOutputChunk(content, request) {
  const mode = request.mode ?? 'head';
  const totalChars = content.length;
  const requested = Number.isFinite(request.maxChars) ? Math.floor(request.maxChars) : TOOL_OUTPUT_READ_MAX_CHARS;
  const maxChars = Math.min(TOOL_OUTPUT_READ_MAX_CHARS, Math.max(1, requested));
  const offset = Number.isFinite(request.offset) ? Math.min(totalChars, Math.max(0, Math.floor(request.offset))) : 0;
  if (mode === 'search') {
    return { mode, totalChars, ...searchOutput(content, String(request.query ?? ''), offset, maxChars) };
  }

  let startOffset = mode === 'range' ? offset : 0;
  if (mode === 'tail') startOffset = Math.max(0, totalChars - maxChars);
  if (splitsPair(content, startOffset)) startOffset += mode === 'tail' ? 1 : -1;
  let endOffset = Math.min(totalChars, startOffset + maxChars);
  if (splitsPair(content, endOffset)) endOffset -= 1;
  // 单个码元装不下代理对，保留原位置供增大额度后重读。
  const tooSmall = startOffset === endOffset && (mode === 'tail' ? totalChars > 0 : startOffset < totalChars);
  return {
    mode,
    content: content.slice(startOffset, endOffset),
    totalChars,
    startOffset,
    endOffset,
    nextOffset: endOffset,
    hasMore: !tooSmall && endOffset < totalChars,
    ...(tooSmall && { error: 'Read limit too small for the next character. Do not repeat this range with the same limit.' }),
  };
}

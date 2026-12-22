/**
 * Terminal log sanitizer.
 *
 * This is intentionally stateful: terminal output is a stream of cursor and
 * erase operations, not plain text with decoration. The renderer below keeps a
 * small virtual text buffer so plain-text and HTML logs reflect what common
 * line-editing output actually leaves on screen.
 *
 * Full-screen TUIs (vim/less/htop) use the alternate screen buffer
 * (DECSET 47/1047/1049). While that mode is active, paint is omitted so session
 * logs keep shell history instead of tilde rows and status lines.
 */

const { fullwidthRanges, wideRanges } = require("./terminalWidthData.shared.cjs");
const ZERO_WIDTH_MARK_RE = /[\p{Mn}\p{Me}]/u;
const ZERO_WIDTH_FORMAT_RE = /(?=\p{Cf})\p{Default_Ignorable_Code_Point}/u;
const CSI_FINAL_RE = /[@-~]/;
const ANSI_VAR_INDEX_RE = /^var\(--ansi-(\d+),/;
const HEX_COLOR_RE = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i;
const DEFAULT_MAX_BUFFERED_LINES = 1000;

function inWidthRanges(codePoint, ranges) {
  if (codePoint < ranges[0] || codePoint > ranges.at(-1)) return false;
  let low = 0, high = ranges.length / 2 - 1;
  while (low <= high) {
    const middle = Math.floor((low + high) / 2), index = middle * 2;
    if (codePoint < ranges[index]) high = middle - 1;
    else if (codePoint > ranges[index + 1]) low = middle + 1;
    else return true;
  }
  return false;
}
// ANSI palette colors are emitted as CSS variables (with hex fallbacks) so the
// wrapping HTML page can provide light and dark palettes. Indexes 0-7 are the
// basic colors, 8-15 the bright colors.
const DEFAULT_FOREGROUND = "#d4d4d4";
const DEFAULT_BACKGROUND = "#1e1e1e";
const BASIC_COLORS = [
  "#000000",
  "#cd3131",
  "#0dbc79",
  "#e5e510",
  "#2472c8",
  "#bc3fbc",
  "#11a8cd",
  "#e5e5e5",
];
const BRIGHT_COLORS = [
  "#666666",
  "#f14c4c",
  "#23d18b",
  "#f5f543",
  "#3b8eea",
  "#d670d6",
  "#29b8db",
  "#ffffff",
];

function ansiColorVar(index) {
  const fallback = index < 8 ? BASIC_COLORS[index] : BRIGHT_COLORS[index - 8];
  return `var(--ansi-${index}, ${fallback})`;
}

class TerminalTextRenderer {
  constructor(options = {}) {
    this.lines = [[]];
    this.bufferedCells = 0;
    this.row = 0;
    this.col = 0;
    this.screenBaseRow = 0;
    this.state = "normal";
    this.escapeBuffer = "";
    this.style = createDefaultStyle();
    this.cursorMovedHomeByCsi = false;
    this.justStartedLogScreen = false;
    this.hasPreservedScreenHistory = false;
    this.pendingClearedScreen = null;
    this.spilledSegments = [];
    this.currentScreenHasSpilledContent = false;
    // Seed when a session log starts while vim/less is already on the alternate buffer.
    this.alternateScreenActive = options.alternateScreenActive === true;
    this.preserveClearedScreens = options.preserveClearedScreens === true;
    this.maxBufferedCells = normalizePositiveLimit(options.maxBufferedCells);
    this.maxBufferedLines =
      options.maxBufferedLines !== undefined
        ? normalizePositiveLimit(options.maxBufferedLines)
        : Number.isFinite(this.maxBufferedCells)
          ? DEFAULT_MAX_BUFFERED_LINES
          : Infinity;
  }

  getBufferedCellCount() {
    return this.bufferedCells + (this.pendingClearedScreen ? this.pendingClearedScreen.cellCount : 0);
  }

  getBufferedLineCount() {
    return this.lines.length + (this.pendingClearedScreen ? this.pendingClearedScreen.lines.length : 0);
  }

  feed(input, timestamp) {
    if (!input) return;
    this.timestamp = timestamp;

    for (const ch of input) this.#consume(ch);
  }

  finish() {
    this.state = "normal";
    this.escapeBuffer = "";
    this.#commitPendingClearedScreen();
    return this.toString();
  }

  drainReplayAnsi({
    maxBufferedLines = Number.isFinite(this.maxBufferedLines)
      ? this.maxBufferedLines
      : DEFAULT_MAX_BUFFERED_LINES,
    maxBufferedCells = this.maxBufferedCells,
  } = {}) {
    const segments = [];
    const flushSpilled = () => {
      if (this.spilledSegments.length === 0) return;
      for (const seg of this.spilledSegments) {
        segments.push({
          text: seg.text,
          screenBoundary: seg.screenBoundary,
        });
      }
      this.spilledSegments = [];
    };

    flushSpilled();

    if (this.screenBaseRow > 0) {
      this.#spillCommittedScreens();
      flushSpilled();
    }

    if (this.pendingClearedScreen) {
      this.#commitPendingClearedScreen();
      flushSpilled();
      if (this.screenBaseRow > 0) {
        this.#spillCommittedScreens();
        flushSpilled();
      }
    }

    const lineLimit = normalizePositiveLimit(maxBufferedLines);
    if (Number.isFinite(lineLimit) && this.lines.length > lineLimit) {
      const keepAfter = Math.max(this.row + 1, lineLimit);
      while (
        this.lines.length > keepAfter &&
        getTrimmedLineLength(this.lines[this.lines.length - 1]) === 0
      ) {
        const popped = this.lines.pop();
        this.bufferedCells -= popped.length;
      }
      if (this.lines.length > lineLimit) {
        const drainCount = Math.min(this.lines.length - lineLimit, this.row);
        if (drainCount > 0) {
          this.#spillCompletedRows(drainCount);
          flushSpilled();
        }
      }
    }

    const cellLimit = normalizePositiveLimit(maxBufferedCells);
    if (Number.isFinite(cellLimit) && this.getBufferedCellCount() > cellLimit) {
      let overflowCount = 0;
      let remainingCells = this.getBufferedCellCount();
      while (overflowCount < this.row && remainingCells > cellLimit) {
        remainingCells -= this.lines[overflowCount].length;
        overflowCount += 1;
      }
      if (overflowCount > 0) {
        this.#spillCompletedRows(overflowCount);
        flushSpilled();
      }
      if (this.getBufferedCellCount() > cellLimit) {
        this.#enforceCellLimit(cellLimit, cellLimit);
        flushSpilled();
      }
    }

    return segments;
  }

  finishReplayAnsi() {
    this.state = "normal";
    this.escapeBuffer = "";
    this.#commitPendingClearedScreen();

    const spilled = this.spilledSegments;
    this.spilledSegments = [];

    let out = "";
    let hasOutput = false;
    let pendingBoundary = false;

    const appendSegment = (text, screenBoundary) => {
      if (!text) {
        if (screenBoundary && hasOutput) {
          pendingBoundary = true;
        }
        return;
      }
      if (pendingBoundary) {
        out += "\r\n";
      }
      out += text;
      hasOutput = true;
      pendingBoundary = screenBoundary;
    };

    for (const seg of spilled) {
      appendSegment(seg.text, seg.screenBoundary);
    }

    let lastNonEmpty = this.lines.length - 1;
    while (lastNonEmpty >= 0 && getTrimmedLineLength(this.lines[lastNonEmpty]) === 0) {
      lastNonEmpty -= 1;
    }

    if (lastNonEmpty >= 0) {
      const visible = this.lines.slice(0, lastNonEmpty + 1).map(renderLineAnsi);
      const hasTrailingNewline = this.row > lastNonEmpty;
      appendSegment(`${visible.join("\r\n")}${hasTrailingNewline ? "\r\n" : ""}`, false);
    }

    this.lines = [[]];
    this.bufferedCells = 0;
    this.row = 0;
    this.col = 0;
    this.screenBaseRow = 0;
    this.cursorMovedHomeByCsi = false;
    this.justStartedLogScreen = false;
    this.hasPreservedScreenHistory = false;
    this.pendingClearedScreen = null;
    this.currentScreenHasSpilledContent = false;
    return out;
  }

  getCursorLine() {
    return (this.lines[this.row] || []).map(cellText).join("");
  }

  toString({ includePendingClearedScreen = false, formatLine = (line) => line } = {}) {
    const lines = includePendingClearedScreen ? this.#linesWithPendingClearedScreen() : this.lines;
    const liveText = lines
      .map((line) => formatLine(renderLinePlain(line), line.timestamp))
      .join("\n")
      .replace(/\n+$/g, "");
    if (this.spilledSegments.length === 0) {
      return liveText;
    }
    let out = "";
    let hasPart = false;
    let pendingBoundary = false;
    for (const seg of this.spilledSegments) {
      if (!seg.text) {
        if (seg.screenBoundary && hasPart) {
          pendingBoundary = true;
        }
        continue;
      }
      if (hasPart) {
        out += pendingBoundary ? "\n\n" : "\n";
      }
      out += seg.plain;
      hasPart = true;
      pendingBoundary = seg.screenBoundary;
    }
    if (!hasPart) {
      return liveText;
    }
    if (liveText.length > 0) {
      out += (pendingBoundary ? "\n\n" : "\n") + liveText;
    }
    return out.replace(/\n+$/g, "");
  }

  toHtmlContent({ includePendingClearedScreen = false, formatLine = (line) => line } = {}) {
    const lines = includePendingClearedScreen ? this.#linesWithPendingClearedScreen() : this.lines;
    return lines
      .map((line) => formatLine(renderLineHtml(line), line.timestamp))
      .join("\n")
      .replace(/\n+$/g, "");
  }

  #consume(ch) {
    if (this.state === "esc") {
      this.#consumeEsc(ch);
      return;
    }
    if (this.state === "csi") {
      this.escapeBuffer += ch;
      if (CSI_FINAL_RE.test(ch)) {
        this.#applyCsi(this.escapeBuffer);
        this.state = "normal";
        this.escapeBuffer = "";
      }
      return;
    }
    if (this.state === "osc") {
      if (ch === "\x07") {
        this.state = "normal";
        this.escapeBuffer = "";
        return;
      }
      if (ch === "\x1b") {
        this.state = "oscEsc";
      }
      return;
    }
    if (this.state === "oscEsc") {
      this.state = ch === "\\" ? "normal" : "osc";
      return;
    }

    switch (ch) {
      case "\x1b":
        this.state = "esc";
        this.escapeBuffer = "";
        break;
      case "\x9b":
        // 8-bit C1 CSI (single-byte form of ESC [). Same private modes as the
        // 7-bit sequence, including alternate-screen enter/leave.
        this.state = "csi";
        this.escapeBuffer = "";
        break;
      case "\x84":
        if (this.alternateScreenActive) break;
        this.cursorMovedHomeByCsi = false;
        this.#advanceRow(1);
        break;
      case "\x85":
        if (this.alternateScreenActive) break;
        this.col = 0;
        this.cursorMovedHomeByCsi = false;
        this.#advanceRow(1);
        break;
      case "\x8d":
        if (this.alternateScreenActive) break;
        this.row = Math.max(this.screenBaseRow, this.row - 1);
        this.cursorMovedHomeByCsi = false;
        this.#ensureLine();
        break;
      case "\b":
        if (this.alternateScreenActive) break;
        this.col = Math.max(0, this.col - 1);
        break;
      case "\r":
        if (this.alternateScreenActive) break;
        this.col = 0;
        this.cursorMovedHomeByCsi = false;
        break;
      case "\n":
        if (this.alternateScreenActive) break;
        this.col = 0;
        this.cursorMovedHomeByCsi = false;
        this.#advanceRow(1);
        break;
      case "\t":
        if (this.alternateScreenActive) break;
        this.#writeText(" ".repeat(8 - (this.col % 8)));
        break;
      default:
        if (this.alternateScreenActive) break;
        if (this.#isPrintable(ch)) this.#writeText(ch);
        break;
    }
  }

  #consumeEsc(ch) {
    if (ch === "[") {
      this.state = "csi";
      this.escapeBuffer = "";
      return;
    }
    if (ch === "]") {
      this.state = "osc";
      this.escapeBuffer = "";
      return;
    }
    // RIS (ESC c) fully resets the terminal: leave the alternate buffer, clear
    // SGR, and rebase the log screen so post-reset cursor homes cannot overwrite
    // preserved history. Prior lines stay in the log (not a live ED2 wipe).
    if (ch === "c") {
      this.#applyRisReset();
    } else if (!this.alternateScreenActive) {
      if (ch === "D") {
        this.cursorMovedHomeByCsi = false;
        this.#advanceRow(1);
      } else if (ch === "E") {
        this.col = 0;
        this.cursorMovedHomeByCsi = false;
        this.#advanceRow(1);
      } else if (ch === "M") {
        this.row = Math.max(this.screenBaseRow, this.row - 1);
        this.cursorMovedHomeByCsi = false;
        this.#ensureLine();
      }
    }
    // Single-character ESC sequences are terminal controls. Ignore them for
    // logs, but consume them so they never leak into txt/html output.
    this.state = "normal";
    this.escapeBuffer = "";
  }

  #applyRisReset() {
    this.alternateScreenActive = false;
    this.style = createDefaultStyle();
    if (this.preserveClearedScreens && this.pendingClearedScreen) {
      this.#commitPendingClearedScreen();
    }
    this.pendingClearedScreen = null;

    // Drop trailing blank rows so "before\\n" + RIS does not leave an empty
    // separator before the new screen, then base cursor-home on a fresh row.
    while (this.lines.length > 0 && getTrimmedLineLength(this.lines[this.lines.length - 1]) === 0) {
      const popped = this.lines.pop();
      this.bufferedCells -= popped.length;
    }

    if (this.lines.length === 0) {
      if (this.currentScreenHasSpilledContent) {
        this.#markSpilledScreenBoundary();
      }
      this.lines = [[]];
      this.bufferedCells = 0;
      this.row = 0;
      this.col = 0;
      this.screenBaseRow = 0;
      this.hasPreservedScreenHistory = this.currentScreenHasSpilledContent;
    } else {
      this.lines.push([]);
      this.screenBaseRow = this.lines.length - 1;
      this.row = this.screenBaseRow;
      this.col = 0;
      this.hasPreservedScreenHistory = true;
    }

    this.cursorMovedHomeByCsi = false;
    this.justStartedLogScreen = true;
    this.currentScreenHasSpilledContent = false;
    if (this.lines.length > this.maxBufferedLines) {
      this.#enforceLineLimit(this.maxBufferedLines);
    }
  }

  #applyCsi(sequence) {
    const final = sequence.at(-1);
    const params = sequence.slice(0, -1);
    const isPrivateMode = params.includes("?");
    const values = params
      .replace(/[?><=]/g, "")
      .split(";")
      .map((part) => {
        if (part === "") return undefined;
        const n = Number.parseInt(part, 10);
        return Number.isFinite(n) ? n : undefined;
      });
    const n = values[0] || 1;

    if ((final === "h" || final === "l") && isPrivateMode) {
      const alternateModes = values.filter((value) => value === 47 || value === 1047 || value === 1049);
      if (alternateModes.length > 0) {
        this.alternateScreenActive = final === "h";
        return;
      }
    }

    if (this.alternateScreenActive) {
      return;
    }

    switch (final) {
      case "A":
        this.row = Math.max(this.screenBaseRow, this.row - n);
        this.cursorMovedHomeByCsi = false;
        this.#ensureLine();
        break;
      case "B":
      case "e":
      case "E":
        if (final === "E") this.col = 0;
        this.cursorMovedHomeByCsi = false;
        this.#moveToRow(this.row + n);
        break;
      case "C":
      case "a":
        this.col += n;
        this.cursorMovedHomeByCsi = false;
        break;
      case "D":
        this.col = Math.max(0, this.col - n);
        this.cursorMovedHomeByCsi = false;
        break;
      case "F":
        this.row = Math.max(this.screenBaseRow, this.row - n);
        this.col = 0;
        this.cursorMovedHomeByCsi = false;
        this.#ensureLine();
        break;
      case "G":
      case "`":
        this.col = Math.max(0, n - 1);
        this.cursorMovedHomeByCsi = false;
        break;
      case "d":
        this.cursorMovedHomeByCsi = false;
        this.#moveToRow(this.screenBaseRow + Math.max(0, n - 1), { relativeToScreen: true });
        break;
      case "H":
      case "f": {
        const rowOffset = Math.max(0, (values[0] || 1) - 1);
        this.col = Math.max(0, (values[1] || 1) - 1);
        this.#moveToRow(this.screenBaseRow + rowOffset, { relativeToScreen: true });
        this.cursorMovedHomeByCsi = rowOffset === 0 && this.col === 0;
        break;
      }
      case "J":
        this.#eraseDisplay(values[0] || 0);
        break;
      case "K":
        this.#eraseLine(values[0] || 0);
        break;
      case "X":
        this.#eraseChars(n);
        break;
      case "@":
      case "P": {
        // CSI Ps SP @ is scroll-left, not insert-character.
        if (!/^\d*$/.test(params)) break;
        const line = this.lines[this.row];
        if (!line || this.col >= line.length) break;
        if (line[this.col]?.continuation) this.#clearWideCellAt(line, this.col);
        if (final === "P") {
          if (line[this.col + n]?.continuation) this.#clearWideCellAt(line, this.col + n);
          this.bufferedCells -= line.splice(this.col, n).length;
        } else {
          // No viewport width is available in a log. Bound expansion from a single control.
          const count = Math.min(n, 4096, this.maxBufferedCells);
          line.splice(this.col, 0, ...Array.from({ length: count }, () => createCell(" ", this.style)));
          this.bufferedCells += count;
        }
        if (this.timestamp !== undefined) line.timestamp = this.timestamp;
        if (this.getBufferedCellCount() > this.maxBufferedCells) this.#enforceCellLimit(this.maxBufferedCells);
        break;
      }
      case "m":
        this.#applySgr(values);
        break;
      default:
        // Unsupported CSI controls are intentionally ignored.
        break;
    }
  }

  #applySgr(values) {
    // Cells share style snapshots. Copy before SGR mutations so earlier output
    // (including preserved cleared screens) keeps its original appearance.
    this.style = applySgrCodes(this.style, values).style;
  }

  #writeText(text) {
    this.#ensureLine();
    const line = this.lines[this.row];
    if (this.timestamp !== undefined) line.timestamp = this.timestamp;
    if (
      Number.isFinite(this.maxBufferedCells) &&
      this.col > line.length &&
      this.col >= this.maxBufferedCells
    ) {
      const maxStartCol = Math.max(
        0,
        this.maxBufferedCells - Math.max(1, Math.floor(this.maxBufferedCells / 4)),
      );
      const shift = this.col - maxStartCol;
      let dropFromLine = Math.min(line.length, shift);
      if (dropFromLine < line.length && line[dropFromLine]?.continuation) {
        dropFromLine += 1;
      }
      if (dropFromLine > 0) {
        line.splice(0, dropFromLine);
        this.bufferedCells -= dropFromLine;
      }
      this.col = Math.max(0, this.col - Math.max(shift, dropFromLine));
      this.cursorMovedHomeByCsi = false;
    }
    const prevLength = line.length;
    while (line.length < this.col) line.push(createCell(" ", createDefaultStyle()));
    for (const ch of text) {
      const codePoint = ch.codePointAt(0);
      // Readline counts code points, including spacing marks and emoji
      // modifiers, rather than collapsing an entire grapheme into one cell.
      const zeroWidth = ZERO_WIDTH_MARK_RE.test(ch)
        || (codePoint !== 0x00ad && ZERO_WIDTH_FORMAT_RE.test(ch))
        || (codePoint >= 0x1160 && codePoint <= 0x11ff)
        || (codePoint >= 0xd7b0 && codePoint <= 0xd7ff);
      const width = zeroWidth ? 0
        : inWidthRanges(codePoint, fullwidthRanges) || inWidthRanges(codePoint, wideRanges) ? 2 : 1;
      if (width === 0) {
        let previous = this.col - 1;
        if (line[previous]?.continuation) previous -= 1;
        if (previous >= 0 && line[previous]) {
          line[previous] = { ...line[previous], ch: line[previous].ch + ch };
        } else {
          line[this.col] = createCell((line[this.col]?.width === 0 ? line[this.col].ch : "") + ch,
            this.style, { width: 0 });
        }
        continue;
      }
      const prefix = line[this.col]?.width === 0 ? line[this.col].ch : "";
      for (let offset = 0; offset < width; offset += 1) this.#clearWideCellAt(line, this.col + offset);
      line[this.col] = createCell(prefix + ch, this.style, { width });
      if (width === 2) line[this.col + 1] = createCell("", this.style, { continuation: true });
      this.col += width;
    }
    this.bufferedCells += line.length - prevLength;
    this.cursorMovedHomeByCsi = false;
    this.justStartedLogScreen = false;
    if (this.getBufferedCellCount() > this.maxBufferedCells) {
      this.#enforceCellLimit(this.maxBufferedCells);
    }
  }

  #clearWideCellAt(line, column) {
    const start = line[column]?.continuation ? column - 1 : column;
    if (line[start]?.width !== 2) return;
    // Overwriting either half removes the glyph. Preserve evidence that both
    // blank cells came from text, so a following readline erase can certify it.
    for (let i = start; i <= start + 1; i += 1) {
      line[i] = createCell(" ", createDefaultStyle());
    }
  }

  #eraseChars(count) {
    this.#ensureLine();
    const line = this.lines[this.row];
    const end = Math.min(this.col + count, line.length);
    let changed = false;
    for (let i = this.col; i < end; i += 1) {
      if (line[i] && (line[i].ch !== " " || !stylesEqual(line[i].style, createDefaultStyle()))) {
        changed = true;
      }
      this.#clearWideCellAt(line, i);
      line[i] = createCell(" ", createDefaultStyle());
    }
    if (changed && this.timestamp !== undefined) line.timestamp = this.timestamp;
  }

  #eraseLine(mode) {
    this.#ensureLine();
    const line = this.lines[this.row];
    const changesContent = mode === 1
      ? line.slice(0, Math.min(this.col + 1, getTrimmedLineLength(line))).some((cell) =>
        cell && (cell.ch !== " " || !stylesEqual(cell.style, createDefaultStyle()))
      )
      : mode === 2 ? getTrimmedLineLength(line) > 0 : this.col < getTrimmedLineLength(line);
    if (changesContent && this.timestamp !== undefined) line.timestamp = this.timestamp;
    if (mode === 1) {
      for (let i = 0; i <= this.col && i < line.length; i += 1) {
        this.#clearWideCellAt(line, i);
        line[i] = createCell(" ", createDefaultStyle());
      }
      return;
    }
    if (mode === 2) {
      this.bufferedCells -= this.lines[this.row].length;
      this.lines[this.row] = [];
      return;
    }
    if (line[this.col]?.continuation) this.#clearWideCellAt(line, this.col);
    const nextLen = Math.min(line.length, this.col);
    this.bufferedCells -= line.length - nextLen;
    line.length = nextLen;
  }

  #eraseDisplay(mode) {
    this.#ensureLine();
    if (mode === 3 && this.pendingClearedScreen) {
      this.#commitPendingClearedScreen();
      return;
    }
    if (mode === 3) {
      this.pendingClearedScreen = null;
      return;
    }
    if (mode === 2) {
      if (this.hasPreservedScreenHistory) {
        this.#clearCurrentLogScreen({ keepPending: true });
        return;
      }
      this.#startNewLogScreen();
      return;
    }
    if (mode === 1) {
      for (let i = this.screenBaseRow; i < this.row; i += 1) {
        this.bufferedCells -= this.lines[i].length;
        this.lines[i] = [];
      }
      this.#eraseLine(1);
      return;
    }
    if (
      this.row === this.screenBaseRow &&
      this.col === 0 &&
      this.cursorMovedHomeByCsi
    ) {
      if (!this.hasPreservedScreenHistory) {
        this.#startNewLogScreen();
        return;
      }
      if (this.preserveClearedScreens) {
        this.#clearCurrentLogScreen({ keepPending: true });
        return;
      }
    }
    this.#eraseLine(0);
    for (let i = this.row + 1; i < this.lines.length; i += 1) {
      this.bufferedCells -= this.lines[i].length;
    }
    this.lines.length = this.row + 1;
  }

  #clearCurrentLogScreen({ keepPending = false } = {}) {
    if (
      keepPending &&
      this.preserveClearedScreens &&
      this.pendingClearedScreen &&
      this.#currentLogScreenHasContent()
    ) {
      this.#commitPendingClearedScreen();
    }
    const targetRow = this.row;
    if (keepPending && this.#currentLogScreenHasContent()) {
      const cloned = cloneLines(this.lines.slice(this.screenBaseRow));
      this.pendingClearedScreen = {
        lines: cloned,
        baseRow: this.screenBaseRow,
        cellCount: countLineCells(cloned),
      };
    } else if (keepPending && this.currentScreenHasSpilledContent) {
      this.#markSpilledScreenBoundary();
    } else if (!keepPending) {
      this.pendingClearedScreen = null;
    }
    const nextRow = Math.max(this.screenBaseRow, targetRow);
    for (let i = this.screenBaseRow; i < this.lines.length; i += 1) {
      this.bufferedCells -= this.lines[i].length;
      this.lines[i] = [];
    }
    this.lines.length = Math.min(this.lines.length, nextRow + 1);
    this.row = nextRow;
    this.#ensureLine();
    this.cursorMovedHomeByCsi = false;
    this.justStartedLogScreen = true;
    this.currentScreenHasSpilledContent = false;
    if (this.getBufferedLineCount() > this.maxBufferedLines) {
      this.#enforceLineLimit(this.maxBufferedLines);
    }
  }

  #commitPendingClearedScreen() {
    const pending = this.pendingClearedScreen;
    if (!pending) return;
    const relativeRow = Math.max(0, this.row - pending.baseRow);
    const col = this.col;
    const { lines, screenBaseRow } = this.#buildLinesWithPendingClearedScreen(pending);
    this.lines = lines;
    this.bufferedCells = countLineCells(this.lines);
    this.screenBaseRow = screenBaseRow;
    this.row = this.screenBaseRow + relativeRow;
    this.col = col;
    this.#ensureLine();
    this.cursorMovedHomeByCsi = false;
    this.justStartedLogScreen = true;
    this.hasPreservedScreenHistory = true;
    this.pendingClearedScreen = null;
    if (this.lines.length > this.maxBufferedLines) {
      this.#enforceLineLimit(this.maxBufferedLines);
    }
    if (this.getBufferedCellCount() > this.maxBufferedCells) {
      this.#enforceCellLimit(this.maxBufferedCells);
    }
  }

  #linesWithPendingClearedScreen() {
    const pending = this.pendingClearedScreen;
    if (!pending) return this.lines;
    return this.#buildLinesWithPendingClearedScreen(pending).lines;
  }

  #buildLinesWithPendingClearedScreen(pending) {
    const prefix = this.lines.slice(0, pending.baseRow);
    const activeLines = this.lines.slice(pending.baseRow);
    const pendingLines = trimTrailingBlankLines(pending.lines);
    return {
      lines: prefix.concat(pendingLines, [[]], activeLines.length > 0 ? activeLines : [[]]),
      screenBaseRow: prefix.length + pendingLines.length + 1,
    };
  }

  #startNewLogScreen() {
    if (this.justStartedLogScreen) return;
    const hasLiveContent = this.lines.some((line) => getTrimmedLineLength(line) > 0);
    const hasContent = hasLiveContent || this.currentScreenHasSpilledContent;
    if (hasLiveContent) {
      this.lines.push([]);
      this.row = this.lines.length - 1;
    } else {
      if (this.currentScreenHasSpilledContent) {
        this.#markSpilledScreenBoundary();
      }
      this.lines = [[]];
      this.bufferedCells = 0;
      this.row = 0;
    }
    this.screenBaseRow = this.row;
    this.col = 0;
    this.cursorMovedHomeByCsi = false;
    this.justStartedLogScreen = true;
    this.hasPreservedScreenHistory = hasContent;
    this.pendingClearedScreen = null;
    this.currentScreenHasSpilledContent = false;
    if (this.lines.length > this.maxBufferedLines) {
      this.#enforceLineLimit(this.maxBufferedLines);
    }
  }

  #currentLogScreenHasContent() {
    for (let i = this.screenBaseRow; i < this.lines.length; i += 1) {
      if (getTrimmedLineLength(this.lines[i]) > 0) return true;
    }
    return false;
  }

  #pushSpilledLines(lines, screenBoundary) {
    if (lines.length === 0) return;
    const text = `${lines.map(renderLineAnsi).join("\r\n")}\r\n`;
    const plain = lines.map(renderLinePlain).join("\n");
    this.spilledSegments.push({ text, plain, screenBoundary });
  }

  #markSpilledScreenBoundary() {
    const last = this.spilledSegments.at(-1);
    if (last) {
      last.screenBoundary = true;
    } else {
      this.spilledSegments.push({ text: "", plain: "", screenBoundary: true });
    }
  }

  #spillCommittedScreens() {
    if (this.screenBaseRow <= 0) return false;
    const committed = this.lines.splice(0, this.screenBaseRow);
    const removedCount = committed.length;
    this.bufferedCells -= countLineCells(committed);
    this.row = Math.max(0, this.row - removedCount);
    this.screenBaseRow = 0;
    if (this.pendingClearedScreen) {
      this.pendingClearedScreen.baseRow = Math.max(
        0,
        this.pendingClearedScreen.baseRow - removedCount,
      );
    }
    const trimmed = trimTrailingBlankLines(committed);
    if (trimmed.length > 0) {
      this.#pushSpilledLines(trimmed, true);
    }
    return true;
  }

  #spillPendingClearedScreen() {
    const pending = this.pendingClearedScreen;
    if (!pending) return false;
    this.pendingClearedScreen = null;
    const trimmed = trimTrailingBlankLines(pending.lines);
    if (trimmed.length > 0) {
      this.#pushSpilledLines(trimmed, true);
    }
    return true;
  }

  #spillCompletedRows(count) {
    const spillCount = Math.min(count, this.row);
    if (spillCount <= 0) return 0;
    const overflow = this.lines.splice(0, spillCount);
    this.bufferedCells -= countLineCells(overflow);
    this.row -= spillCount;
    this.screenBaseRow = Math.max(0, this.screenBaseRow - spillCount);
    if (this.pendingClearedScreen) {
      this.pendingClearedScreen.baseRow = Math.max(
        0,
        this.pendingClearedScreen.baseRow - spillCount,
      );
    }
    this.#pushSpilledLines(overflow, false);
    if (overflow.some((line) => getTrimmedLineLength(line) > 0)) {
      this.currentScreenHasSpilledContent = true;
    }
    return spillCount;
  }

  #moveToRow(targetRow, { relativeToScreen = false } = {}) {
    let nextRow = Math.max(this.screenBaseRow, targetRow);
    if (Number.isFinite(this.maxBufferedLines)) {
      const maxRow = Math.max(0, this.maxBufferedLines - 1);
      if (nextRow > maxRow && this.screenBaseRow > 0) {
        const offset = relativeToScreen
          ? Math.max(0, targetRow - this.screenBaseRow)
          : Math.max(0, nextRow - this.screenBaseRow);
        this.#spillCommittedScreens();
        nextRow = this.screenBaseRow + offset;
      }
      if (nextRow > maxRow) {
        nextRow = maxRow;
      }
    }
    this.row = nextRow;
    this.#ensureLine();
  }

  #advanceRow(delta = 1) {
    const step = Math.max(0, delta);
    if (step === 0) {
      this.#ensureLine();
      return;
    }
    if (step > 1 && Number.isFinite(this.maxBufferedLines)) {
      this.#moveToRow(this.row + step);
      return;
    }
    this.row += step;
    this.#ensureLine();
    if (Number.isFinite(this.maxBufferedLines) && this.lines.length > this.maxBufferedLines) {
      this.#enforceLineLimit(this.maxBufferedLines);
    }
  }

  #enforceLineLimit(limit, target = Math.max(1, limit - Math.floor(limit / 4))) {
    if (!Number.isFinite(limit)) return;
    if (this.getBufferedLineCount() <= limit) return;
    const goal = Math.min(limit, Math.max(1, target));

    if (this.screenBaseRow > 0) {
      this.#spillCommittedScreens();
    }

    if (
      this.preserveClearedScreens &&
      this.pendingClearedScreen &&
      this.getBufferedLineCount() > goal
    ) {
      this.#spillPendingClearedScreen();
    }

    if (this.lines.length > goal) {
      const keepAfter = Math.max(this.row + 1, goal);
      while (
        this.lines.length > keepAfter &&
        getTrimmedLineLength(this.lines[this.lines.length - 1]) === 0
      ) {
        const popped = this.lines.pop();
        this.bufferedCells -= popped.length;
      }
    }

    if (this.lines.length > goal && this.row > 0) {
      if (this.pendingClearedScreen) {
        this.#spillPendingClearedScreen();
      }
      this.#spillCompletedRows(this.lines.length - goal);
    }
  }

  #enforceCellLimit(limit, target = Math.max(0, limit - Math.floor(limit / 4))) {
    if (!Number.isFinite(limit)) return;
    if (this.getBufferedCellCount() <= limit) return;
    const goal = Math.min(limit, Math.max(0, target));

    if (this.screenBaseRow > 0 && this.getBufferedCellCount() > goal) {
      this.#spillCommittedScreens();
    }

    if (this.pendingClearedScreen && this.getBufferedCellCount() > goal) {
      this.#spillPendingClearedScreen();
    }

    if (this.row > 0 && this.getBufferedCellCount() > goal) {
      let spillRows = 0;
      let spilledCells = 0;
      while (
        spillRows < this.row &&
        this.getBufferedCellCount() - spilledCells > goal
      ) {
        spilledCells += this.lines[spillRows].length;
        spillRows += 1;
      }
      if (spillRows > 0) {
        this.#spillCompletedRows(spillRows);
      }
    }

    if (this.getBufferedCellCount() > goal) {
      const line = this.lines[this.row];
      if (line && line.length > 0) {
        let dropCells = Math.min(line.length, this.getBufferedCellCount() - goal);
        if (dropCells < line.length && line[dropCells]?.continuation) {
          dropCells += 1;
        }
        if (dropCells > 0) {
          line.splice(0, dropCells);
          this.bufferedCells -= dropCells;
          this.col = Math.max(0, this.col - dropCells);
          this.cursorMovedHomeByCsi = false;
        }
      }
    }

    while (this.lines.length > this.row + 1 && this.getBufferedCellCount() > goal) {
      const last = this.lines[this.lines.length - 1];
      if (this.getBufferedCellCount() - last.length >= goal || last.length === 0) {
        this.lines.pop();
        this.bufferedCells -= last.length;
      } else {
        const excess = this.getBufferedCellCount() - goal;
        let newLen = Math.max(0, last.length - excess);
        if (newLen > 0 && last[newLen]?.continuation) {
          newLen -= 1;
        }
        this.bufferedCells -= last.length - newLen;
        last.length = newLen;
      }
    }
  }

  #ensureLine() {
    if (Number.isFinite(this.maxBufferedLines)) {
      const maxRow = Math.max(0, this.maxBufferedLines - 1);
      if (this.row > this.maxBufferedLines && this.lines.length <= this.row) {
        this.row = maxRow;
      }
    }
    while (this.lines.length <= this.row) this.lines.push([]);
  }

  #isPrintable(ch) {
    const code = ch.codePointAt(0);
    if (code === undefined) return false;
    return code >= 0x20 && code !== 0x7f && (code < 0x80 || code > 0x9f);
  }
}

function terminalDataToPlainText(terminalData) {
  const renderer = new TerminalTextRenderer();
  renderer.feed(terminalData || "");
  return renderer.finish();
}

function terminalCursorLine(terminalData, options) {
  return terminalCursorState(terminalData, options).line;
}

function terminalCursorState(terminalData, options) {
  // Prompt tracking keeps a rolling tail, so the alternate-screen entry may
  // already have scrolled off. Seed the mode that was active at the first
  // byte still in that tail; a fresh renderer would otherwise treat TUI paint
  // as the main screen.
  const renderer = new TerminalTextRenderer({
    alternateScreenActive: options?.alternateScreenActive === true,
  });
  renderer.feed(terminalData || "");
  renderer.finish();
  // A full-screen program owns the display. The main buffer may still hold
  // the shell prompt from before the alternate screen was entered.
  if (renderer.alternateScreenActive) return { line: "", column: 0 };
  return {
    line: renderer.getCursorLine(),
    column: renderer.col,
  };
}

function renderCursorBoundScreenText(terminalData, options) {
  const renderer = new TerminalTextRenderer({
    alternateScreenActive: options?.alternateScreenActive === true,
  });
  renderer.feed(terminalData || "");
  renderer.finish();
  if (renderer.alternateScreenActive) return null;
  const cursorRow = renderer.row;
  const cursorCol = renderer.col;
  for (let r = cursorRow + 1; r < renderer.lines.length; r += 1) {
    if (getTrimmedLineLength(renderer.lines[r]) > 0) {
      return null;
    }
  }
  const cursorLineCells = renderer.lines[cursorRow] || [];
  if (cursorLineCells[cursorCol]?.continuation) {
    return null;
  }
  for (let c = cursorCol; c < cursorLineCells.length; c += 1) {
    const cell = cursorLineCells[c];
    if (!cell || cell.continuation) continue;
    const ch = cell.ch || " ";
    if (ch !== " " && ch !== "\t") {
      return null;
    }
  }
  const cursorPrefix = cursorLineCells.slice(0, cursorCol).map(cellText).join("");
  const cursorLineText = cursorCol > cursorLineCells.length
    ? `${cursorPrefix}${" ".repeat(cursorCol - cursorLineCells.length)}`
    : cursorPrefix;
  const rawLines = [];
  const trimmedAboveLines = [];
  const startRow = Math.max(0, renderer.screenBaseRow || 0);
  for (let r = startRow; r < cursorRow; r += 1) {
    const lineText = (renderer.lines[r] || []).map(cellText).join("");
    rawLines.push(lineText);
    trimmedAboveLines.push(lineText.replace(/[ \t]+$/g, ""));
  }
  rawLines.push(cursorLineText);
  trimmedAboveLines.push(cursorLineText);
  return {
    rawText: rawLines.join("\n"),
    trimmedAboveText: trimmedAboveLines.join("\n"),
  };
}

// Alternate-screen transitions from TerminalTextRenderer, without a text
// buffer. Callers replay the bytes a rolling tail dropped so truncation
// cannot clear the guard.
function alternateScreenActiveAfter(text, alternateScreenActive) {
  let active = alternateScreenActive === true;
  if (!text) return active;
  let state = "normal";
  let escapeBuffer = "";

  for (const ch of text) {
    if (state === "esc") {
      if (ch === "[") {
        state = "csi";
        escapeBuffer = "";
        continue;
      }
      if (ch === "]") {
        state = "osc";
        continue;
      }
      if (ch === "c") active = false;
      state = "normal";
      continue;
    }
    if (state === "csi") {
      escapeBuffer += ch;
      if (CSI_FINAL_RE.test(ch)) {
        active = alternateScreenActiveFromCsi(escapeBuffer, active);
        state = "normal";
        escapeBuffer = "";
      }
      continue;
    }
    if (state === "osc") {
      if (ch === "\x07") state = "normal";
      else if (ch === "\x1b") state = "oscEsc";
      continue;
    }
    if (state === "oscEsc") {
      state = ch === "\\" ? "normal" : "osc";
      continue;
    }
    if (ch === "\x1b") {
      state = "esc";
      continue;
    }
    if (ch === "\x9b") {
      state = "csi";
      escapeBuffer = "";
    }
  }
  return active;
}

function alternateScreenActiveFromCsi(sequence, active) {
  const final = sequence.at(-1);
  if (final !== "h" && final !== "l") return active;
  const params = sequence.slice(0, -1);
  if (!params.includes("?")) return active;
  for (const part of params.replace(/[?><=]/g, "").split(";")) {
    if (part === "") continue;
    const mode = Number.parseInt(part, 10);
    if (mode === 47 || mode === 1047 || mode === 1049) return final === "h";
  }
  return active;
}

function terminalDataToHtmlContent(terminalData) {
  const renderer = new TerminalTextRenderer();
  renderer.feed(terminalData || "");
  renderer.finish();
  return renderer.toHtmlContent();
}

function createTerminalTextRenderer(options = {}) {
  return new TerminalTextRenderer(options);
}

function createReplaySgrTracker() {
  let style = createDefaultStyle();
  let hasUnmodeledSgr = false;

  return {
    apply(params) {
      const values = params === ""
        ? []
        : params.split(";").map((part) => {
          if (part === "") return undefined;
          if (!/^\d+$/.test(part)) return NaN;
          return Number.parseInt(part, 10);
        });
      const result = applySgrCodes(style, values);
      style = result.style;
      if (result.sawReset) hasUnmodeledSgr = result.sawUnmodeled;
      else if (result.sawUnmodeled) hasUnmodeledSgr = true;
    },
    hasActiveStyle() {
      return hasUnmodeledSgr || !isDefaultStyle(style);
    },
    toAnsiSgr() {
      return isDefaultStyle(style) ? "" : styleToAnsiSgr(style, false);
    },
    reset() {
      style = createDefaultStyle();
      hasUnmodeledSgr = false;
    },
  };
}

module.exports = {
  TerminalTextRenderer,
  createTerminalTextRenderer,
  createReplaySgrTracker,
  terminalDataToHtmlContent,
  terminalDataToPlainText,
  terminalCursorLine,
  terminalCursorState,
  renderCursorBoundScreenText,
  alternateScreenActiveAfter,
};

function applySgrCodes(currentStyle, values) {
  let style = { ...currentStyle };
  let sawUnmodeled = false;
  let sawReset = false;
  const codes = values.length > 0 ? values : [0];

  for (let i = 0; i < codes.length; i += 1) {
    const code = codes[i] ?? 0;

    if (code === 0) {
      style = createDefaultStyle();
      sawUnmodeled = false;
      sawReset = true;
    } else if (code === 1) {
      style.bold = true;
    } else if (code === 3) {
      style.italic = true;
    } else if (code === 4) {
      style.underline = true;
    } else if (code === 7) {
      style.inverse = true;
    } else if (code === 22) {
      style.bold = false;
    } else if (code === 23) {
      style.italic = false;
    } else if (code === 24) {
      style.underline = false;
    } else if (code === 27) {
      style.inverse = false;
    } else if (code >= 30 && code <= 37) {
      style.fg = ansiColorVar(code - 30);
    } else if (code === 39) {
      style.fg = null;
    } else if (code >= 40 && code <= 47) {
      style.bg = ansiColorVar(code - 40);
    } else if (code === 49) {
      style.bg = null;
    } else if (code >= 90 && code <= 97) {
      style.fg = ansiColorVar(8 + code - 90);
    } else if (code >= 100 && code <= 107) {
      style.bg = ansiColorVar(8 + code - 100);
    } else if ((code === 38 || code === 48) && codes[i + 1] === 5) {
      const color = colorFromAnsi256(codes[i + 2]);
      if (color) {
        if (code === 38) style.fg = color;
        else style.bg = color;
      }
      i += 2;
    } else if ((code === 38 || code === 48) && codes[i + 1] === 2) {
      const color = colorFromRgb(codes[i + 2], codes[i + 3], codes[i + 4]);
      if (color) {
        if (code === 38) style.fg = color;
        else style.bg = color;
      }
      i += 4;
    } else {
      sawUnmodeled = true;
    }
  }

  return { style, sawUnmodeled, sawReset };
}

function createDefaultStyle() {
  return {
    fg: null,
    bg: null,
    bold: false,
    italic: false,
    underline: false,
    inverse: false,
  };
}

function isDefaultStyle(style) {
  return !style || (
    !style.fg &&
    !style.bg &&
    !style.bold &&
    !style.italic &&
    !style.underline &&
    !style.inverse
  );
}

function colorToAnsiParams(color, isBackground) {
  if (!color) return [];
  const varMatch = ANSI_VAR_INDEX_RE.exec(color);
  if (varMatch) {
    const idx = Number.parseInt(varMatch[1], 10);
    if (idx >= 0 && idx <= 7) return [String((isBackground ? 40 : 30) + idx)];
    if (idx >= 8 && idx <= 15) return [String((isBackground ? 100 : 90) + (idx - 8))];
  }
  const hexMatch = HEX_COLOR_RE.exec(color);
  if (hexMatch) {
    const r = Number.parseInt(hexMatch[1], 16);
    const g = Number.parseInt(hexMatch[2], 16);
    const b = Number.parseInt(hexMatch[3], 16);
    return [isBackground ? "48" : "38", "2", String(r), String(g), String(b)];
  }
  return [];
}

function styleToAnsiSgr(style, resetFirst) {
  if (isDefaultStyle(style)) return "\x1b[0m";
  const params = resetFirst ? ["0"] : [];
  if (style.bold) params.push("1");
  if (style.italic) params.push("3");
  if (style.underline) params.push("4");
  if (style.inverse) params.push("7");
  params.push(...colorToAnsiParams(style.fg, false));
  params.push(...colorToAnsiParams(style.bg, true));
  return `\x1b[${params.join(";")}m`;
}

function renderLineAnsi(line) {
  const trimmedLength = getTrimmedLineLength(line);
  if (trimmedLength === 0) return "";
  const defaultStyle = createDefaultStyle();
  let activeStyle = defaultStyle;
  let out = "";
  for (let i = 0; i < trimmedLength; i += 1) {
    const cell = line[i] || createCell(" ", defaultStyle);
    if (cell.continuation) continue;
    const cellStyle = cell.style || defaultStyle;
    if (!stylesEqual(activeStyle, cellStyle)) {
      out += styleToAnsiSgr(cellStyle, !isDefaultStyle(activeStyle));
      activeStyle = cellStyle;
    }
    out += cell.ch;
  }
  if (!isDefaultStyle(activeStyle)) {
    out += "\x1b[0m";
  }
  return out;
}

function createCell(ch, style, options = {}) {
  return {
    ch,
    style,
    ...options,
  };
}

function cellText(cell) {
  return cell?.continuation ? "" : cell?.ch || " ";
}

function renderLinePlain(line) {
  return line.map(cellText).join("").replace(/[ \t]+$/g, "");
}

function normalizePositiveLimit(value) {
  if (typeof value !== "number" || !Number.isFinite(value) || value <= 0) {
    return Infinity;
  }
  return Math.floor(value);
}

function countLineCells(lines) {
  let total = 0;
  for (let i = 0; i < lines.length; i += 1) {
    total += lines[i].length;
  }
  return total;
}

function cloneLines(lines) {
  return lines.map((line) => {
    const clone = line.map((cell) => (cell ? { ...cell } : cell));
    if (line.timestamp !== undefined) clone.timestamp = line.timestamp;
    return clone;
  });
}

function trimTrailingBlankLines(lines) {
  let length = lines.length;
  while (length > 0 && getTrimmedLineLength(lines[length - 1]) === 0) {
    length -= 1;
  }
  return lines.slice(0, length);
}

function renderLineHtml(line) {
  let html = "";
  let runText = "";
  let runStyle = null;

  const flush = () => {
    if (!runText) return;
    const escaped = escapeHtml(runText);
    const style = styleToCss(runStyle);
    html += style ? `<span style="${style}">${escaped}</span>` : escaped;
    runText = "";
  };

  const trimmedLength = getTrimmedLineLength(line);
  for (let i = 0; i < trimmedLength; i += 1) {
    const cell = line[i] || createCell(" ", createDefaultStyle());
    if (cell.continuation) continue;
    if (!runStyle || !stylesEqual(runStyle, cell.style)) {
      flush();
      runStyle = cell.style;
    }
    runText += cell.ch;
  }
  flush();
  return html;
}

function getTrimmedLineLength(line) {
  let length = line.length;
  while (length > 0) {
    const cell = line[length - 1];
    if (cell?.continuation) break;
    const ch = cell?.ch || " ";
    if (ch !== " " && ch !== "\t") break;
    if (styleToCss(cell?.style)) break;
    length -= 1;
  }
  return length;
}

function styleToCss(style) {
  if (!style) return "";
  const declarations = [];
  let fg = style.inverse
    ? (style.bg || `var(--term-default-bg, ${DEFAULT_BACKGROUND})`)
    : style.fg;
  let bg = style.inverse
    ? (style.fg || `var(--term-default-fg, ${DEFAULT_FOREGROUND})`)
    : style.bg;
  // Theme the normal page foreground, but preserve the original color pair
  // when output supplies a background (including a foreground inverted into
  // one). Darkening foregrounds independently can make these runs unreadable.
  if (style.bg || (style.inverse && style.fg)) {
    const originalColor = (color) => color?.replace(/var\(--[\w-]+, (#[a-f0-9]{6})\)/g, "$1");
    fg = originalColor(fg) || DEFAULT_FOREGROUND;
    bg = originalColor(bg);
  } else if (fg?.startsWith("#")) {
    // The wrapper supplies a readable light variant for extended/true colors.
    fg = `var(--term-custom-${fg.slice(1)}, ${fg})`;
  }
  if (fg) declarations.push(`color: ${fg}`);
  if (bg) declarations.push(`background-color: ${bg}`);
  if (style.bold) declarations.push("font-weight: 700");
  if (style.italic) declarations.push("font-style: italic");
  if (style.underline) declarations.push("text-decoration: underline");
  return declarations.join("; ");
}

function stylesEqual(a, b) {
  return (
    a.fg === b.fg &&
    a.bg === b.bg &&
    a.bold === b.bold &&
    a.italic === b.italic &&
    a.underline === b.underline &&
    a.inverse === b.inverse
  );
}

function colorFromAnsi256(value) {
  if (!Number.isInteger(value) || value < 0 || value > 255) return null;
  if (value < 16) return ansiColorVar(value);
  if (value < 232) {
    const n = value - 16;
    const r = Math.floor(n / 36);
    const g = Math.floor((n % 36) / 6);
    const b = n % 6;
    return colorFromRgb(colorCubeValue(r), colorCubeValue(g), colorCubeValue(b));
  }
  const level = 8 + (value - 232) * 10;
  return colorFromRgb(level, level, level);
}

function colorCubeValue(n) {
  return n === 0 ? 0 : 55 + n * 40;
}

function colorFromRgb(r, g, b) {
  if (![r, g, b].every((part) => Number.isInteger(part) && part >= 0 && part <= 255)) {
    return null;
  }
  return `#${hex2(r)}${hex2(g)}${hex2(b)}`;
}

function hex2(value) {
  return value.toString(16).padStart(2, "0");
}

function escapeHtml(str) {
  return str
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#039;");
}

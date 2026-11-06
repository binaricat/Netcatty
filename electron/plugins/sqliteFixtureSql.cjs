"use strict";
// Only anonymous positional placeholders are supported in this experimental slice.
// SQL semantics and read/write authority are always checked by SQLite itself.
function bindingCount(sql) {
  let count = 0;
  for (let i = 0; i < sql.length; i++) {
    const ch = sql[i]; const next = sql[i + 1];
    if (ch === "-" && next === "-") { while (i < sql.length && sql[i] !== "\n") i++; }
    else if (ch === "/" && next === "*") { i += 2; while (i < sql.length && !(sql[i] === "*" && sql[i + 1] === "/")) i++; i++; }
    else if (["'", '"', "`", "["].includes(ch)) {
      const end = ch === "[" ? "]" : ch;
      for (i++; i < sql.length; i++) if (sql[i] === end) { if (ch !== "[" && sql[i + 1] === end) i++; else break; }
    } else if (ch === "?") { if (/[0-9]/.test(next ?? "")) throw new Error("Numbered bindings unavailable"); count++; }
    else if ([":", "$", "@"].includes(ch)) throw new Error("Named bindings unavailable");
  }
  return count;
}
module.exports = { bindingCount };

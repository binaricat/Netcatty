// Local, model-scoped completion. The worker receives only the options
// supplied by the author. Never ask the host or a network service for more.
import { extractSqlTableAliases } from '../../dist/sqlStatement.js';

export const DEFAULT_SQL_KEYWORDS = [
  'SELECT', 'FROM', 'WHERE', 'INSERT', 'INTO', 'VALUES', 'UPDATE', 'SET', 'DELETE',
  'CREATE', 'ALTER', 'DROP', 'TABLE', 'INDEX', 'VIEW', 'JOIN', 'LEFT JOIN', 'RIGHT JOIN',
  'INNER JOIN', 'FULL OUTER JOIN', 'ON', 'GROUP BY', 'ORDER BY', 'HAVING', 'LIMIT',
  'OFFSET', 'DISTINCT', 'AS', 'AND', 'OR', 'NOT', 'IN', 'IS NULL', 'IS NOT NULL',
  'BETWEEN', 'LIKE', 'ILIKE', 'CASE', 'WHEN', 'THEN', 'ELSE', 'END', 'UNION', 'UNION ALL',
  'WITH', 'EXPLAIN', 'ANALYZE', 'BEGIN', 'COMMIT', 'ROLLBACK', 'RETURNING', 'PRIMARY KEY',
  'FOREIGN KEY', 'REFERENCES', 'DEFAULT', 'CASCADE', 'COUNT', 'SUM', 'AVG', 'MIN', 'MAX',
];

const keywords = new Set(['sql', 'pgsql', 'mysql']);
export function supportsCompletion(language) {
  return keywords.has(language);
}

export function complete(value, caret, schema) {
  // Scan backward only once. Searching a long unbroken pasted line with
  // an unanchored suffix regexp can revisit every prefix on each key.
  if (!Number.isInteger(caret) || caret < 0 || caret > value.length) return null;
  let start = caret;
  while (start > 0 && /[\w$]/.test(value[start - 1])) start--;
  const prefix = value.slice(start, caret).toLowerCase();
  let end = start;
  while (end > 0 && /[ \t]/.test(value[end - 1])) end--;
  let qualifier;
  if (value[end - 1] === '.') {
    end--;
    if (value[end - 1] === '"' || value[end - 1] === '`') end--;
    let at = end;
    while (at > 0 && /[\w$]/.test(value[at - 1])) at--;
    if (at < end && /[a-zA-Z_]/.test(value[at])) qualifier = value.slice(at, end).toLowerCase();
  }
  const items = [];
  const seen = new Set();
  function add(label, detail, insert = label) {
    if (!label || !label.toLowerCase().startsWith(prefix) || items.length >= 8 || seen.has(label)) return;
    seen.add(label);
    items.push({ label, detail, insert });
  }
  const tables = schema?.tables ?? [];
  if (qualifier) {
    const name = (extractSqlTableAliases(value).get(qualifier) ?? qualifier).toLowerCase();
    for (const table of tables) {
      if (table.schema?.toLowerCase() === qualifier) add(table.name, table.schema + ' table');
      if (table.name.toLowerCase() === name) {
        for (const col of table.columns ?? []) {
          add(col.name, table.name + (col.type ? ' (' + col.type + ')' : ''));
          if (items.length >= 8) break;
        }
      }
      if (items.length >= 8) break;
    }
  } else {
    for (const table of tables) {
      const detail = table.schema ? 'Table (' + table.schema + ')' : 'Table';
      if (table.schema) add(table.schema + '.' + table.name, detail);
      add(table.name, detail);
      if (items.length >= 8) break;
    }
    for (const table of tables) {
      if (items.length >= 8) break;
      for (const col of table.columns ?? []) {
        add(col.name, table.name + (col.type ? ' (' + col.type + ')' : ''));
        if (items.length >= 8) break;
      }
    }
    for (const fn of schema?.functions ?? []) {
      if (typeof fn === 'string') add(fn, 'Function', fn + '()');
      else add(fn.name, fn.detail ?? 'Function', fn.insertText ?? fn.name + '()');
      if (items.length >= 8) break;
    }
    for (const word of schema?.keywords?.length ? schema.keywords : DEFAULT_SQL_KEYWORDS) {
      add(word, 'Keyword');
      if (items.length >= 8) break;
    }
  }
  if (!items.length) return null;
  return { items, start, caret, value, active: 0 };
}

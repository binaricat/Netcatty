// Build-time only. The plugin bundle receives compact data, never the CSS parser.
import * as css from 'css-tree';
import { isHalfTurnTransform, styleDiagnostics } from './styles-diagnostics.mjs';
import { supportedScrollbar, supportedScrollbarPart } from './scrollbar-pseudo.mjs';

const pseudo = new Set([
  'before',
  'after',
  'placeholder',
  '-webkit-scrollbar',
  '-webkit-scrollbar-thumb',
  '-webkit-scrollbar-track',
  '-webkit-scrollbar-corner',
]);
const states = new Set([
  'first-child',
  'last-child',
  'only-child',
  'hover',
  'active',
  'disabled',
  'enabled',
  'checked',
  'focus',
  'focus-visible',
  'focus-within',
  'root',
]);
const relations = new Set([' ', '>', '+', '~']);

// The selector budget is shared with :not/:is/:where branches, keeping a
// specificity column below 256 and bounding recursive work at build time.
function selector(part, budget = { left: 128 }, depth = 0) {
  if (depth > 8) return null;
  const chain = [];
  let tests = [];
  let specificity = 0;
  let key = '*';
  let target = '';
  let thumbHover = false;
  for (const item of part.children) {
    if (--budget.left < 0) return null;
    const { name, type } = item;
    if (target === '-webkit-scrollbar-thumb' || target === '-webkit-scrollbar-track') {
      // :hover before ::thumb belongs to the scroller, after it to the handle.
      if (
        target !== '-webkit-scrollbar-thumb' || thumbHover ||
        type !== 'PseudoClassSelector' || name !== 'hover' || item.children
      ) return null;
      thumbHover = true;
      specificity += 256;
    } else if (type === 'Combinator') {
      if (!relations.has(name) || !tests.length || target) return null;
      chain.push([tests, name]);
      tests = [];
      key = '*';
    } else if (type === 'TypeSelector') {
      if (name.includes('|')) return null;
      const tag = name.toLowerCase();
      tests.push(['tag', tag]);
      if (tag !== '*') {
        specificity++;
        key = tag;
      }
    } else if (type === 'IdSelector') {
      tests.push(['id', name]);
      specificity += 65536;
      key = '#' + name;
    } else if (type === 'ClassSelector') {
      tests.push(['class', name]);
      specificity += 256;
      if (!key.startsWith('#')) key = '.' + name;
    } else if (type === 'AttributeSelector') {
      if (name.name.includes('|') || (item.flags && !['i', 's'].includes(item.flags))) return null;
      tests.push([
        'attr',
        name.name,
        item.matcher,
        item.value?.value ?? item.value?.name ?? '',
        item.flags === 'i',
      ]);
      specificity += 256;
    } else if (type === 'PseudoElementSelector' && pseudo.has(name) && !target && !item.children) {
      target = name;
      specificity++;
    } else if (type === 'PseudoClassSelector' && states.has(name) && !item.children) {
      tests.push(['state', name]);
      specificity += 256;
    } else if (type === 'PseudoClassSelector' && ['is', 'where', 'not'].includes(name)) {
      const list = item.children?.first;
      if (list?.type !== 'SelectorList') return null;
      const branches = [];
      let max = 0;
      for (const child of list.children) {
        const branch = selector(child, budget, depth + 1);
        if (!branch || branch.target) return null;
        branches.push(branch.chain);
        max = Math.max(max, branch.specificity);
      }
      if (!branches.length) return null;
      if (name !== 'where') specificity += max;
      tests.push([name, branches]);
    } else return null;
  }
  if (!tests.length && !target) return null;
  chain.push([tests, '']);
  return { key, chain, specificity, target, ...(thumbHover ? { thumbHover } : {}) };
}

export function compileRules(text, file, diagnostics = [], usage) {
  const result = [];
  const candidates = [];
  const clippedThumbs = new Set();
  const subjects = new Map();
  const absoluteClasses = new Set();
  const nonAbsoluteClasses = new Set();
  const absoluteModifierClasses = new Set();
  const trackedSubjects = new Set([
    'resize',
    'filter',
    'accent-color',
    'transform',
    'pointer-events',
    'vertical-align',
    'z-index',
    'top',
    'right',
    'bottom',
    'left',
  ]);
  const formControls = new Set(['input', 'textarea', 'select']);
  function report(node, feature, layer, details) {
    const { line, column } = node.loc.start;
    diagnostics.push({ file, line, column, feature, layer, ...details });
  }
  function walk(block, conditions) {
    for (const rule of block.children) {
      if (
        rule.type === 'Atrule' &&
        ['media', 'container'].includes(rule.name) &&
        rule.block &&
        rule.prelude
      ) {
        const query = css.generate(rule.prelude);
        const m = /^\((min|max)-(width|height):\s*(\d+(?:\.\d+)?)px\)$/i.exec(query);
        if (!m || conditions.length >= 8) {
          report(rule, '@' + rule.name + ' ' + query, 'condition');
          continue;
        }
        // Both reference and preview surfaces establish an inline-size
        // container. Block-size queries still lack a measured container height.
        if (rule.name === 'container' && m[2] !== 'width') report(rule, '@container', 'render');
        const dimension = rule.name === 'media' ? 'viewport' : 'container';
        const axis = dimension + (m[2] === 'width' ? 'Width' : 'Height');
        walk(rule.block, [...conditions, [axis, m[1], Number(m[3])]]);
        continue;
      }
      if (rule.type !== 'Rule' || rule.prelude.type !== 'SelectorList') {
        report(rule, rule.name ?? rule.type, 'rule');
        continue;
      }
      const declarations = [];
      for (const d of rule.block.children) {
        if (d.type !== 'Declaration' || d.value.type !== 'Value') {
          report(d, d.property ?? d.type, 'declaration');
          continue;
        }
        const property = d.property.startsWith('--') ? d.property : d.property.toLowerCase();
        // Keep token boundaries such as "0 -3px" (css-tree minifies to
        // "0-3px", which downstream dimension parsers cannot split).
        const { start, end } = d.value.loc;
        const raw = text.slice(start.offset, end.offset).trim();
        const value = raw.includes('/*') ? css.generate(d.value) : raw;
        candidates.push([property, value, d, declarations]);
        declarations.push([property, value, Boolean(d.important)]);
      }
      let position;
      for (const [key, value] of declarations) if (key === 'position') position = value;
      let onlyThumbs = true;
      const targets = [];
      for (const part of rule.prelude.children) {
        const compiled = selector(part);
        const subject = compiled && !compiled.target ? compiled.chain.at(-1)[0] : [];
        targets.push(subject);
        if (position && compiled && !compiled.target) {
          if (position === 'absolute') {
            for (const [kind, name] of subject) if (kind === 'class') absoluteModifierClasses.add(name);
            if (!conditions.length && compiled.chain.length === 1 && subject.length === 1 && subject[0][0] === 'class')
              absoluteClasses.add(subject[0][1]);
          } else {
            for (const [kind, name] of subject) if (kind === 'class') nonAbsoluteClasses.add(name);
          }
        }
        if (compiled?.target !== '-webkit-scrollbar-thumb') onlyThumbs = false;
        if (!compiled) report(part, css.generate(part), 'selector');
        else {
          const generated = ['before', 'after'].includes(compiled.target);
          const tag = compiled.chain.at(-1)[0].find(([kind]) => kind === 'tag')?.[1];
          const replaced = ['img', 'input', 'select', 'textarea', 'hr'].includes(tag);
          const placeholder =
            compiled.target === 'placeholder' &&
            (!tag || ['input', 'textarea', '*'].includes(tag)) &&
            declarations.every(([key]) => key === 'color' || key.startsWith('--'));
          const scrollbar =
            compiled.target === '-webkit-scrollbar'
              ? supportedScrollbar(declarations)
              : supportedScrollbarPart(compiled, declarations);
          if (!scrollbar) onlyThumbs = false;
          if (compiled.target && !placeholder && ((!generated && !scrollbar) || replaced))
            report(part, '::' + compiled.target, 'render');
          // Fields use their own native text drawing, not Text nodes.
          if (['input', 'select', 'textarea', 'option'].includes(tag) &&
              declarations.some(([name]) => name === 'letter-spacing'))
            report(part, 'letter-spacing on ' + tag, 'render');
          if (!generated && declarations.some(([name]) => name === 'content'))
            report(part, 'content on element', 'render');
          if (declarations.length) result.push({ ...compiled, conditions, declarations });
        }
      }
      if (onlyThumbs) clippedThumbs.add(declarations);
      if (declarations.some(([key]) => trackedSubjects.has(key)))
        subjects.set(declarations, targets);
    }
  }
  walk(css.parse(text, { positions: true, parseCustomProperty: true }), []);
  for (const name of nonAbsoluteClasses) {
    absoluteClasses.delete(name);
    absoluteModifierClasses.delete(name);
  }
  const { check, hint } = styleDiagnostics(candidates);
  const allMatchTag = (targets, tag, map) =>
    targets.length > 0 && targets.every((tests) => {
      const explicit = tests.find(([kind, name]) => kind === 'tag' && name !== '*');
      if (explicit) return explicit[1] === tag;
      return tests.some(([kind, name]) => kind === 'class' && map?.get(name) === tag);
    });
  const allHaveClassIn = (targets, set) =>
    targets.length > 0 && targets.every((tests) =>
      tests.some(([kind, name]) => kind === 'class' && set.has(name)));
  for (const [property, value, node, declarations] of candidates) {
    if (property === 'accent-color') {
      // A generic input selector may also target range and radio controls.
      const targets = subjects.get(declarations);
      const only = targets.length && targets.every((tests) =>
        tests.some(([kind, tag]) => kind === 'tag' && tag === 'input') &&
        tests.some(([kind, name, op, type]) =>
          kind === 'attr' && name === 'type' && op === '=' && type === 'checkbox'));
      if (!only || !check(property, value, declarations, 'checkbox')) report(node, property, 'render');
      continue;
    }
    if (property === 'resize' || property === 'filter' ||
        (property === 'transform' && isHalfTurnTransform(value))) {
      if (value === 'none') continue;
      const tag = property === 'resize' ? 'textarea' : 'img';
      const targets = subjects.get(declarations);
      const explicitImg = tag === 'img' && targets.some((tests) =>
        tests.some(([kind, name]) => kind === 'tag' && name === 'img'));
      const verify = (classes, observed) => {
        const only = allMatchTag(targets, tag, classes);
        if (!check(property, value, declarations, only ? tag : undefined)) {
          const observedOnlyImg = tag === 'img' && allMatchTag(targets, 'img', observed);
          report(node, property, 'render', hint(property, value, declarations, { explicitImg, observedOnlyImg }));
        }
      };
      if (usage && targets.some((tests) => tests.some(([kind]) => kind === 'class')))
        usage.defer(verify);
      else verify();
      continue;
    }
    if (property === 'background-clip' && clippedThumbs.has(declarations)) continue;
    const targets = subjects.get(declarations) ?? [];
    const context = {
      alwaysAbsolute: allHaveClassIn(targets, absoluteClasses),
      hasAbsoluteModifier: allHaveClassIn(targets, absoluteModifierClasses),
      includesFormControl: targets.some((tests) =>
        tests.some(([kind, name]) => kind === 'tag' && formControls.has(name))),
      onlyTableCells: targets.length > 0 && targets.every((tests) => {
        const explicit = tests.find(([kind, name]) => kind === 'tag' && name !== '*');
        return explicit && (explicit[1] === 'td' || explicit[1] === 'th');
      }),
    };
    if (!check(property, value, declarations, undefined, context)) {
      report(node, property, 'render', hint(property, value, declarations, context));
    }
  }
  return result;
}

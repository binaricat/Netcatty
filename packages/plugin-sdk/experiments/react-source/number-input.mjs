// Only HTML floating-point syntax is valid here. Number() alone accepts
// whitespace, hex literals and a leading plus sign, unlike a number field.
function numeric(value) {
  if (typeof value !== 'string' || !/^-?(?:\d+(?:\.\d+)?|\.\d+)(?:[eE][+-]?\d+)?$/.test(value)) return;
  const n = Number(value);
  if (Number.isFinite(n)) return n;
}

export function numberRules(attrs) {
  const min = String(attrs.min ?? '');
  const max = String(attrs.max ?? '');
  const step = String(attrs.step ?? '');
  const lower = numeric(min);
  const increment = numeric(step);
  return {
    min,
    max,
    step,
    required: !!attrs.required,
    lower,
    upper: numeric(max),
    base: lower ?? numeric(String(attrs.defaultValue ?? attrs.value ?? '')) ?? 0,
    increment: step.toLowerCase() === 'any' ? undefined : increment > 0 ? increment : 1,
  };
}

// Work on a common decimal grid, so step 0.1 from 0.2 lands exactly at 0.3.
// Only normalized finite JS numbers reach this conversion. This bounds both
// the coefficients and the exponents independently of the source strings.
function decimal(value) {
  if (value === undefined) return;
  const [mantissa, exponent = '0'] = String(value).split('e');
  const [whole, fraction = ''] = mantissa.split('.');
  return { units: BigInt(whole + fraction), exponent: Number(exponent) - fraction.length };
}

function grid(value, rules) {
  const parts = [value, rules.base, rules.increment, rules.lower, rules.upper].map(decimal);
  const exponent = Math.min(...parts.map((part) => part?.exponent ?? 0));
  const [point, base, step, min, max] = parts.map(
    (part) => part && part.units * 10n ** BigInt(part.exponent - exponent),
  );
  const remainder = (n) => (((n - base) % step) + step) % step;
  return {
    point,
    step,
    exponent,
    remainder: remainder(point),
    min,
    max: max == null ? undefined : max - remainder(max),
  };
}

function checkValidity() {
  return !this.willValidate || this.validity.valid;
}

// Ordinary edits are never clamped or rounded. Callers can inspect the
// validation status while the user is still typing a value below the minimum.
export function numberSnapshot(state, rules) {
  const raw = typeof state.value === 'string' ? state.value : '';
  const n = numeric(raw);
  const badInput = n === undefined && raw !== '';
  const valueMissing = rules.required && n === undefined;
  const rangeUnderflow = n < rules.lower;
  const rangeOverflow = n > rules.upper;
  const stepMismatch = n !== undefined && rules.increment !== undefined && grid(n, rules).remainder !== 0n;
  state.value = n === undefined ? '' : raw;
  state.valueAsNumber = n ?? NaN;
  state.min = rules.min;
  state.max = rules.max;
  state.step = rules.step;
  state.required = rules.required;
  state.selectionStart = state.selectionEnd = null;
  state.willValidate = !state.readOnly && !state.disabled;
  state.validity = {
    badInput,
    valueMissing,
    rangeUnderflow,
    rangeOverflow,
    stepMismatch,
    valid: !(badInput || valueMissing || rangeUnderflow || rangeOverflow || stepMismatch),
  };
  state.checkValidity = checkValidity;
}

// Default keyboard editing runs after keydown propagation. Emit only a real
// change, without mutating an earlier snapshot or the controlled JSX value.
export function numberStep(event, rules) {
  if (
    event.defaultPrevented ||
    event.isComposing ||
    event.ctrlKey ||
    event.altKey ||
    event.metaKey ||
    event.shiftKey
  )
    return;
  const upward = event.key === 'ArrowUp';
  if ((!upward && event.key !== 'ArrowDown') || rules.increment === undefined || rules.lower >= rules.upper)
    return;
  const previous = numeric(event.target.value);
  const current = previous ?? 0;
  const { point, step, exponent, remainder, min, max } = grid(current, rules);
  let next = upward ? point + step - remainder : point - (remainder || step);
  if (min !== undefined && next < min) next = min;
  if (max !== undefined && next > max) next = max;
  const result = Number(String(next) + 'e' + exponent);
  if (!Number.isFinite(result) || result === previous || (upward ? result < current : result > current))
    return;
  return String(result);
}

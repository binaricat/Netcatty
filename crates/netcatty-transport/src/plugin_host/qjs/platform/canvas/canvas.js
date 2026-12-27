// A write-only subset of OffscreenCanvas for standalone vector art. Commands
// stay in the worker's JS heap until export. No host surfaces or image sources.
(render) => {
  const stringify = JSON.stringify;
  const finite = Number.isFinite;
  const parseColor = (value) => {
    if (typeof value !== 'string' || !/^#(?:[0-9a-f]{6}|[0-9a-f]{8})$/i.test(value))
      throw new TypeError('Expected #rrggbb or #rrggbbaa');
    return Number('0x' + value.slice(1) + (value.length === 7 ? 'ff' : ''));
  };
  function dimension(n) {
    if (!Number.isInteger(n) || n < 0 || n > 4096) throw new RangeError('Invalid canvas size');
    return n;
  }
  function coord(n) {
    if (!finite(n) || Math.abs(n) > 16384) throw new RangeError('Invalid coordinate');
    return n;
  }
  class Gradient {
    #top;
    #bottom;
    #first;
    #last;
    constructor(x0, y0, x1, y1) {
      if (coord(x0) !== coord(x1) || coord(y0) >= coord(y1))
        throw new RangeError('Expected a vertical gradient');
      this.#top = y0;
      this.#bottom = y1;
    }
    addColorStop(offset, color) {
      if (offset === 0 && this.#first === undefined) this.#first = parseColor(color);
      else if (offset === 1 && this.#last === undefined) this.#last = parseColor(color);
      else throw new RangeError('Expected two distinct endpoint stops');
    }
    static snapshot(style, scale) {
      if (!(style instanceof Gradient)) return { color: parseColor(style) };
      if (style.#first === undefined || style.#last === undefined)
        throw new TypeError('Missing gradient endpoint');
      return {
        color: style.#first,
        gradient: { top: coord(style.#top * scale), bottom: coord(style.#bottom * scale), end: style.#last },
      };
    }
  }
  class Context {
    #queue;
    #scale;
    #count;
    #dash;
    #segments;
    #chars;
    #path;
    #circle;
    constructor() {
      this.reset();
    }
    reset() {
      this.#queue = [];
      this.#scale = 1;
      this.#dash = undefined;
      this.#count = this.#chars = this.#segments = 0;
      this.beginPath();
      this.fillStyle = this.strokeStyle = '#000000';
      this.lineWidth = 1;
      this.font = '10px sans-serif';
      this.textAlign = 'start';
    }
    scale(x, y) {
      if (!finite(x) || x !== y || x <= 0 || this.#scale * x > 4 || this.#scale * x < 0.25)
        throw new RangeError('Only uniform scale is supported');
      this.#scale *= x;
    }
    setLineDash(pattern) {
      if (!Array.isArray(pattern) || (pattern.length !== 0 && pattern.length !== 2))
        throw new TypeError('Expected a dash and gap');
      const next = pattern.length ? [pattern[0], pattern[1]] : undefined;
      if (next?.some(n => !finite(n) || n < 1 || n > 1024))
        throw new RangeError('Invalid dash pattern');
      this.#dash = next;
    }
    createLinearGradient(x0, y0, x1, y1) {
      return new Gradient(x0, y0, x1, y1);
    }
    beginPath() {
      this.#path = [];
      this.#circle = null;
    }
    moveTo(x, y) {
      if (this.#circle || this.#path.length) throw new TypeError('Expected a single subpath');
      this.lineTo(x, y);
    }
    lineTo(x, y) {
      if (this.#circle || this.#path.length >= 4096) throw new RangeError('Invalid path');
      this.#path.push(coord(x) * this.#scale, coord(y) * this.#scale);
    }
    arc(x, y, r, start, end, ccw = false) {
      if (
        this.#circle ||
        this.#path.length ||
        ccw ||
        start !== 0 ||
        end !== Math.PI * 2 ||
        !finite(r) ||
        r <= 0
      )
        throw new TypeError('Only standalone circles are supported');
      this.#circle = { x: coord(x) * this.#scale, y: coord(y) * this.#scale, r: r * this.#scale };
    }
    #record(op, count) {
      if (this.#queue.length >= 4096 || this.#count + count > 65536)
        throw new RangeError('Drawing is too large');
      this.#count += count;
      this.#queue.push(op);
    }
    fillRect(x, y, w, h) {
      const k = this.#scale;
      this.#record(
        {
          op: 'rect',
          x: coord(x) * k,
          y: coord(y) * k,
          w: coord(w) * k,
          h: coord(h) * k,
          color: parseColor(this.fillStyle),
        },
        4,
      );
    }
    fill() {
      if (this.#circle) this.#record({ op: 'circle', ...this.#circle, color: parseColor(this.fillStyle) }, 2);
      else if (this.#path.length >= 6)
        this.#record(
          { op: 'path', points: this.#path.slice(), ...Gradient.snapshot(this.fillStyle, this.#scale) },
          this.#path.length,
        );
    }
    stroke() {
      if (this.#circle || !finite(this.lineWidth) || this.lineWidth <= 0)
        throw new RangeError('Invalid stroke');
      if (this.#path.length >= 4) {
        let dash, segments = 0;
        if (this.#dash) {
          if (this.#path.length !== 4) throw new RangeError('Only straight lines may be dashed');
          const [x, y, u, v] = this.#path;
          dash = this.#dash.map(n => n * this.#scale);
          segments = Math.ceil(Math.hypot(u - x, v - y) / (dash[0] + dash[1]));
          if (!finite(segments) || segments > 2048 || this.#segments + segments > 16384)
            throw new RangeError('Too many dashes');
        }
        this.#record(
          {
            op: 'path',
            points: this.#path.slice(),
            color: parseColor(this.strokeStyle),
            width: this.lineWidth * this.#scale,
            dash,
          },
          this.#path.length,
        );
        this.#segments += segments;
      }
    }
    fillText(text, x, y) {
      this.fillRotatedText(text, x, y, 0);
    }
    fillRotatedText(text, x, y, angle) {
      if (!finite(angle) || Math.abs(angle) > 180) throw new RangeError('Invalid rotation');
      const size = typeof this.font === 'string' && /^(\d+(?:\.\d+)?)px sans-serif$/.exec(this.font);
      if (!size || typeof text !== 'string' || text.length > 1024 || this.#chars + text.length > 4096)
        throw new RangeError('Invalid font or text');
      this.#chars += text.length;
      this.#record(
        {
          op: 'text',
          angle,
          text,
          x: coord(x) * this.#scale,
          y: coord(y) * this.#scale,
          align: this.textAlign,
          size: Number(size[1]) * this.#scale,
          color: parseColor(this.fillStyle),
        },
        0,
      );
    }
    static png(context, width, height) {
      return render(width, height, stringify(context.#queue));
    }
  }
  globalThis.OffscreenCanvas = class OffscreenCanvas {
    #width;
    #height;
    #context = new Context();
    constructor(width, height) {
      this.#width = dimension(width);
      this.#height = dimension(height);
    }
    get width() {
      return this.#width;
    }
    get height() {
      return this.#height;
    }
    set width(w) {
      this.#width = dimension(w);
      this.#context.reset();
    }
    set height(h) {
      this.#height = dimension(h);
      this.#context.reset();
    }
    getContext(kind) {
      return kind === '2d' ? this.#context : null;
    }
    async convertToBlob({ type = 'image/png' } = {}) {
      if (type !== 'image/png') throw new TypeError('Only PNG is supported');
      const bytes = Context.png(this.#context, this.#width, this.#height);
      return Object.freeze({
        type,
        size: bytes.byteLength,
        async arrayBuffer() {
          return bytes.slice(0);
        },
      });
    }
  };
};

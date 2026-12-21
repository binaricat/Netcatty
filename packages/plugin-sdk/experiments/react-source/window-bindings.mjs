// esbuild replaces only these free member expressions. There is no window
// object, browser access, global target or cross-view input subscription.
import { currentView } from './view-events.mjs';
const add = (...args) => currentView().add(...args);
const remove = (...args) => currentView().remove(...args);
const later = (...args) => currentView().schedule(false, ...args);
const repeat = (...args) => currentView().schedule(true, ...args);
const cancel = (id) => currentView().cancel(id);
// Project a single method, without supplying navigator or clipboard reads.
const write = async (text) => currentView().writeText(text);
export {
  write as 'navigator.clipboard.writeText',
  add as 'window.addEventListener',
  remove as 'window.removeEventListener',
  later as 'window.setTimeout',
  repeat as 'window.setInterval',
  cancel as 'window.clearTimeout',
  cancel as 'window.clearInterval',
};

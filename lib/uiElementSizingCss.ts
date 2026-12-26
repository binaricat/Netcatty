import {
  buildUIElementSizingCss,
  type UIElementSizingSettings,
} from '../domain/uiElementSizing';

const UI_ELEMENT_SIZING_STYLE_ID = 'netcatty-ui-sizing-css';
const CUSTOM_CSS_STYLE_ID = 'netcatty-custom-css';

/**
 * Apply device-local UI element sizing rules to document.head.
 * Always inserts before `#netcatty-custom-css` so user Custom CSS retains
 * higher cascade precedence.
 */
export function applyUIElementSizingToDocument(settings: UIElementSizingSettings): void {
  if (typeof document === 'undefined') return;

  const css = buildUIElementSizingCss(settings);
  let styleEl = document.getElementById(UI_ELEMENT_SIZING_STYLE_ID) as HTMLStyleElement | null;

  if (!css) {
    styleEl?.remove();
    return;
  }

  if (!styleEl) {
    styleEl = document.createElement('style');
    styleEl.id = UI_ELEMENT_SIZING_STYLE_ID;
    const customCssEl = document.getElementById(CUSTOM_CSS_STYLE_ID);
    if (customCssEl && customCssEl.parentNode === document.head) {
      document.head.insertBefore(styleEl, customCssEl);
    } else {
      document.head.appendChild(styleEl);
    }
  }
  styleEl.textContent = css;
}

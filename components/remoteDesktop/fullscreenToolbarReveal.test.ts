import assert from 'node:assert/strict';
import test from 'node:test';
import {
  evaluateFullscreenToolbarPointerMove,
  FULLSCREEN_TOOLBAR_KEEP_OPEN_Y_PX,
  FULLSCREEN_TOOLBAR_TOP_EDGE_PX,
  hasOpenToolbarPopover,
  isEventTargetInsideToolbarOrPopover,
  isPointerInFullscreenKeepOpenBand,
  isPointerInFullscreenTopEdge,
  type FullscreenToolbarRect,
} from './fullscreenToolbarReveal';

const FULLSCREEN_RECT: FullscreenToolbarRect = {
  top: 0,
  left: 0,
  right: 1920,
  width: 1920,
};

test('isPointerInFullscreenTopEdge detects only unpressed pointers within the top-edge threshold', () => {
  assert.equal(
    isPointerInFullscreenTopEdge({ clientX: 960, clientY: 0, buttons: 0 }, FULLSCREEN_RECT),
    true,
  );
  assert.equal(
    isPointerInFullscreenTopEdge(
      { clientX: 100, clientY: FULLSCREEN_TOOLBAR_TOP_EDGE_PX, buttons: 0 },
      FULLSCREEN_RECT,
    ),
    true,
  );
  assert.equal(
    isPointerInFullscreenTopEdge(
      { clientX: 100, clientY: FULLSCREEN_TOOLBAR_TOP_EDGE_PX + 1, buttons: 0 },
      FULLSCREEN_RECT,
    ),
    false,
  );
  // Dragging tabs or snapping windows at y = 0 must never trigger reveal.
  assert.equal(
    isPointerInFullscreenTopEdge({ clientX: 500, clientY: 0, buttons: 1 }, FULLSCREEN_RECT),
    false,
  );
  // Outside horizontal bounds of fullscreen container.
  assert.equal(
    isPointerInFullscreenTopEdge({ clientX: -5, clientY: 1, buttons: 0 }, FULLSCREEN_RECT),
    false,
  );
  assert.equal(
    isPointerInFullscreenTopEdge({ clientX: 1925, clientY: 1, buttons: 0 }, FULLSCREEN_RECT),
    false,
  );
  // Non-finite coordinates are rejected.
  assert.equal(
    isPointerInFullscreenTopEdge({ clientX: Number.NaN, clientY: 0, buttons: 0 }, FULLSCREEN_RECT),
    false,
  );
});

test('isPointerInFullscreenTopEdge respects offset container top and unmeasured fallback', () => {
  const offsetRect: FullscreenToolbarRect = {
    top: 24,
    left: 100,
    right: 1100,
    width: 1000,
  };
  assert.equal(
    isPointerInFullscreenTopEdge({ clientX: 500, clientY: 26, buttons: 0 }, offsetRect),
    true,
  );
  assert.equal(
    isPointerInFullscreenTopEdge({ clientX: 500, clientY: 30, buttons: 0 }, offsetRect),
    false,
  );
  // Unmeasured rect (e.g. JSDOM default width=0) falls back to viewport clientY.
  assert.equal(
    isPointerInFullscreenTopEdge({ clientX: 200, clientY: 2, buttons: 0 }, { top: 0, left: 0, right: 0, width: 0 }),
    true,
  );
  assert.equal(
    isPointerInFullscreenTopEdge({ clientX: 200, clientY: 10, buttons: 0 }, null),
    false,
  );
});

test('isPointerInFullscreenKeepOpenBand covers the revealed pill travel band', () => {
  assert.equal(
    isPointerInFullscreenKeepOpenBand({ clientX: 600, clientY: 20, buttons: 0 }, FULLSCREEN_RECT),
    true,
  );
  assert.equal(
    isPointerInFullscreenKeepOpenBand(
      { clientX: 600, clientY: FULLSCREEN_TOOLBAR_KEEP_OPEN_Y_PX, buttons: 0 },
      FULLSCREEN_RECT,
    ),
    true,
  );
  assert.equal(
    isPointerInFullscreenKeepOpenBand(
      { clientX: 600, clientY: FULLSCREEN_TOOLBAR_KEEP_OPEN_Y_PX + 1, buttons: 0 },
      FULLSCREEN_RECT,
    ),
    false,
  );
});

test('evaluateFullscreenToolbarPointerMove transitions cleanly for hidden and revealed states', () => {
  // Hidden: entering top edge starts dwell; jitter inside top edge keeps existing dwell.
  assert.equal(
    evaluateFullscreenToolbarPointerMove(
      { clientX: 400, clientY: 2, buttons: 0 },
      FULLSCREEN_RECT,
      {
        revealed: false,
        pointerOverPill: false,
        hasEnteredPillSinceReveal: false,
        popoverOpen: false,
        dwellPending: false,
      },
    ),
    'start-dwell',
  );
  assert.equal(
    evaluateFullscreenToolbarPointerMove(
      { clientX: 402, clientY: 1, buttons: 0 },
      FULLSCREEN_RECT,
      {
        revealed: false,
        pointerOverPill: false,
        hasEnteredPillSinceReveal: false,
        popoverOpen: false,
        dwellPending: true,
      },
    ),
    'keep-dwell',
  );
  // Leaving top edge or pressing a mouse button cancels pending dwell.
  assert.equal(
    evaluateFullscreenToolbarPointerMove(
      { clientX: 402, clientY: 12, buttons: 0 },
      FULLSCREEN_RECT,
      {
        revealed: false,
        pointerOverPill: false,
        hasEnteredPillSinceReveal: false,
        popoverOpen: false,
        dwellPending: true,
      },
    ),
    'cancel-dwell',
  );
  assert.equal(
    evaluateFullscreenToolbarPointerMove(
      { clientX: 402, clientY: 1, buttons: 1 },
      FULLSCREEN_RECT,
      {
        revealed: false,
        pointerOverPill: false,
        hasEnteredPillSinceReveal: false,
        popoverOpen: false,
        dwellPending: true,
      },
    ),
    'cancel-dwell',
  );

  // Revealed: moving toward pill from top edge stays open until user leaves top band.
  assert.equal(
    evaluateFullscreenToolbarPointerMove(
      { clientX: 300, clientY: 24, buttons: 0 },
      FULLSCREEN_RECT,
      {
        revealed: true,
        pointerOverPill: false,
        hasEnteredPillSinceReveal: false,
        popoverOpen: false,
        dwellPending: false,
      },
    ),
    'keep-open',
  );
  // Revealed: once user has entered and then left the pill sideways at y=24, schedule hide.
  assert.equal(
    evaluateFullscreenToolbarPointerMove(
      { clientX: 300, clientY: 24, buttons: 0 },
      FULLSCREEN_RECT,
      {
        revealed: true,
        pointerOverPill: false,
        hasEnteredPillSinceReveal: true,
        popoverOpen: false,
        dwellPending: false,
      },
    ),
    'schedule-hide',
  );
  // Revealed: open popover always keeps toolbar open even when pointer moves into popover below.
  assert.equal(
    evaluateFullscreenToolbarPointerMove(
      { clientX: 900, clientY: 240, buttons: 0 },
      FULLSCREEN_RECT,
      {
        revealed: true,
        pointerOverPill: false,
        hasEnteredPillSinceReveal: true,
        popoverOpen: true,
        dwellPending: false,
      },
    ),
    'keep-open',
  );
  // Revealed: moving well below the top band without entering pill schedules hide.
  assert.equal(
    evaluateFullscreenToolbarPointerMove(
      { clientX: 900, clientY: 120, buttons: 0 },
      FULLSCREEN_RECT,
      {
        revealed: true,
        pointerOverPill: false,
        hasEnteredPillSinceReveal: false,
        popoverOpen: false,
        dwellPending: false,
      },
    ),
    'schedule-hide',
  );
});

test('hasOpenToolbarPopover and isEventTargetInsideToolbarOrPopover handle null and mock DOM nodes safely', () => {
  assert.equal(hasOpenToolbarPopover(null), false);
  assert.equal(isEventTargetInsideToolbarOrPopover(null, null), false);

  const mockBar = {
    querySelector: (selector: string) => (selector === '[aria-expanded="true"]' ? {} : null),
    contains: (node: unknown) => node === insideNode,
  } as unknown as Element;
  const insideNode = { nodeType: 1 };
  const popperChild = {
    nodeType: 1,
    closest: (selector: string) => (selector === '[data-radix-popper-content-wrapper]' ? {} : null),
  };
  const popperTextNode = {
    nodeType: 3,
    parentElement: popperChild,
  };
  const canvasNode = {
    nodeType: 1,
    closest: () => null,
  };

  assert.equal(hasOpenToolbarPopover(mockBar), true);
  assert.equal(isEventTargetInsideToolbarOrPopover(insideNode as unknown as EventTarget, mockBar), true);
  assert.equal(isEventTargetInsideToolbarOrPopover(popperChild as unknown as EventTarget, mockBar), true);
  assert.equal(isEventTargetInsideToolbarOrPopover(popperTextNode as unknown as EventTarget, mockBar), true);
  assert.equal(isEventTargetInsideToolbarOrPopover(canvasNode as unknown as EventTarget, mockBar), false);
});

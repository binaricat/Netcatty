// Only author modules use this facade. Reconciler and SDK internals import real React.
import React from 'react';
import { createSourceElement as createElement } from './runtime.mjs';
import { useSourceEffect as useEffect } from './first-layout.mjs';
export * from 'react';
export { createElement, useEffect };
export default { ...React, createElement, useEffect };

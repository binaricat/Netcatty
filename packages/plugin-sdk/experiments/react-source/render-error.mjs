import { Component, createElement as h } from 'react';
import { Text } from '../../dist/hostReconciler.js';

// Only SDK-controlled component names can appear in the visible diagnosis.
// Never copy an exception or its stack (which may contain user data) into a
// view update. Store just a string, so a failed tree is free to be collected.
class MissingComponent extends Error {
  constructor(name) {
    super('Unsupported source preview component: ' + name);
    this.component = name;
  }
}

export function unavailable(name) {
  return function UnsupportedComponent() {
    throw new MissingComponent(name);
  };
}

export class RenderError extends Component {
  state = { label: null };

  static getDerivedStateFromError(error) {
    return {
      label: error instanceof MissingComponent
        ? 'Unsupported source preview component: ' + error.component
        : 'Plugin view could not be rendered.',
    };
  }

  render() {
    return this.state.label === null ? this.props.children : h(Text, null, this.state.label);
  }
}

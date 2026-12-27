import { registerHostReactView } from '@netcatty/plugin-sdk/host-react';
import { Example } from './example';
import css from './style.css';

export default {
  activate(context) {
    context.subscriptions.add(registerHostReactView(context.views, 'com.netcatty.typography.vault', Example, css));
  },
};

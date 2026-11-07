# App-wide contributed modal views

Require feature `views.modals` and declare a normal contributed view with
`location: "modal"`. The existing `views` permission still applies. Register
both the source view and the modal with `registerHostReactView` (or
`registerHostDomView`). The render callback receives an instance-bound
`HostViewController`:

```tsx
registerHostReactView(context.views, 'com.example.plugin.home', controller =>
  <button onClick={() => controller.openModal('com.example.plugin.editor')}>
    Open editor
  </button>);
registerHostReactView(context.views, 'com.example.plugin.editor', controller =>
  <button onClick={() => controller.close()}>Done</button>);
```

`openModal` can present only a currently available modal contribution owned by
the same plugin/version/runtime. `close` can dismiss only the calling modal.
The main process validates the shared `HostDrawnViewMessage` schema, live source
instance, ownership and context before forwarding to its owning window. Requests
share the view message rate limit. Closed/revoked instances cannot navigate.
There is no plugin window event API, arbitrary overlay geometry, raw DOM access,
new native child view, or plugin JavaScript in the host renderer.

The single contribution host in each renderer owns a body portal, full-window
dimmer, title and close button, background inertness, Escape, Tab containment
(including closed shadow controls), and trigger focus restoration. Trusted host
security dialogs sit above plugin modals. Any host dialog or app lock temporarily
suspends plugin inertness/focus handling so approvals and unlocking stay usable. Backdrop
clicks deliberately retain the form. A second open request while a view is
already presented is ignored. Dismissal destroys the modal's logical session;
use component cleanup to cancel draft work and clear transient secrets. An
underlying plugin tab remains open. Runtime withdrawal, lock and owner teardown
continue through the existing view session lifecycle. Native child views yield
to the host `aria-modal` dialog through `pluginViewOcclusion`.

Content remains a validated, styled, clipped remote tree. The modal's title and
publisher identity are host-owned; author only the body and footer. Settings has
its own contribution host in its separate window route; do not mount another in
the main application. Keep application data with its existing owner and exchange
only runtime-local state between the plugin's registered views. Do not persist
password drafts in view state.

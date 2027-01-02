# Native Settings navigation

Keep the existing left sidebar as the top level. A long page may offer one
persistent row of topic filters above its scroll area. Topics change the visible
set of controls, not their values. They are not another stack of windows.
Short pages do not need a topic bar.

| Page | Topics |
| --- | --- |
| Terminal | Display, Input, Connection, Performance |
| System | General, Network & Security, Storage & Diagnostics |

**All** is the initial view. It keeps continuous browsing available. Selecting
a topic resets that page's scroll offset. Returning to the page in the same
window retains the selected topic. The selection is not a synced preference.
The AI and Sync pages keep their own workflow tabs.

## Adding a setting

1. Pick the user task, not the implementation module. Give a control one
   editable home. Prefer a useful default over an additional switch.
2. Keep frequent actions, effective security state, errors and unsaved changes
   visible. Place dependent controls next to the switch that enables them.
   If secondary parameters need disclosure, use at most one inline expansion
   and summarize its current state. Use a separate dialog only for a task
   with its own lifecycle, such as credential entry or confirmation.
3. Prefer three or four topics. Before adding a sixth segment, including All,
   reconsider the grouping. Do not nest tabs or add an unbounded Misc tab.
4. Register a stable search anchor, localized label and relevant aliases in
   the settings catalog. Route it through `Topic::for_entry` and render it in
   the same topic. If an option is conditional, its fallback must be visible
   on that page too. Respect platform availability. Do not index user values.
5. Search must navigate directly to a visible control or its enabling switch.
   Do not enable the feature to reveal its settings. Test both All and filtered
   views: switching topics, keyboard focus, sidebar search, target highlighting,
   and returning to the page without losing edited inputs.

Check the narrowest supported window, long translations and both themes.
The topic bar must remain accessible when scrolled to the last setting.
The anchor coverage test checks catalog routing; it does not replace an
interaction test for newly rendered controls.

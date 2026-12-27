// Run the Electron service in memory with the same two namespaces as the GPUI test.
const assert = require('node:assert/strict');
const path = require('node:path');
const electron = path.resolve(process.argv[2] ?? path.join(__dirname, '../../../../Netcatty'));
const { PluginContributionService } = require(path.join(electron, 'electron/plugins/contributionService.cjs'));

const owner = 'org.example.archive';
const consumer = 'org.example.companion';
const command = consumer + '.read';
const when = owner + '.live && !' + consumer + '.live';
const contributions = {
  commands: [{ id: command, title: 'Read archive', enablement: when }],
  menus: [{ location: 'commandPalette', command, when }],
  keybindings: [{ command, key: 'Ctrl+L', when }],
  views: [{ id: consumer + '.panel', title: 'Reader', when }],
  settings: [{ id: consumer + '.toggle', label: 'Reader', scope: 'application', default: false, when }],
};
const service = new PluginContributionService({
  database: {
    listPlugins: () => [owner, consumer].map(id => ({
      id, enabled: true, activeVersion: '1.0.0',
      manifest: { name: id, contributes: id === owner ? {} : contributions },
    })),
    getSetting: () => undefined,
  },
});
const handlers = new Map();
service.registerRpcCapabilities({
  registerRequest: (method, handler) => handlers.set(method, handler),
  registerNotification() {},
});
const set = (pluginId, key, value) => handlers.get('contextKeys.set')({ key, value }, { pluginId });
function check(expected) {
  const row = service.snapshot().plugins.find(p => p.id === consumer);
  assert.deepEqual([
    row.commands[0].enabled, row.menus[0].visible, row.menus[0].enabled,
    row.keybindings[0].enabled, row.views[0].visible, row.settings[0].visible,
  ], Array(6).fill(expected));
}
check(false);
set(owner, owner + '.live', true);
check(true);
assert.throws(() => set(consumer, owner + '.live', false));
check(true);
set(consumer, consumer + '.live', true);
check(false);
service.onRuntimeStateChanged({ pluginId: consumer, status: 'stopped' });
check(true);
service.onPluginDisabled(owner);
check(false);
console.log('Electron conditions passed across two namespaces and six contribution checks');

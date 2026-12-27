import unittest
from pathlib import Path
import xml.etree.ElementTree as ET

from win_gui_preflight import blockers


class PreflightTests(unittest.TestCase):
    def test_sandbox_only_exposes_one_read_only_input_and_never_autostarts(self):
        root = ET.parse(Path(__file__).with_name('win-gui-probe.wsb')).getroot()
        self.assertEqual(root.tag, 'Configuration')
        disabled = ['Networking', 'ClipboardRedirection', 'PrinterRedirection', 'AudioInput', 'VideoInput', 'VGpu']
        self.assertCountEqual([node.tag for node in root], disabled + ['ProtectedClient', 'MappedFolders'])
        for tag in disabled:
            self.assertEqual(root.findtext(tag), 'Disable')
        self.assertEqual(root.findtext('ProtectedClient'), 'Enable')
        folder, = root.find('MappedFolders')
        self.assertEqual(folder.tag, 'MappedFolder')
        self.assertCountEqual([(item.tag, item.text) for item in folder], [
            ('HostFolder', r'C:\NetcattyLab\ProbeInput'), ('SandboxFolder', r'C:\ProbeInput'), ('ReadOnly', 'true')])

    offline = dict(lab_user_enabled=True, lab_user_standard=True, running_as_lab_user=True,
                   shell_owned_by_lab_user=True, interactive_desktop=True, session_active=True,
                   effective_admin=False, elevated=False, elevation_type='Default',
                   loopback_families=['IPv4', 'IPv6'], non_loopback_interfaces=0, external_adapters=0)

    def test_only_complete_observations_pass(self):
        self.assertEqual(blockers(self.offline), [])
        for key in self.offline:
            with self.subTest(key=key):
                partial = self.offline.copy()
                del partial[key]
                self.assertTrue(blockers(partial))
                self.assertTrue(blockers(dict(self.offline, **{key: None})))

    def test_neither_admin_token_nor_private_desktop_is_isolation(self):
        for change in (dict(elevated=True, effective_admin=True, elevation_type='Full'),
                       dict(elevation_type='Limited'), dict(lab_user_standard=False),
                       dict(interactive_desktop=False), dict(session_active=False),
                       dict(shell_owned_by_lab_user=False), dict(running_as_lab_user=False)):
            with self.subTest(change=change):
                self.assertTrue(blockers({**self.offline, **change}))

    def test_firewall_or_disconnected_adapter_does_not_prove_isolation(self):
        for change in (dict(default_allow_profiles=0, non_loopback_interfaces=1),
                       dict(connected_non_loopback=0, external_adapters=1),
                       dict(loopback_families=['IPv4'])):
            with self.subTest(change=change):
                self.assertTrue(blockers({**self.offline, **change}))


if __name__ == '__main__':
    unittest.main()

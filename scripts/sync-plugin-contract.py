#!/usr/bin/env python3
"""Copy the workspace contract definitions used to validate native plugin packages."""
import json
import argparse
from pathlib import Path

root = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser()
parser.add_argument('source', nargs='?', type=Path, default=root)
parser.add_argument('--check', action='store_true')
args = parser.parse_args()
source = args.source
contract = json.loads((source / 'packages/plugin-contract/schema/plugin-contract.schema.json').read_text())
definitions = {}
def visit(node):
    if isinstance(node, dict):
        if '$ref' in node:
            name = node['$ref'].removeprefix('#/$defs/')
            if name not in definitions:
                definitions[name] = contract['$defs'][name]
                visit(definitions[name])
        for child in node.values():
            visit(child)
    elif isinstance(node, list):
        for child in node:
            visit(child)
for name in ('PluginManifest', 'PluginNetworkAuthorization', 'ThemePackPalette', 'ImporterLimits',
             'ImporterDetectResult', 'ImporterParseResult', 'ImporterRecord',
             'TerminalSessionControlFeature', 'WorkspaceTabsFeature', 'TerminalSessionSummary',
             'TerminalListSessionsResult', 'TerminalReadScreenParams', 'TerminalReadScreenResult',
             'TerminalSendInputParams', 'TerminalOpenResult', 'WorkspaceTabSummary',
             'WorkspaceListTabsResult', 'WorkspaceFocusTabParams'):
    visit({'$ref': '#/$defs/' + name})
for name in contract['$defs']:
    if name.startswith(('Connection', 'Authentication', 'Credential', 'Sync', 'Snippet')):
        visit({'$ref': '#/$defs/' + name})
# Keep the deployed vault and port-forwarding contracts when refreshing
# host actions. Their validators are lazy and would otherwise fail at first use.
for name in ('HostVaultSftpFeature', 'HostPortForwardFeature', 'VaultHostBindingToken'):
    visit({'$ref': '#/$defs/' + name})
for name in contract['$defs']:
    if name.startswith(('VaultHostSftp', 'PortForward')) or name in (
        'VaultListGroupsResult', 'VaultUpdateHostNotesParams', 'VaultUpdateHostTagsParams',
    ):
        visit({'$ref': '#/$defs/' + name})
for name in ('VaultSelectHostsParams', 'VaultHostConnectParams', 'VaultResolveHostBindingsParams',
             'VaultHostBindingRevokeParams', 'HostByteStreamConnectRequest',
             'VaultHostProbeParams', 'VaultHostExecParams'):
    visit({'$ref': '#/$defs/' + name})
dest = root / 'crates/netcatty-transport/src/plugin_host/contract.json'
data = json.dumps({'$schema':contract['$schema'], '$defs':definitions}, ensure_ascii=False, indent=2) + '\n'
if args.check:
    if dest.read_text() != data:
        raise SystemExit("Rust plugin contract is stale. Run npm run generate:plugin-contract.")
else:
    dest.write_text(data)

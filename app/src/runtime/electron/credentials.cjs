// Disposable macOS interop fixture. No real Keychain or installed user profile.
const { app, protocol, BrowserWindow, safeStorage } = require("electron");
const path = require("node:path"),
  fs = require("node:fs"),
  assert = require("node:assert/strict");
const [dir, mode, number] = process.argv.slice(-3);
const root = fs.realpathSync(dir);
assert.equal(path.dirname(root), fs.realpathSync(require("node:os").tmpdir()));
assert.equal(
  fs.readFileSync(path.join(root, "fixture-only"), "utf8"),
  "Netcatty",
);
app.setName("Netcatty GPUI Credential Test");
app.commandLine.appendSwitch("use-mock-keychain");
app.setPath("userData", root);
app.setPath("sessionData", root);
protocol.registerSchemesAsPrivileged([
  {
    scheme: "app",
    privileges: { standard: true, secure: true, supportFetchAPI: true },
  },
]);
app
  .whenReady()
  .then(async () => {
    assert(app.commandLine.hasSwitch("use-mock-keychain"));
    assert(safeStorage.isEncryptionAvailable());
    const seal = (value) =>
      "enc:v1:" + safeStorage.encryptString(value).toString("base64");
    const open = (value) =>
      safeStorage.decryptString(Buffer.from(value.slice(7), "base64"));
    protocol.handle(
      "app",
      () =>
        new Response("<body>Test</body>", {
          headers: { "Content-Type": "text/html" },
        }),
    );
    const win = new BrowserWindow({
      show: false,
      webPreferences: {
        sandbox: true,
        nodeIntegration: false,
        contextIsolation: true,
      },
    });
    await win.loadURL("app://netcatty/index.html");
    if (mode === "seed-preferences-only" || mode === "check-preferences-only") {
      const prefs = {
        netcatty_theme_v1: "dark",
        netcatty_ui_language_v1: "ar",
        netcatty_term_font_size_v1: "19|3|window",
        netcatty_global_default_proxy_profile_v1: "proxy-one",
        netcatty_custom_themes_v1: "[]",
        netcatty_custom_css_v1: "",
        netcatty_term_settings_v1: JSON.stringify({scrollback: 10000, rendererType: "auto"}),
        netcatty_ai_providers_v1: JSON.stringify([{id:"one", providerId:"openai", name:"Synthetic", enabled:true}]),
        netcatty_side_panel_position: "bottom",
        netcatty_workspace_layout_preset_v1: JSON.stringify({
          version: 1,
          layout: { focusedPaneId: "b", root: {
            id: "split", type: "split", direction: "horizontal", sizes: [0.3, 0.7],
            children: [{ id: "a", type: "pane", tool: "sftp" }, { id: "b", type: "pane", tool: "notes" }],
          } },
        }),
        netcatty_local_vault_backup_max_count_v1: "32.5",
        unrecognized_fixture: "keep",
      };
      if (mode === "seed-preferences-only") {
        await win.webContents.executeJavaScript(
          "Object.entries(" + JSON.stringify(prefs) + ").forEach(([k,v]) => localStorage.setItem(k,v))"
        );
      } else {
        prefs.netcatty_ui_language_v1 = "en";
        prefs.netcatty_side_panel_position = "right";
        prefs.netcatty_local_vault_backup_max_count_v1 = "41";
        delete prefs.netcatty_workspace_layout_preset_v1;
      }
      const actual = await win.webContents.executeJavaScript("({...localStorage})");
      delete actual.netcatty_settings_revision_v1;
      assert.deepEqual(actual, prefs);
    } else if (mode === "seed-session" || mode === "seed-session-local" || mode === "check-session") {
      const key = "netcatty_session_restore_v1";
      let snapshot = fs.readFileSync(path.join(__dirname, "session-v1.json"), "utf8");
      if (mode === "seed-session-local") {
        // Window roundtrip stays offline. Use two real local panes and one empty workspace.
        const payload = JSON.parse(snapshot);
        payload.sessions = payload.sessions.filter(s => s.workspaceId === "grid").map(s => ({
          ...s, protocol: "local", localShell: "/bin/sh", localShellArgs: [], hostname: "localhost",
        }));
        payload.sessions[0].charset = "GBK";
        delete payload.sessions[1].protocol;
        const hosts = [{
          id: payload.sessions[1].hostId, label: "Shell", hostname: "localhost", protocol: "local", username: "",
          os: "macos", osOverride: "auto", port: 22, sshInputCompatibility: false,
          localShell: "bin-bash", localShellArgs: ["-l"],
        }];
        await win.webContents.executeJavaScript("localStorage.setItem('netcatty_hosts_v1'," + JSON.stringify(JSON.stringify(hosts)) + ")");
        payload.tabOrder = ["empty", "grid"];
        snapshot = JSON.stringify(payload);
      }
      if (mode !== "check-session") {
        await win.webContents.executeJavaScript(
          "localStorage.setItem(" + JSON.stringify(key) + "," + JSON.stringify(snapshot) + ")"
        );
      } else {
        assert.equal(await win.webContents.executeJavaScript("localStorage.getItem(" + JSON.stringify(key) + ")"), null);
      }
    } else if (mode === "seed-certs" || mode === "check-certs") {
      const name = "netcatty_known_remote_desktop_certs_v1";
      const pins = {
        "rdp:::1:3389": {
          fingerprintSha256: "AB:".repeat(31) + "AB",
          subject: "CN=测试",
          trustedAt: 100, lastSeenAt: 110
        },
        "vnc:::1:3389": {
          fingerprintSha256: "CD:".repeat(31) + "CD",
          issuer: "CN=Lab", validTo: "2030-01-01", future: 7,
          trustedAt: 200, lastSeenAt: 220
        }
      };
      if (mode === "seed-certs") {
        await win.webContents.executeJavaScript(
          "localStorage.setItem(" + JSON.stringify(name) + "," +
          JSON.stringify(JSON.stringify(pins)) + ")"
        );
      } else {
        const raw = await win.webContents.executeJavaScript(
          "localStorage.getItem(" + JSON.stringify(name) + ")"
        );
        const saved = JSON.parse(raw);
        assert.deepEqual(Object.keys(saved).sort(), ["rdp:lab.test:3390", "vnc:::1:3389"]);
        assert.deepEqual(saved["vnc:::1:3389"], pins["vnc:::1:3389"]);
        assert.equal(saved["rdp:lab.test:3390"].fingerprintSha256, "EF:".repeat(31) + "EF");
        assert.equal(saved["rdp:lab.test:3390"].subject, "CN=实验");
        assert.equal(saved["rdp:lab.test:3390"].trustedAt, 300);
        await win.webContents.executeJavaScript("localStorage.removeItem(" + JSON.stringify(name) + "); localStorage.setItem('netcatty_hosts_v1','[]')");
      }
    } else if (mode === "seed-system") {
      const prefs = {
        netcatty_hosts_v1: "[]",
        netcatty_auto_update_enabled_v1: "false",
        netcatty_snippets_v1: JSON.stringify([{ id: "deploy", label: "Deploy", command: "echo {{env}} {{branch}} {{target}}" }]),
        netcatty_update_last_check_v1: "1710000000123",
        netcatty_update_dismissed_version_v1: "1.8.4",
        netcatty_update_latest_release_v1: JSON.stringify({
          version: "1.8.4", tagName: "v1.8.4", name: "Fixture",
          htmlUrl: "file:///fixture-only", assets: [{url:"file:///fixture-only"}]
        }),
        netcatty_snippet_var_values_v1: JSON.stringify({
          deploy: {env:"本机测试", branch:"", target:"  lab  ", ignored:17}, invalid:[]
        }),
        netcatty_remote_desktop_ai_audit_v1: JSON.stringify([
          {id:"old", sessionId:"lab", summary:"Click", timestamp:8, actionCount:1, completedActions:1, outcome:"ok", actions:[]},
          {id:"new", sessionId:"lab", summary:"Denied", timestamp:9, actionCount:1, completedActions:0, outcome:"denied", chatSessionId:"chat", captureId:"cap", actions:[{type:"key", key:"Meta+R"}], highRiskChords:["Win+R"]},
          {id:"bad",sessionId:"lab"}
        ]),
        netcatty_external_editor_v1: JSON.stringify({
          defaultEditor: "custom", connectionMode: "direct",
          editors: {
            custom: { executablePath: " /Applications/Editor Lab.app ", customArgs: ["--open", null, "", "{sshUri}"] },
            vscode: { executablePath: "/Applications/Test Code.app" }
          },
          terminalRequestsEnabled: false, defaultTrustPolicy: "deny",
          trustedHosts: { "host:lab": "ask", "host:ignored": "invalid", "host:other": "allow" },
          autoShellIntegration: true
        }),
        netcatty_window_opacity_v1: JSON.stringify({version: 2, opacity: 1, preferredOpacity: 0.62}),
        netcatty_vault_notes_editor_mode_v1: "source",
        netcatty_vault_notes_tree_width_v1: "337",
        netcatty_vault_notes_code_font_size_v1: "17",
        netcatty_remove_top_tabs_drag_area_v1: "true",
        netcatty_show_sftp_tab_v1: "false",
        netcatty_window_background_blur_v1: "true",
        netcatty_vault_nav_config_v1: JSON.stringify({order: ["notes","hosts"], hidden: ["logs"]}),
        netcatty_ai_privacy_v1: JSON.stringify({enabled: true, redactPrivateIps: true, cidrs: [], patterns: ["fixture"]}),
        netcatty_ai_external_agents_v1: JSON.stringify([
          {id: "discovered_codex", sdkBackend:"codex", enabled:true, commandSource:"auto", command:"/fixture/codex", codexRuntime:"app-server", allowNativeUserQuestions:true},
          {id: "discovered_grok", sdkBackend:"grok", enabled:true, commandSource:"auto", env:{CUSTOM_KEY:"synthetic"}},
          {id: "discovered_claude", sdkBackend:"claude", enabled:true, commandSource:"manual", command:"/fixture/claude"},
        ]),
        netcatty_ai_default_agent_v1: "discovered_codex",
        netcatty_ai_permission_mode_v1: "observer",
        netcatty_ai_tool_integration_mode_v1: "skills",
        netcatty_ai_command_blocklist_v1: JSON.stringify(["fixture-only"]),
        netcatty_ai_command_timeout_v1: "43",
        netcatty_ai_show_terminal_selection_action_v1: "false",
        netcatty_ai_max_iterations_v1: "17",
        netcatty_ai_tool_output_max_chars_v1: "12000",
        netcatty_ai_session_message_cap_v1: "376",
        netcatty_ai_response_idle_timeout_v1: "136",
        netcatty_ai_agent_model_map_v1: JSON.stringify({catty: "offline-model"}),
        netcatty_ai_external_mcp_idle_timeout_minutes_v1: "20.5",
        netcatty_ai_session_idle_timeout_minutes_v1: "2000",
        netcatty_ai_external_mcp_silent_sessions_v1: "true",
        netcatty_ai_external_mcp_focus_on_host_open_v1: "false",
        netcatty_ai_external_mcp_approval_alert_v1: "always",
        netcatty_ai_external_mcp_mode_v1: "persistent",
        netcatty_ai_external_mcp_enabled_v1: "true",
        netcatty_ai_external_mcp_http_port_v1: "29402",
        netcatty_ai_external_mcp_http_allow_custom_bind_v1: "true",
        netcatty_ai_external_mcp_http_listen_address_v1: "0.0.0.0",
        netcatty_port_forwarding_panel_width_v1: "456",
        netcatty_vault_host_panel_width_v1: "555",
        netcatty_side_panel_width: "625",
        netcatty_side_panel_height: "NaN",
        netcatty_terminal_host_tree_width_v1: "1000",
        netcatty_terminal_host_tree_collapsed_v1: "false",
        netcatty_terminal_host_tree_toolbar_layout_v1: JSON.stringify({ order:["search","newHost"], placement:{ tags:"collapse" } }),
        netcatty_terminal_compose_bar_open_v1: "true",
        netcatty_terminal_search_open_v1: "true",
        netcatty_compose_bar_height_v1: "163",
        netcatty_compose_bar_pinned_snippets_v1: JSON.stringify(["p2",{}, "p1", "", "p2"]),
        netcatty_ai_title_naming_preference_v1: "  " + "题".repeat(477) + "🐱超长",
        netcatty_ai_quick_messages_v1: JSON.stringify([{id:"test", name: "样本", content:"Synthetic", slug:"Test 1"}]),
        netcatty_local_vault_backup_max_count_v1: "31.6",
        netcatty_http_network_proxy_v1: JSON.stringify({mode:"custom",url:"http://sample:fixture@proxy.invalid:8877",bypass:" localhost,*.invalid "}),
        netcatty_pf_view_mode_v1: "list",
        netcatty_sftp_use_compressed_upload_v1: "disabled",
        netcatty_sftp_transfer_concurrency_v1: "12",
        netcatty_ssh_transport_idle_ttl_ms_v1: "0",
        netcatty_sftp_default_view_mode_v1: "tree",
        netcatty_sftp_host_view_modes_v1: JSON.stringify({ local: "list", invalid: "other" }),
        netcatty_sftp_list_density_v1: "compact",
        netcatty_sftp_last_download_dir_v1: path.join(root, "下载"),
        netcatty_restore_previous_session_v1: "false",
        netcatty_restore_terminal_cwd_v1: "true",
        netcatty_startup_landing_v1: "local-terminal",
        netcatty_session_logs_enabled_v1: "true",
        netcatty_session_logs_dir_v1: path.join(root, "记录"),
        netcatty_session_logs_timestamps_enabled_v1: "true",
        netcatty_session_logs_format_v1: "html",
        netcatty_ssh_debug_logs_enabled_v1: "true",
        netcatty_ssh_deep_link_enabled_v1: "false",
        netcatty_jms_deep_link_enabled_v1: "true",
        netcatty_jumpserver_rdp_launch_mode_v1: "system",
        netcatty_global_hotkey_enabled_v1: "false",
        netcatty_toggle_window_hotkey_v1: "⌃ + F8",
        netcatty_close_to_tray_v1: "false",
        netcatty_show_tray_icon_v1: "true",
      };
      await win.webContents.executeJavaScript(
        "for (const [key, value] of Object.entries(" +
          JSON.stringify(prefs) +
          ")) localStorage.setItem(key, value)",
      );
    } else if (mode === "check-system") {
      const saved = await win.webContents.executeJavaScript("({...localStorage})");
      assert.equal(saved.netcatty_ai_external_mcp_enabled_v1, "false");
      assert.equal(saved.netcatty_ai_external_mcp_http_enabled_v1, "true");
      assert.equal(saved.netcatty_ai_external_mcp_http_allow_custom_bind_v1, "false");
      assert.equal(saved.netcatty_auto_update_enabled_v1, "true");
      assert.equal(saved.netcatty_update_last_check_v1, "1710000000123");
      assert.equal(saved.netcatty_update_dismissed_version_v1, "1.9.0");
      assert.equal(JSON.parse(saved.netcatty_update_latest_release_v1).assets[0].url, "file:///fixture-only");
      assert.equal(JSON.parse(saved.netcatty_snippet_var_values_v1).deploy.env, "new local");
      assert.equal(saved.netcatty_remote_desktop_ai_audit_v1, undefined);
      const opacity = JSON.parse(saved.netcatty_window_opacity_v1);
      assert.equal(opacity.opacity, Math.fround(0.79));
      assert.equal(opacity.preferredOpacity, Math.fround(0.79));
      assert.equal(saved.netcatty_vault_notes_editor_mode_v1, "preview");
      assert.equal(JSON.parse(saved.netcatty_external_editor_v1).defaultEditor, "vscode");
      assert.equal(JSON.parse(saved.netcatty_external_editor_v1).terminalRequestsEnabled, true);
      assert.equal(saved.netcatty_ai_command_timeout_v1, "68");
      assert.equal(saved.netcatty_local_vault_backup_max_count_v1, "41");
      assert.equal(saved.netcatty_ssh_debug_logs_enabled_v1, "false");
      assert.equal(saved.netcatty_session_logs_dir_v1, path.join(root, "记录"));
      assert.equal(saved.netcatty_toggle_window_hotkey_v1, "⌃ + F8");
    } else if (mode === "seed" || mode === "seed-backup" || mode === "hold" || mode === "seed-ai") {
      const password = seal("demo-口令-1");
      const sample = {
        netcatty_hosts_v1: Array.from({ length: Number(number) }, (_, i) => ({
          id: "h" + i,
          label: "旧版",
          hostname: "example.invalid",
          username: "demo",
          tags: [],
          os: "linux",
          group: "test",
          password,
          savePassword: true,
          future: { nested: 15 },
        })),
        netcatty_keys_v1: [
          {
            id: "k",
            label: "test",
            type: "ED25519",
            source: "imported",
            category: "key",
            created: 1,
            privateKey: seal("synthetic-private-key"),
            passphrase: seal("test-passphrase"),
            savePassphrase: true,
          },
        ],
        netcatty_groups_v1: ["test"],
        netcatty_snippets_v1: [],
        netcatty_notes_v1: [],
        netcatty_theme_v1: "dark",
        netcatty_unrelated_test: "kept",
      };
      if (mode === "seed-backup") {
        delete sample.netcatty_theme_v1;
      }
      if (mode === "seed-ai") {
        Object.assign(sample.netcatty_hosts_v1[0], {
          sshInputCompatibility: false, singleChannelSsh: false,
          fontFamily: "pingfang-sc", fontFamilyOverride: true,
        });
        sample.netcatty_side_panel_position = "right";
        sample.netcatty_ai_providers_v1 = [{
          id: "primary", providerId: "openai", name: "Provider", enabled: true,
          apiKey: seal("fixture-model"), customHeaders: {"X-Auth": seal("fixture-header")},
          futureOption: "kept"
        }];
        sample.netcatty_ai_active_provider_v1 = "primary";
        sample.netcatty_ai_active_model_v1 = "fixture-model-id";
        sample.netcatty_ai_web_search_v1 = {
          providerId: "exa", enabled: true, apiKey: seal("fixture-search"),
        };
      }
      await win.webContents.executeJavaScript(
        "for(const [k,v] of Object.entries(" +
          JSON.stringify(sample) +
          '))localStorage.setItem(k,typeof v==="string"?v:JSON.stringify(v))',
      );
      if (mode === "seed-backup") {
        const bridge = require(path.resolve(process.env.NETCATTY_TEST_ELECTRON_SOURCE,
          "electron/bridges/vaultBackupBridge.cjs"));
        const service = bridge.createVaultBackupService({ app, safeStorage });
        const payload = {
          settings: { theme: "light", terminalFontSize: 22, terminalSettings: { scrollback: 12345 },
            externalMcpEnabled: true, netcatty_ai_external_mcp_http_enabled_v1: true,
            external_mcp_stdio_profile: "168bd204-2850-4c72-87bc-314bf09906c3",
            netcatty_ai_external_mcp_http_allow_custom_bind_v1: true,
            cloudProviderConnections: { webdav: { config: { allowInsecure: true } } },
            defaultProxyProfileId: "restored-proxy",
            ai: { globalPermissionMode:"auto", commandBlocklist:[], toolIntegrationMode:"mcp",
              providers: [{id:"restored", providerId:"openai", name:"Test", enabled:true}] } },
          proxyProfiles: [{id:"restored-proxy", label:"Test", createdAt:1,
            config:{type:"socks5", host:"proxy.invalid", port:1080}}],
          browserBookmarks: [{id:"page", title:"Test", url:"https://example.org/", scope:"all-hosts",
            icon:"globe", color:"#123456", order:0, createdAt:11, updatedAt:12}],
          knownHosts: [{id:"trust", hostname:"host.invalid", port:2222, keyType:"ssh-ed25519", publicKey:"fixture", discoveredAt:20}],
          hosts: [{...sample.netcatty_hosts_v1[0], label: "恢复", password: "fixture-restored"}],
          keys: [{...sample.netcatty_keys_v1[0], privateKey: "restored-private", passphrase: "restored-phrase"}],
          notes: [{id: "n", title: "demo", content: "🐈", createdAt: 11, updatedAt: 12}],
        };
        const { backup } = await service.createBackup({ payload, reason: "before_restore", syncDataVersion: 9 });
        assert.deepEqual((await service.readBackup({ id: backup.id })).payload, payload);
      }
    } else if (mode === "verify-original" || mode === "verify-rotated") {
      const saved = await win.webContents.executeJavaScript("({...localStorage})");
      const hosts = JSON.parse(saved.netcatty_hosts_v1);
      assert.equal(hosts.length, Number(number));
      for (const [index, host] of hosts.entries()) {
        const changed = mode === "verify-rotated" && index === 0;
        assert.equal(host.label, changed ? "GPUI 已保存" : "旧版");
        assert.equal(open(host.password), changed ? "fixture-rotated" : "demo-口令-1");
        assert.equal(host.future.nested, 15);
      }
      const [key] = JSON.parse(saved.netcatty_keys_v1);
      assert.equal(open(key.privateKey), "synthetic-private-key");
      assert.equal(open(key.passphrase), "test-passphrase");
      const [provider] = JSON.parse(saved.netcatty_ai_providers_v1);
      assert.equal(open(provider.apiKey), "fixture-model");
      assert.equal(open(provider.customHeaders["X-Auth"]), "fixture-header");
      assert.equal(provider.futureOption, "kept");
      assert.equal(open(JSON.parse(saved.netcatty_ai_web_search_v1).apiKey), "fixture-search");
      assert.equal(saved.netcatty_unrelated_test, "kept");
      assert.equal(saved.netcatty_theme_v1, "dark");
      assert.equal(saved.netcatty_auto_update_enabled_v1, "false");
      assert.equal(saved.netcatty_side_panel_position, "right");
    } else if (mode === "snapshot-before-denial" || mode === "check-after-denial") {
      const entries = await win.webContents.executeJavaScript("Object.entries(localStorage).sort(([a],[b]) => a.localeCompare(b))");
      const digest = require("node:crypto").createHash("sha256").update(JSON.stringify(entries)).digest("hex");
      const file = path.join(root, "fixture-storage.sha256");
      if (mode === "snapshot-before-denial") fs.writeFileSync(file, digest, { flag: "wx" });
      else assert.equal(digest, fs.readFileSync(file, "utf8"));
    } else if (mode === "check-protective-backup") {
      const bridge = require(path.resolve(process.env.NETCATTY_TEST_ELECTRON_SOURCE,
        "electron/bridges/vaultBackupBridge.cjs"));
      const service = bridge.createVaultBackupService({ app, safeStorage });
      const entries = await service.listBackups();
      assert.equal(entries.length, 2);
      const { payload } = await service.readBackup({ id: entries[0].id });
      assert.equal(payload.hosts[0].password, "demo-口令-1");
      assert.equal(payload.keys[0].passphrase, "test-passphrase");
      assert.deepEqual(payload.knownHosts, []);
      assert.deepEqual(payload.browserBookmarks, []);
      assert.deepEqual(payload.settings.ai.providers, []);
      for (const key of ["globalPermissionMode", "commandBlocklist", "toolIntegrationMode"]) {
        assert.equal(Object.hasOwn(payload.settings.ai, key), false, key);
      }
      assert.equal(payload.settings.defaultProxyProfileId, "");
      assert.equal(payload.settings.theme, "system");
      assert.equal(payload.settings.terminalFontSize, 14);
    } else if (mode === "check-restored-backup") {
      const saved = await win.webContents.executeJavaScript("({...localStorage})");
      const host = JSON.parse(saved.netcatty_hosts_v1)[0];
      const key = JSON.parse(saved.netcatty_keys_v1)[0];
      assert.equal(open(host.password), "fixture-restored");
      assert.equal(open(key.passphrase), "restored-phrase");
      assert.equal(open(key.privateKey), "restored-private");
      assert.equal(JSON.parse(saved.netcatty_notes_v1)[0].content, "🐈");
    } else if (mode === "check-ai") {
      const saved = await win.webContents.executeJavaScript("({...localStorage})");
      const [host] = JSON.parse(saved.netcatty_hosts_v1);
      assert.equal(host.sshInputCompatibility, false);
      assert.equal(host.singleChannelSsh, false);
      assert.equal(host.fontFamily, "pingfang-sc");
      assert.equal(host.fontFamilyOverride, true);
      assert.equal(saved.netcatty_side_panel_position, "bottom");
      const providers = JSON.parse(saved.netcatty_ai_providers_v1);
      const search = JSON.parse(saved.netcatty_ai_web_search_v1);
      assert.equal(open(providers[0].apiKey), "fixture-from-cloud");
      assert.equal(open(providers[0].customHeaders["X-Auth"]), "fixture-new-header");
      assert.equal(providers[0].futureOption, "kept");
      assert.equal(saved.netcatty_ai_active_model_v1, "updated-model");
      assert.equal(open(search.apiKey), "fixture-new-search");
      assert.equal(search.credentialSlot, undefined);
      providers[0].apiKey = seal("fixture-from-electron");
      await win.webContents.executeJavaScript(
        'localStorage.setItem("netcatty_ai_providers_v1",' +
          JSON.stringify(JSON.stringify(providers)) + ")",
      );
    } else {
      const saved = await win.webContents.executeJavaScript(
        "({...localStorage})",
      );
      assert.equal(saved.netcatty_unrelated_test, "kept");
      assert.equal(saved.netcatty_theme_v1, "dark");
      const hosts = JSON.parse(saved.netcatty_hosts_v1),
        keys = JSON.parse(saved.netcatty_keys_v1);
      assert.equal(hosts.length, Number(number));
      assert.equal(hosts[0].label, "更新后的主机名称 🐈");
      assert.equal(hosts[0].sshInputCompatibility, undefined);
      assert.equal(hosts[0].future.nested, 15);
      assert.equal(open(hosts[0].password), "修改的密码-2");
      assert.equal(hosts[0].gpuiHostPassword, undefined);
      assert.equal(open(keys[0].privateKey), "changed-private-key");
      assert.equal(open(hosts[0].totp.uri), "otpauth://totp/fixture?secret=JBSWY3DPEHPK3PXP");
      assert.equal(open(keys[0].passphrase), "updated-test-passphrase");
      if (hosts.length > 1) {
        assert.equal(open(hosts[1].password), "demo-口令-1");
        assert.deepEqual(
          Object.keys(hosts[1]).sort(),
          [
            "id",
            "label",
            "hostname",
            "username",
            "tags",
            "os",
            "group",
            "password",
            "savePassword",
            "future",
          ].sort(),
        );
      }
      hosts[0].password = seal("back-from-electron");
      await win.webContents.executeJavaScript(
        'localStorage.setItem("netcatty_hosts_v1",' +
          JSON.stringify(JSON.stringify(hosts)) +
          ")",
      );
    }
    win.webContents.session.flushStorageData();
    if (mode === "hold") {
      fs.writeFileSync(path.join(root, "running"), "ok");
      for (
        let i = 0;
        i < 100 && !fs.existsSync(path.join(root, "release"));
        i++
      ) {
        await new Promise((resolve) => setTimeout(resolve, 100));
      }
    }
    app.quit();
  })
  .catch((err) => {
    console.error(err.message);
    app.exit(1);
  });

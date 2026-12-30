//! Localized permission descriptions and manifest permission summaries.
//!
//! Matches Electron's `domain/pluginPermissionDescriptions.cjs` (all 48 permissions)
//! and `PluginPackageDetails` manifest inspection helpers.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginPermissionMode {
    Allow,
    Ask,
    Deny,
}

impl PluginPermissionMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Ask => "ask",
            Self::Deny => "deny",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "allow" => Self::Allow,
            "deny" => Self::Deny,
            _ => Self::Ask,
        }
    }

    pub fn cycle(self) -> Self {
        match self {
            Self::Ask => Self::Allow,
            Self::Allow => Self::Deny,
            Self::Deny => Self::Ask,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PermissionDescription {
    pub known: bool,
    pub sensitive: bool,
    pub label: &'static str,
    pub description: &'static str,
}

/// Complete 48-entry table matching Electron `domain/pluginPermissionDescriptions.cjs`.
const PERMISSION_TABLE: &[(&str, bool, &str, &str, &str, &str)] = &[
    (
        "ai.agent.use",
        true,
        "Agent conversations",
        "Use configured host Agents and read this plugin's own chat history. Model or Agent service usage may incur costs.",
        "Agent 会话",
        "使用宿主已配置的 Agent，并读取此插件自己的聊天历史；模型或 Agent 服务可能产生费用。",
    ),
    (
        "ai.agent.actions",
        true,
        "Agent actions",
        "Authorize Agent tools against explicitly selected targets under this plugin's policy. Commands can change remote systems.",
        "Agent 操作",
        "根据插件策略授权 Agent 工具操作明确选中的目标；命令可能更改远程系统。",
    ),
    (
        "storage",
        false,
        "Plugin storage",
        "Save and read this plugin's local data.",
        "插件存储",
        "保存和读取此插件自己的本地数据。",
    ),
    (
        "runtime.advanced",
        true,
        "Full device access",
        "Run Node code with filesystem and network access outside broker restrictions. Developer mode only.",
        "完整设备访问",
        "运行 Node 代码，可直接访问文件系统和网络，不受代理权限限制。仅限开发者模式。",
    ),
    (
        "settings.read",
        false,
        "Read plugin settings",
        "Read this plugin's configured preferences.",
        "读取插件设置",
        "读取此插件自己的设置。",
    ),
    (
        "settings.write",
        false,
        "Change plugin settings",
        "Update this plugin's preferences.",
        "修改插件设置",
        "修改此插件自己的设置。",
    ),
    (
        "commands",
        false,
        "Plugin commands",
        "Register and run this plugin's own commands.",
        "插件命令",
        "注册和执行此插件自己的命令。",
    ),
    (
        "menus",
        false,
        "Menu entries",
        "Add this plugin's actions to host menus.",
        "菜单入口",
        "将此插件的操作加入应用菜单。",
    ),
    (
        "ui.interact",
        false,
        "Host prompts",
        "Ask the host to show bounded input and choice dialogs.",
        "宿主交互",
        "请求宿主显示有界的输入和选择对话框。",
    ),
    (
        "views",
        false,
        "Plugin panels",
        "Display plugin-owned panels inside the app.",
        "插件面板",
        "在应用中显示插件自己的面板。",
    ),
    (
        "ai.invoke",
        true,
        "Use configured AI model",
        "Send plugin prompts and permitted selected text to the configured model. Provider charges may apply. Does not grant tools or host actions.",
        "使用已配置的 AI 模型",
        "向已配置的模型发送插件提示和权限允许的所选文本。模型提供商可能收费。此权限不授予工具或宿主操作权限。",
    ),
    (
        "context.selected.list",
        true,
        "Selected context summaries",
        "Ask you to share summaries of selected workspace, tab, session, host, or Note references. Does not read their text.",
        "所选上下文摘要",
        "请求你分享所选工作区、标签页、会话、主机或笔记引用的摘要。此权限不会读取其文本。",
    ),
    (
        "context.selected.read",
        true,
        "Read selected context",
        "Read text from host-selected references under this plugin's permission setting. It may contain private data.",
        "读取所选上下文",
        "根据插件权限设置读取宿主所选引用中的文本，其中可能包含隐私信息。",
    ),
    (
        "clipboard.read",
        true,
        "Read clipboard",
        "Read copied text, which may contain passwords or other sensitive data.",
        "读取剪贴板",
        "读取复制的文本，其中可能包含密码或其他敏感数据。",
    ),
    (
        "clipboard.write",
        true,
        "Write clipboard",
        "Replace clipboard content that you may paste elsewhere.",
        "写入剪贴板",
        "替换剪贴板内容，可能影响你随后粘贴的数据。",
    ),
    (
        "terminal.selection.read",
        true,
        "Share terminal selection",
        "Read only the current selection from the host-selected live terminal. It may contain secrets. Ask mode shows one sharing preview.",
        "分享终端选区",
        "仅读取宿主所选活跃终端的当前选区，可能包含秘密；询问模式显示一次分享预览。",
    ),
    (
        "terminal.input.propose",
        true,
        "Review terminal input draft",
        "Open an editable host draft for one selected terminal. Does not send input or Enter.",
        "审阅终端输入草稿",
        "打开所选终端的可编辑宿主草稿，不发送输入或回车。",
    ),
    (
        "terminal.metadata",
        true,
        "Terminal metadata",
        "Read terminal/session details that may identify hosts and activity.",
        "终端元数据",
        "读取终端和会话信息，可能暴露主机及操作活动。",
    ),
    (
        "terminal.output",
        true,
        "Read terminal output",
        "Receive terminal output through supported providers; it may contain credentials or private data.",
        "读取终端输出",
        "通过支持的提供器接收终端输出，其中可能包含凭据或隐私信息。",
    ),
    (
        "terminal.input",
        true,
        "Send terminal input",
        "Send input to a terminal; input may execute commands or change a remote host.",
        "发送终端输入",
        "向终端发送输入，可能执行命令或更改远程主机。",
    ),
    (
        "terminal.decorate",
        false,
        "Terminal presentation",
        "Provide annotations and visual changes to terminal content.",
        "终端展示",
        "为终端内容提供标注和视觉效果。",
    ),
    (
        "terminal.complete",
        true,
        "Terminal completion",
        "Receive completion context and suggest terminal input.",
        "终端补全",
        "接收补全上下文并建议终端输入。",
    ),
    (
        "terminal.intercept.input",
        true,
        "Rewrite terminal input",
        "Inspect and modify input before delivery. Not every secret/no-echo input can be detected. Developer mode only.",
        "改写终端输入",
        "检查并修改发送前的输入。无法识别所有秘密或无回显输入。仅限开发者模式。",
    ),
    (
        "terminal.intercept.output",
        true,
        "Rewrite terminal output",
        "Inspect and modify output, including information shown as command results. Developer mode only.",
        "改写终端输出",
        "检查并修改输出，包括呈现为命令结果的信息。仅限开发者模式。",
    ),
    (
        "vault.metadata",
        true,
        "Host inventory",
        "Read host metadata that can reveal infrastructure details.",
        "主机清单",
        "读取主机元数据，可能暴露基础设施信息。",
    ),
    (
        "vault.write",
        true,
        "Change host inventory",
        "Request changes to stored host records.",
        "修改主机清单",
        "请求更改保存的主机记录。",
    ),
    (
        "vault.credentials",
        true,
        "Use host credentials",
        "Use approved host credential references through operation-bound leases; this can authenticate to hosts.",
        "使用主机凭据",
        "通过绑定操作的租约使用已批准的主机凭据引用，可能用于向主机认证。",
    ),
    (
        "vault.hostExec",
        true,
        "Run commands on saved servers",
        "Run bounded commands over SSH on servers you explicitly bind to this plugin. Does not expose SSH passwords or private keys.",
        "在已有服务器上执行命令",
        "在你明确绑定的已有服务器上通过 SSH 执行有界命令，不提供 SSH 密码或私钥。",
    ),
    (
        "portForward.read",
        true,
        "Read port forwarding rules",
        "Inspect saved port-forwarding rules and their active tunnel status.",
        "读取端口转发规则",
        "查看已保存的端口转发规则及其隧道状态。",
    ),
    (
        "portForward.manage",
        true,
        "Manage port forwarding tunnels",
        "Create, start, stop, or delete port-forwarding tunnels on bound servers.",
        "管理端口转发隧道",
        "在已绑定的服务器上创建、启动、停止或删除端口转发隧道。",
    ),
    (
        "snippets.read",
        true,
        "Read saved snippets",
        "Read commands and scripts stored in your Snippets library.",
        "读取代码片段",
        "读取片段库中保存的命令与脚本。",
    ),
    (
        "snippets.write",
        true,
        "Manage saved snippets",
        "Create, update, or delete commands and scripts in your Snippets library.",
        "管理代码片段",
        "在片段库中创建、更新或删除命令与脚本。",
    ),
    (
        "workspace.read",
        false,
        "Read open tabs",
        "List open Netcatty tabs and see which tab is currently active.",
        "读取已打开标签页",
        "列出当前打开的 Netcatty 标签页并了解当前活跃标签。",
    ),
    (
        "workspace.navigate",
        false,
        "Switch open tabs",
        "Bring an existing Netcatty tab or workspace into focus.",
        "切换已打开标签页",
        "将现有的 Netcatty 标签页或工作区切换到前台。",
    ),
    (
        "sftp.read",
        true,
        "Read remote files",
        "Read remote file content through supported host APIs.",
        "读取远程文件",
        "通过支持的宿主 API 读取远程文件内容。",
    ),
    (
        "sftp.write",
        true,
        "Change remote files",
        "Write or change remote files through supported host APIs.",
        "修改远程文件",
        "通过支持的宿主 API 写入或修改远程文件。",
    ),
    (
        "network",
        true,
        "Network requests",
        "Contact approved origins. Data sent to them leaves this device.",
        "网络请求",
        "访问已批准的网络来源。发送的数据会离开此设备。",
    ),
    (
        "network.hostStream",
        true,
        "Connections through saved servers",
        "Send and receive arbitrary data through a selected SSH server to a destination reviewed for each connection. Does not expose SSH credentials.",
        "通过已有服务器连接",
        "通过选定的 SSH 服务器向每次确认的地址和端口收发数据，不提供 SSH 密码或私钥。",
    ),
    (
        "network.stream",
        true,
        "TCP and TLS connections",
        "Send and receive data over TCP or TLS at approved endpoints. Data may leave this device.",
        "TCP 和 TLS 连接",
        "通过 TCP 或 TLS 与已批准的端点收发数据。数据可能离开此设备。",
    ),
    (
        "filesystem.read",
        true,
        "Read local files",
        "Read approved local paths, which may contain sensitive files.",
        "读取本地文件",
        "读取已批准的本地路径，其中可能包含敏感文件。",
    ),
    (
        "filesystem.write",
        true,
        "Change local files",
        "Write to approved local paths; existing content may be changed.",
        "修改本地文件",
        "写入已批准的本地路径，可能改变现有文件内容。",
    ),
    (
        "secrets",
        true,
        "Plugin secrets",
        "Store and use this plugin's secrets through OS-backed storage and controlled leases.",
        "插件秘密",
        "通过系统密钥存储与受控租约保存和使用此插件的秘密。",
    ),
    (
        "companion.execute",
        true,
        "Run native programs",
        "Launch digest-verified companion executables with device authority. Developer mode only.",
        "运行本机程序",
        "启动经过摘要校验的辅助可执行程序，拥有设备权限。仅限开发者模式。",
    ),
    (
        "provider.terminal",
        true,
        "Terminal providers",
        "Provide terminal features; separate permissions govern access to terminal data.",
        "终端提供器",
        "提供终端扩展功能；终端数据访问由额外权限控制。",
    ),
    (
        "provider.connection",
        true,
        "Connection provider",
        "Implement a connection backend and handle its session data.",
        "连接提供器",
        "实现连接后端并处理对应会话数据。",
    ),
    (
        "provider.authentication",
        true,
        "Authentication provider",
        "Participate in login challenges using approved credential leases.",
        "认证提供器",
        "使用已批准的凭据租约参与登录验证。",
    ),
    (
        "provider.sync",
        true,
        "Encrypted sync storage",
        "Store encrypted sync objects; this permission does not provide the master key or plaintext vault.",
        "加密同步存储",
        "存储加密同步对象；此权限不提供主密钥或明文凭据库。",
    ),
    (
        "provider.importer",
        true,
        "Import provider",
        "Parse user-selected files into drafts for host review; input files may be sensitive.",
        "导入提供器",
        "解析用户选择的文件并生成供宿主确认的草稿；输入文件可能包含敏感数据。",
    ),
];

pub fn describe_plugin_permission_localized(id: &str, locale: &str) -> PermissionDescription {
    let zh = locale.starts_with("zh");
    if let Some(&(_, sensitive, en_label, en_desc, zh_label, zh_desc)) =
        PERMISSION_TABLE.iter().find(|entry| entry.0 == id)
    {
        return PermissionDescription {
            known: true,
            sensitive,
            label: if zh { zh_label } else { en_label },
            description: if zh { zh_desc } else { en_desc },
        };
    }
    // Legacy aliases retained for older GPUI callers
    match id {
        "terminal.read" => PermissionDescription {
            known: true,
            sensitive: true,
            label: if zh { "读取终端输出" } else { "Read terminal output" },
            description: if zh {
                "插件可以读取终端文本。"
            } else {
                "The plugin can read terminal text."
            },
        },
        "terminal.write" => PermissionDescription {
            known: true,
            sensitive: true,
            label: if zh { "写入终端" } else { "Write to the terminal" },
            description: if zh {
                "插件可以向终端发送按键输入。"
            } else {
                "The plugin can send keystrokes."
            },
        },
        "vault.read" => PermissionDescription {
            known: true,
            sensitive: true,
            label: if zh { "读取已保存主机" } else { "Read saved hosts" },
            description: if zh {
                "插件可以查看主机名称和地址。"
            } else {
                "The plugin can see host names and addresses."
            },
        },
        "network.fetch" => PermissionDescription {
            known: true,
            sensitive: true,
            label: if zh { "发起网络请求" } else { "Make network requests" },
            description: if zh {
                "插件可以访问你批准的主机。"
            } else {
                "The plugin can contact hosts you approve."
            },
        },
        _ => PermissionDescription {
            known: false,
            sensitive: true,
            label: if zh {
                "无法识别的权限"
            } else {
                "Unrecognized permission"
            },
            description: if zh {
                "此版本无法识别该权限，拒绝授权。"
            } else {
                "This version does not recognize this permission. Access is denied."
            },
        },
    }
}

pub fn describe_plugin_permission(id: &str) -> (&'static str, &'static str) {
    let info = describe_plugin_permission_localized(id, "en");
    (info.label, info.description)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestPermissionSummary {
    pub permission: String,
    pub required: bool,
    pub sensitive: bool,
    pub resources: Vec<String>,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestInspection {
    pub id: String,
    pub name: String,
    pub version: String,
    pub publisher: String,
    pub license: String,
    pub description: String,
    pub runtime: String,
    pub engines_netcatty: String,
    pub engines_api: String,
    pub required_features: Vec<String>,
    pub optional_features: Vec<String>,
    pub permissions: Vec<ManifestPermissionSummary>,
    pub contributed_views: Vec<String>,
}

fn localized_manifest_text(value: &Value) -> String {
    value
        .as_str()
        .or_else(|| value.get("en").and_then(Value::as_str))
        .or_else(|| value.get("default").and_then(Value::as_str))
        .or_else(|| value.as_object()?.values().find_map(Value::as_str))
        .unwrap_or_default()
        .to_owned()
}

pub fn inspect_manifest_value(manifest: &Value) -> ManifestInspection {
    let id = manifest["id"].as_str().unwrap_or_default().to_owned();
    let display = localized_manifest_text(&manifest["displayName"]);
    let name = if display.is_empty() {
        localized_manifest_text(&manifest["name"])
    } else {
        display
    };
    let version = manifest["version"].as_str().unwrap_or_default().to_owned();
    let publisher = manifest["publisher"].as_str().unwrap_or_default().to_owned();
    let license = manifest["license"].as_str().unwrap_or_default().to_owned();
    let description = localized_manifest_text(&manifest["description"]);
    let runtime = if manifest["main"]["data"].as_str() == Some("theme") {
        "theme".to_owned()
    } else if manifest["main"]["browser"].is_string() {
        "browser".to_owned()
    } else if manifest["main"]["node"].is_string() {
        "node".to_owned()
    } else {
        "unknown".to_owned()
    };
    let engines_netcatty = manifest["engines"]["netcatty"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let engines_api = manifest["engines"]["api"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let collect_strings = |arr: &Value| -> Vec<String> {
        arr.as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    };
    let required_features = collect_strings(&manifest["features"]["required"]);
    let optional_features = collect_strings(&manifest["features"]["optional"]);
    let mut permissions = Vec::new();
    for (section, required) in [("required", true), ("optional", false)] {
        for item in manifest["permissions"][section]
            .as_array()
            .into_iter()
            .flatten()
        {
            let Some(perm_id) = item
                .as_str()
                .or_else(|| item.get("permission").and_then(Value::as_str))
            else {
                continue;
            };
            let resources = match item.get("resources") {
                Some(Value::Array(list)) => list
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect(),
                _ => vec!["*".to_owned()],
            };
            let reason = item
                .get("reason")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let info = describe_plugin_permission_localized(perm_id, "en");
            permissions.push(ManifestPermissionSummary {
                permission: perm_id.to_owned(),
                required,
                sensitive: info.sensitive,
                resources,
                reason,
            });
        }
    }
    let contributed_views = manifest["contributes"]["views"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| {
            let title = localized_manifest_text(&v["title"]);
            let location = v["location"].as_str().unwrap_or("");
            let vid = v["id"].as_str()?;
            if title.is_empty() {
                Some(format!("{vid} ({location})"))
            } else {
                Some(format!("{title} · {location}"))
            }
        })
        .collect();

    ManifestInspection {
        id,
        name,
        version,
        publisher,
        license,
        description,
        runtime,
        engines_netcatty,
        engines_api,
        required_features,
        optional_features,
        permissions,
        contributed_views,
    }
}

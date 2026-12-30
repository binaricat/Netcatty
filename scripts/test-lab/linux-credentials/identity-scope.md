# 稳定版的服务账号语义

在 Electron v1.2.3（739a304d）和 v1.2.4（de311c13）的内置 Vault 中，未发现独立的服务账号实体、专用存储键或引用类型。非个人登录名可以作为主机内联用户名，也可以保存在可复用的 Identity 中。`svc` 只是夹具取值，不能证明存在独立账号类型。

下表行号适用于两个 tag，除非分别标明。两版的 `KeychainManager.tsx`、`connection.ts`、`useVaultState.ts`、`storageKeys.ts` 和 `sshAuth.ts` 文件逐字节一致。

| 路径 | 稳定版证据 |
|---|---|
| 创建与编辑 | `components/KeychainManager.tsx:465–478` 从草稿构造 Identity，调用 `onSaveIdentity`。`components/vault/VaultViewLayout.tsx:1498`（1.2.3）或 `:1509`（1.2.4）按 id 更新或追加到 identities。 |
| 数据模型 | `domain/models/connection.ts:440–452` 定义用户名、可选域、认证方式、密码或 keyId，没有服务账号类型标记。主机引用 identityId（244）、identityFileId（258 附近）；Telnet 可另用 telnetIdentityId（342）。 |
| 持久化与同步 | `infrastructure/config/storageKeys.ts:62` 指定 `netcatty_identities_v1`。`application/state/useVaultState.ts:882–888,1773–1785` 写入和加载该集合；`infrastructure/persistence/secureFieldAdapter.ts:676–682` 逐项保护和恢复。`domain/sync.ts:277` 同步 Identity 数组。 |
| 连接消费 | `domain/sshAuth.ts:134–168` 按 Host.identityId 解析用户名、认证方式、密码及密钥引用。`components/terminal/runtime/createTerminalSessionStarters.ts:290,514` 对目标与跳板调用同一解析器。另见 `domain/proxyProfiles.ts:89`、`domain/remoteDesktop.ts:776` 和 `domain/telnetDeepLink.ts:43`。 |

两版全树搜索 `ServiceAccount`、`service account`、下划线及连字符变体和中繁体对应词，仅命中 `components/terminal/autocomplete/descriptions.zh-{CN,TW}.json` 中的命令补全说明，例如 Kubernetes ServiceAccount。`domain/sync.ts:153` 的 ProviderAccount 和 `domain/encryptedObjectStorage.ts:7` 的 EncryptedObjectAccount 是云存储账号元数据，不是 Vault 登录凭据。这个结论不覆盖外部服务端账号策略、插件私有存储或云登录迁移。

实验分别检查两端名称：原生改名并冷开后为 `Edited relay`，Electron 回滚冷开后仍为 `jump`。再比对原生目录文件哈希和五字段，区分保全新版资料与旧版实际读取新版编辑。

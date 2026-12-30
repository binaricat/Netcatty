# Windows 备份密钥离线手动测试工具

**交付时尚未运行真实来宾中的 WinCred 与 DPAPI 五阶段流程。** 下列结果是预期行为，不能作为验收通过的证据。

只使用从可信构建端取得并核对过的两份 PowerShell 脚本。程序摘要不验证脚本。测试期间禁止其他进程写入实验目录；重解析点检查不能防止硬链接或检查后的路径替换。无法保证独占时不要运行。

仅限可销毁的独立 Windows 工作组虚拟机。先在虚拟机管理器断开全部网卡、共享目录、剪贴板和设备重定向，确认来宾没有个人资料或其他用户。用本地 `nc-upgrade-lab`（可带数字后缀）登录，不使用宿主账户。脚本检查机型、账户、网卡和默认路由，不能替代虚拟机边界检查。不要为运行夹具修改宿主或降低策略。

在隔离构建环境用 `python scripts/dev-windows.py --no-incremental test --offline --no-run` 构建，取本轮输出的应用测试 exe。用 `Get-FileHash -Algorithm SHA256` 在可信构建端记录摘要，独立传递，不能从待运行副本反算。用只读介质把它和同版 `windows-backup-{dpapi,guest}.ps1` 复制到来宾本地专用空目录 `C:\Lab`，卸载介质。目录仅供测试账户使用，不允许并发写入、目录联接或符号链接。将 exe 命名为 `vault-tests.exe`，在来宾 Windows PowerShell 中执行：

```powershell
$digest = Read-Host 'Trusted build SHA-256'
powershell.exe -NoProfile -NonInteractive -File C:\Lab\windows-backup-dpapi.ps1 -TestBinary C:\Lab\vault-tests.exe -ExpectedSha256 $digest
```

应依次出现 `seed OK`、`missing OK`、`wrong OK`、`restore OK`、`reopen OK`。每步独立进程。应用使用原生资料库和 WinCred；夹具额外使用 CurrentUser DPAPI 封存与回填合成备份密钥，原始密钥只通过匿名管道传递。保留数为 1，另存文件名和 SHA-256，不复制备份。缺槽和错槽时手动备份、升级备份、恢复均须拒绝，旧密文、版本戳、当前记录和槽值须保持。成功恢复可按产品规则创建保护副本，最终冷开须读回原记录。

缺槽和错槽仅指 `ProfileSecrets` 的 `local-vault-backup-key`，不删除或替换 WinCred 设备密钥。设备密钥缺失不在本用例范围内。

仅限一次性离线来宾。仅记录阶段结果。无论成功、失败或中断，都必须销毁来宾或回滚到验收前的干净快照，清除 `C:\Lab\nc-backup-<UUID>` 内全部文件、DPAPI 封存件和 WinCred 设备密钥。仅删除目录无法清理 WinCred。每次复验从干净快照开始。该流程不覆盖系统重启、跨用户、沙箱重建或 Electron 迁移。

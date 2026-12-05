# Terminal Compose Bar

[Compose Bar 设计](compose-bar.md) · [PR 开发顺序](pr-roadmap.md)

## Chip 兼容矩阵

表中列出各终端环境已实现的能力。「待适配」表示当前未接入该环境。「待实现」表示整个 Chip 尚未交付。

| 终端环境 | [Directory Picker](chips/directory-picker/README.md) | [Git Branch](chips/git-branch.md) | [Git Changes](chips/git-changes.md) | [Pull Request](chips/pull-request.md) | [Node Version](chips/node-version.md) |
| --- | --- | --- | --- | --- | --- |
| macOS 本地 Zsh、Bash、sh（直接 shell） | 浏览、切换 | 展示、搜索、切换、删除草稿 | 只读摘要 | 公开 GitHub 仓库的开放 PR 查询 | 待实现（首版范围） |
| Linux 本地 Bash、sh（直接 shell） | 浏览、切换 | 展示、搜索、切换、删除草稿 | 只读摘要 | 公开 GitHub 仓库的开放 PR 查询 | 待实现（首版范围） |
| Windows PowerShell 5.1／7 | FileSystem 目录浏览、切换 | 待适配 | 待适配 | 待适配 | 待实现 |
| Windows CMD | 盘符路径浏览、切换 | 待适配 | 待适配 | 待适配 | 待实现 |
| Windows Git Bash | Windows 盘符映射下浏览、切换 | 待适配 | 待适配 | 待适配 | 待实现 |
| Windows WSL Bash | Linux 目录与挂载盘浏览、切换 | 待适配 | 待适配 | 待适配 | 待实现 |
| Windows Cygwin Bash | Cygwin 路径浏览、切换 | 待适配 | 待适配 | 待适配 | 待实现 |
| Unix SSH | 符合条件的会话通过同一连接的 SFTP 浏览，并在原 shell 切换 | 待适配 | 待适配 | 待适配 | 待实现 |
| GNU Screen | 待接入活动窗口的 cwd 和空提示符 | 待目录层接入后适配 | 待适配 | 待适配 | 待实现 |
| tmux | 待评估活动 pane 的 cwd 和空提示符 | 待适配 | 待适配 | 待适配 | 待实现 |

Pull Request Chip 已通过 macOS 和 Ubuntu 26.04 ARM64 虚拟机的桌面端人工验收。测试范围见 [Pull Request 首版范围](chips/pull-request.md#首版范围)。

其他本地 POSIX shell 的目录浏览取决于 cwd 识别。Git Chip 需要已确认的 cwd，目录和分支的命令操作还需要识别空提示符。各类路径与启动方式的细节见 [Directory Picker 跨平台设计](chips/directory-picker/cross-platform.md)。

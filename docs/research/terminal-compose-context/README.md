# Terminal Compose Bar

[Compose Bar 设计](compose-bar.md) · [PR 开发顺序](pr-roadmap.md)

## 已实现的 Chip

| 终端环境 | [Directory Picker](chips/directory-picker/README.md) | [Git Branch](chips/git-branch.md) | [Git Changes](chips/git-changes.md) |
| --- | --- | --- | --- |
| macOS 本地 Zsh、Bash、sh | 浏览、切换 | 展示、搜索、切换、删除草稿 | 只读摘要 |
| Linux 本地 Bash、sh | 浏览、切换 | 展示、搜索、切换、删除草稿 | 只读摘要 |
| Windows PowerShell 5.1／7 | FileSystem 目录浏览、切换 | 待适配 | 待适配 |
| Windows CMD | 盘符路径浏览、切换 | 待适配 | 待适配 |
| Windows Git Bash | Windows 盘符映射下浏览、切换 | 待适配 | 待适配 |
| Windows WSL Bash | Linux 目录与挂载盘浏览、切换 | 待适配 | 待适配 |
| Windows Cygwin Bash | Cygwin 路径浏览、切换 | 待适配 | 待适配 |
| Unix SSH | 符合条件的会话通过同一连接的 SFTP 浏览，并在原 shell 切换 | 待适配 | 待适配 |
| GNU Screen、tmux | 待接入活动窗口的 cwd 和空提示符 | 待目录层接入后适配 | 待适配 |

其他本地 POSIX shell 的浏览取决于 cwd 识别，命令操作还需要识别空提示符。各类路径与启动方式的细节见 [Directory Picker 跨平台设计](chips/directory-picker/cross-platform.md)。

## 下一批 Chip

| Chip | 状态 | 首版范围 |
| --- | --- | --- |
| [Pull Request](chips/pull-request.md) | 调研完成，待实现 | 本地 macOS／Linux，查询当前 GitHub 分支关联的开放 PR |
| [Node Version](chips/node-version.md) | 调研完成，待实现 | 本地 macOS／Linux，从当前交互 shell 读取实际 Node 版本 |

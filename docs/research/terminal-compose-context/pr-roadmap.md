# PR 开发顺序

当前覆盖范围见 [Chip 兼容矩阵](README.md#chip-兼容矩阵)。Git Branch 已实现分支展示、搜索、切换和删除草稿。

## 下一批 Chip

| 顺序 | PR | 交付范围 |
| --- | --- | --- |
| 1 | [Git Changes 只读摘要](chips/git-changes.md) | 已实现 macOS 和 Linux 本地直接 shell 的改动文件数、增删行和刷新。 |
| 2 | [Pull Request 查询](chips/pull-request.md) | 已实现 macOS 和 Linux 本地直接 shell 的公开 GitHub PR 查询、状态与打开入口。 |
| 3 | [Node Version 只读展示](chips/node-version.md) | 读取当前交互 shell 实际使用的 Node 版本，处理 cwd 和 PATH 变化。 |

## 兼容性 PR

兼容性按会话环境独立提交，可与下一批 Chip 并行推进。每个 Git Branch 适配先确认可执行文件、工作树路径和会话身份，再接入分支读取、切换和删除草稿。

| PR | 范围与依赖 |
| --- | --- |
| Windows 原生 Git Branch | PowerShell、CMD。复用 Windows 目录控制器，验证 Git 查找、路径与各 shell 的命令引用。 |
| Git Bash 的 Git Branch | 绑定 Git for Windows 安装及原 Bash，处理 MSYS 与 Win32 路径。 |
| WSL Bash 的 Git Branch | 在同一发行版和用户下读取工作树与分支，使用原 Bash 的路径语义。 |
| Cygwin Bash 的 Git Branch | 在同一 Cygwin 安装下定位 Git 与工作树，使用原 Bash 的路径语义。 |
| GNU Screen 的 Directory Picker | 识别活动窗口、内层 shell 和空提示符，再接通目录读取与切换。 |
| GNU Screen 的 Git Branch | 复用 Screen 的目录接入，绑定分支读取和发送目标。tmux 按同样依赖另行评估。 |
| Unix SSH 的 Git Branch | 在同一认证会话中读取 Git 状态，并把操作送往原 shell。 |

Directory Picker 的 POSIX 位置上报、路径边界和传输扩展按 shell 或传输拆分。详见 [Directory Picker 待完成](chips/directory-picker/README.md#待完成)。

## 功能扩展 PR

- Git Branch 切换命令简化。确认原 shell 的 Git 目标与菜单使用同一工作树后，发送 `git switch --no-guess -- '分支名'`，保留 Git 原生反馈。
- Git Branch 新建与远程分支分别设计起点选择和跟踪分支检出。
- Git Changes 摘要稳定后接入终端侧栏，提供文件列表和只读 diff。
- Node Version 先验证 nvm 的版本列表和原 shell 切换，再评估其他管理器。

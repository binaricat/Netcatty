# Directory Picker

## 已完成

- 显示当前终端 cwd，支持当前层搜索、父级和子目录导航、目录链接、隐藏目录及刷新。
- 本地覆盖 macOS／Linux 直接 shell，以及 Windows PowerShell 5.1／7 的 FileSystem、CMD 盘符路径、Git Bash 盘符映射、WSL Bash 和 Cygwin Bash。Unix SSH 使用同一认证会话的 SFTP 列出目录。
- 共用目录控制器绑定会话和 cwd 版本，在终端空闲时向原 shell 发送目录切换命令，再用实际 cwd 确认。
- macOS Bash 和 sh 的系统登录提示符 `主机名:目录 用户名$` 供目录和分支操作共用。

## 待完成

| 范围 | 下一步 |
| --- | --- |
| POSIX 位置上报 | 按 shell 接入位置事件。Bash 覆盖 3.2 与 `PROMPT_COMMAND`，Zsh 覆盖 `ZDOTDIR` 与事件，fish 覆盖独立事件和引用。dash／ash 继续使用进程 cwd 回退。 |
| PowerShell／CMD | 补齐 PowerShell profile、受限语言模式及共享目录场景。CMD 验证 `%`、`!`、AutoRun、关闭扩展和 UNC 临时盘符。 |
| Git Bash／WSL／Cygwin | 验证 Git Bash 共享路径和虚拟挂载，补充 WSL 2、其他发行版与 shell 的覆盖验证，补齐 Cygwin 自定义挂载前缀和共享路径。 |
| 嵌套 shell 与远程 | GNU Screen 先绑定活动窗口及内层 shell 的 cwd，再判断该窗口的空提示符。tmux、su／sudo、容器和其他远程传输分别明确 shell 与文件系统映射。 |

[Chip 兼容矩阵](../../README.md#chip-兼容矩阵) · [跨平台设计](cross-platform.md) · [交互示意](demo.html) · [PR 开发顺序](../../pr-roadmap.md)

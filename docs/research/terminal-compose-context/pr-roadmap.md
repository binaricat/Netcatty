# PR 开发顺序

| 顺序 | PR | 交付范围 |
| --- | --- | --- |
| 1 | [Git Branch 搜索与切换](chips/git-branch.md) | 当前开发分支。覆盖本地 macOS／Linux 的直接 shell。选择后向当前终端发送 `git switch`，按实际 HEAD 更新。 |
| 2 | [Git Changes 只读摘要](chips/git-changes.md) | 复用工作树识别，先确定并交付改动文件数、增删行和刷新规则。 |
| 3 | [Pull Request 查询](chips/pull-request.md) | 根据仓库、remote 和分支查找关联的开放 GitHub PR，显示编号并提供打开入口。 |
| 4 | [Node Version 只读展示](chips/node-version.md) | 读取当前 shell 实际使用的 Node 版本，处理 cwd 和 PATH 变化。 |

## 独立 PR 待排期

| 工作 | 交付范围 |
| --- | --- |
| Windows Git Branch | 先验证 PowerShell 和 CMD 的 Git 执行环境，再单独验证 Git Bash、WSL 和 Cygwin 的路径与 Git 上下文。 |
| GNU Screen | 先识别活动窗口和内层 shell，接通目录读取与切换，再复用 Git Branch 的工作树读取和命令入口。tmux 按相同边界单独评估。 |
| Git Changes 详情 | 在统计口径稳定后接入终端侧栏，提供文件列表和只读 diff。 |
| Node 版本切换 | 先验证 nvm 的列表读取和原 shell 切换，其余管理器分别评估。 |
| 目录兼容与远程扩展 | 按 shell 或传输拆分。详见 [Directory Picker 待完成](chips/directory-picker/README.md#待完成) 和 [Git Branch 待完成](chips/git-branch.md#待完成)。 |

# Git Branch：分支显示与切换

## 当前实现

本地 macOS／Linux 的撰写栏在 Git 工作树中显示当前分支。空仓库显示初始分支，detached HEAD 显示短提交哈希，离开工作树后隐藏芯片。长名称在芯片内截断，悬停显示全名。

目录控制器提供已确认的 cwd。终端进程通过 Git 识别工作树和 HEAD，支持从子目录进入和从关联 worktree 读取独立的分支状态。目录变化与终端命令结束触发读取，结果绑定当前会话及其 cwd。Git 优先使用会话显式配置的 `PATH`，默认使用登录 shell 的命令搜索路径。

## 交互参考

Warp 的分支菜单提供搜索、整行高亮和完整分支名称，芯片保留长名称尾部。分支候选范围、选择后的关闭时机及创建入口留待切换阶段确认。

## 后续阶段

1. 接入可搜索的本地分支列表，标记当前分支，由用户选择目标。执行前重新确认当前会话和工作树，执行后读取 HEAD。Git 处理未提交改动冲突和分支占用，菜单展示失败原因。
2. Git Changes 复用工作树识别，提供变更统计与详情。Pull Request 使用工作树与分支关联托管服务。
3. 分别验证 Windows 各 shell 与 SSH 的 Git 执行环境、工作树路径和切换能力。继续调研远程分支、分支创建和键盘交互。

参考：[Warp prompt](https://docs.warp.dev/terminal/appearance/prompt/)；[2025 changelog](https://docs.warp.dev/changelog/2025/)的分支搜索；[2026 changelog](https://docs.warp.dev/changelog/2026/)的创建分支记录；[2023 changelog](https://docs.warp.dev/changelog/2023/)的 detached HEAD 展示。

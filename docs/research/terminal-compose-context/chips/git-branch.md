# Git Branch

## 已完成

- **已合入**。本地 macOS／Linux 的直接 shell 显示当前分支，detached HEAD 显示短哈希，初始分支显示分支名。
- **本轮待提交**。菜单支持搜索本地分支和键盘选择。选择后向当前终端发送 `git switch`，关闭菜单并保留草稿。终端显示命令和 Git 原生结果，chip 随活动重读实际 HEAD。目录控制器在发送前确认当前会话、目录和空提示符。

## 待完成

- Windows 和 SSH 分别确认 Git 的可执行文件、工作树路径和会话身份。GNU Screen 依赖目录层先绑定活动窗口与内层 shell。
- 远程分支与新建分支分别调研命令范围和菜单交互。

[PR 开发顺序](../pr-roadmap.md)

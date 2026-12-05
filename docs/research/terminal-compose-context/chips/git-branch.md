# Git Branch

## 已实现

- 本地 macOS／Linux 的直接 shell 显示当前分支，detached HEAD 显示短哈希，初始分支显示分支名。
- 菜单支持搜索本地分支和键盘选择，并按本次查询的 HEAD 标记当前分支。切换命令绑定菜单所在的工作树，终端显示 Git 原生结果，chip 根据实际 HEAD 刷新。
- 其他本地分支的删除按钮填入 `git branch -d -- '分支名'` 并将焦点交给输入区。回车在原会话执行草稿，并将 Git 绑定到菜单读取的工作树。终端显示 Git 的删除结果。发送或取消后恢复原草稿。

## 待完成

- Windows 按 PowerShell／CMD、Git Bash、WSL Bash、Cygwin Bash 分别适配 Git 与工作树路径。Unix SSH 在原会话中获取 Git 状态和分支。GNU Screen 依赖目录层先绑定活动窗口与内层 shell。
- 新建分支先确定起点和创建后是否切换，再设计命令草稿。远程分支先明确跟踪分支的展示和检出规则。

[Chip 兼容矩阵](../README.md#chip-兼容矩阵) · [PR 开发顺序](../pr-roadmap.md)

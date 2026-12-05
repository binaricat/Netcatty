# Node Version

## 已完成

已调研版本展示与管理器菜单。当前 PATH 中可用的 Node 版本和版本管理器提供的版本列表分别建模。

## 待完成

- **只读 PR**。读取当前交互 shell 使用的 Node 版本，确定项目内外的显示规则以及 cwd、PATH 变化后的刷新方式。
- **切换 PR**。先验证 nvm 的发现、版本列表和原 shell 中的切换命令，执行后重读实际版本。fnm、Volta、asdf、mise 及安装入口分别评估。

[Chip 兼容矩阵](../README.md#chip-兼容矩阵) · [PR 开发顺序](../pr-roadmap.md) · [Warp 版本切换参考](https://docs.warp.dev/changelog/2025/)

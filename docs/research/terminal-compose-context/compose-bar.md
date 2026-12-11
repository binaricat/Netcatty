# Compose Bar 设计

Compose Bar 位于终端下方。顶栏先显示当前会话的 Context Chips，再显示固定快捷命令。下方输入区管理草稿和选区。Context Chips 沿用终端主题，长文本截断并提供完整值。菜单支持键盘操作，关闭后将焦点交回输入区。

“设置 → 终端 → Context Chips”控制上下文芯片，默认开启。会话切换时按当前终端重新绑定芯片。草稿、选区和快捷命令由撰写栏分别管理。

## 状态与操作

- `domain/` 定义路径、Git 状态和命令构造规则。`application/state/` 管理当前会话、数据刷新和请求生命周期。
- 文件系统、Git 和 shell 集成由 `infrastructure/services/` 与 Electron bridge 提供。`components/terminal/` 负责布局、菜单、焦点和主题。
- 目录和 Git Branch 共用已确认的工作目录。操作绑定当前终端，发送前确认会话、目录和空提示符，保留撰写栏草稿。
- 命令类 chip 在原终端执行操作，终端显示命令和原生输出。chip 根据实际状态刷新。菜单提示用于数据读取和发送前的状态。
- 删除分支等需要用户确认的操作先在输入区生成独立草稿。发送沿用会话和提示符检查，完成或取消后恢复原草稿。
- Git Changes 和 Pull Request 复用 Git Branch 的工作树识别。Git Changes 提供只读摘要，文件列表和 diff 计划接入终端侧栏。Pull Request 按远程仓库和分支查询。Node Version 计划从当前交互 shell 获取运行时信息。

[Chip 兼容矩阵](README.md#chip-兼容矩阵)

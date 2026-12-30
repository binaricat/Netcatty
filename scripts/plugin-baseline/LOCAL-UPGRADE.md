# GPUI 本地插件升级验证

在独立测试配置里打开设置 → 插件 → 插件管理，使用本地导入分别选择两个 .ncpkg 文件。

1. 从 `original/` 导入 Monitor 0.2.6 和 Database 0.3.6，分别启用。打开两个工作台，检查新建面板和新建连接对话框。
2. 从 `next/` 导入 Monitor 0.2.7-gpui.1 和 Database 0.3.7-gpui.1。检查启用状态和两个工作台。升级后需要重新确认的授权按提示处理。
3. 在同一个测试配置中重新导入本目录 `original/` 下的两个包，核对回滚结果。回滚切换程序版本，不恢复历史数据。

这四个文件来自同一次窗口测试。请保留整组。宿主会拒绝版本相同但内容不同的包，包括其他构建产生的同版本预发布包。上一级目录的同版本修复包仅用于全新配置，不能用于本次升级。不要将这些临时验证包用于生产资料。

在 GPUI 工程根目录运行 `NETCATTY_UPGRADE_CHECKS=1 bash scripts/plugin-baseline/build-repaired.sh` 生成新的一组。设置 `NETCATTY_ORIGINAL_PACKAGES` 指向固定原版包目录，`NETCATTY_TEST_BINARY` 指向带 ui-tests 的 GPUI 测试程序。可用 `NETCATTY_HOST_ROOT` 选择含构建依赖的宿主工程。只有整套检查通过后才保留升级和回滚包。用于延迟采样和同版本冲突的测试变体不在升级目录中。

## 换包时仍有请求待确认

以下命令使用新的临时配置。把 `NETCATTY_UPGRADE_PACKAGES` 指向含 `original/` 和 `next/` 的升级目录。

```sh
"$NETCATTY_TEST_BINARY" --ignored --exact \
  shell::plugin_settings_tests::source_upgrade::settings_pending_transition \
  --nocapture --test-threads=1
```

Monitor 测试在主机已选中但尚未确认时换包，检查旧选择器和搜索输入框释放，再打开新的选择器并取消。Database 使用内置示例库，升级生效时让旧的另存为对话框返回临时目录里的已有文件，回滚并释放旧页面后返回不存在的路径。测试对话框结果由 GPUI 模拟。日志中 `mounted=true` 表示返回已有文件路径时旧页面仍在。测试结束时检查已有文件内容不变、未创建新文件，也未写入主机和文件授权。

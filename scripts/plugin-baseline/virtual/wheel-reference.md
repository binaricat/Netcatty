# 表格滚动与行选择复测

在 GPUI 仓库根目录运行。使用已安装依赖的相邻 Electron 仓库，位置不同时设置 `NETCATTY_HOST_ROOT`。GPUI 测试使用本地编译的测试程序，原版数据库打包另需相邻的 Database 仓库及离线依赖。

```sh
node scripts/plugin-baseline/virtual/wheel-reference.mjs
"$NETCATTY_TEST_BINARY" semantic_renderer::scroll:: --test-threads=1
bash scripts/plugin-baseline/virtual/check.sh "$NETCATTY_TEST_BINARY"
NETCATTY_ROWS_ROUNDS=2 bash scripts/plugin-baseline/database/rows-check.sh "$NETCATTY_TEST_BINARY"
```

- Electron 在独立的隐藏窗口中加载原版 `PluginDataGrid.tsx`，用本地 Tailwind 构建组件布局样式。数据为 24 列、120 行的测试数据，另放一组普通嵌套滚动区域验证浏览器行为。结果保留在 `target/plugin-baseline/wheel-reference.*/trace.log`，临时构建和窗口配置在结束后删除。此项不连接数据库。
- GPUI 的独立样例覆盖大列表、日历和表格。数据库短测通过原版 Database 0.3.6 在内存中的 SQLite 示例库运行同样大小的宽表查询，随后打开万行表，编辑、滚回、撤销并检查勾选行为。长测单独统计万行表的开销。macOS 下可为最后一条命令另加 `NETCATTY_ROWS_LEAKS=1` 检查退出后的内存。
- 预期宽表依次到达右上、右下、左下、左上、右下、左上角。滚到右端后继续向右下方滑动，纵向仍须生效。边界坐标取决于窗口和滚动条尺寸，两端按可见的角落比较。嵌套滚动时内层能移动就只移动内层，两轴都触边后再滚才移动外层，纯横向输入不能让纵向外层上下移动。
- 勾选一行后，按下空格并重复两次，选择应保持。松开时只取消一次。独立示例同时核对行选择记录和复选框本身，原版数据库通过批量编辑栏显示的选中数验证。

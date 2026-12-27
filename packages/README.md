# GPUI 插件开发

GPUI 在本仓库维护插件 SDK、打包工具和协议。Rust 宿主继续负责权限、生命周期、QuickJS 和原生绘制。使用 Node 24、npm、Python 3、Rust stable 和 rustfmt，在仓库根目录执行以下命令。

```sh
npm ci --ignore-scripts
npm run build:plugin-packages
npm test
node packages/plugin-cli/dist/cli.js validate examples/plugins/hello-netcatty
mkdir -p target
npm run pack:plugin-react -- examples/plugins/source-notebook target/notebook.ncpkg --release
```

最后一条命令使用一个尚不存在的输出文件。测试包沿用原插件标识，仅在隔离配置中安装。

| 目录 | 维护内容 |
| --- | --- |
| [plugin-contract](plugin-contract) | JSON Schema、TypeScript 类型与限制 |
| [plugin-sdk](plugin-sdk) | 插件 API、React 组件、语义树和 [React 源码构建入口](plugin-sdk/experiments/react-source) |
| [plugin-cli](plugin-cli) | 清单校验、兼容性检查、打包与解包 |
| [示例](../examples/plugins) | Hello、Starter、Notebook 和 HTTP 授权测试 |

修改 [协议源文件](plugin-contract/schema/plugin-contract.schema.json) 后运行 `npm run generate:plugin-contract`，一并审查 TypeScript 和 Rust 宿主使用的生成文件。该指令也从 SDK 生成历史视图转换脚本。`npm run check:plugin-contract` 只检查差异。只构建工具链可运行 `npm run build:plugin-runtime-deps`。

## 验证范围

- 单独检出 GPUI 即可构建 SDK、CLI 和示例。部分样式测试依赖同级 netcatty-monitor-plugin 与 netcatty-database-plugin 仓库中的固定版本。缺少源码时这些用例会显示跳过。
- 两个插件仓库都在时，运行 `bash scripts/test-plugin-react-source.sh` 验证原版插件。运行 `bash scripts/plugin-baseline/build-repaired.sh` 构建隔离修复包。原生测试可用 NETCATTY_TEST_BINARY 指定带 ui-tests 的 GPUI 测试程序。
- 原生构建默认使用本仓库。旧脚本支持通过 NETCATTY_HOST_ROOT 显式覆盖。比较 Electron 窗口像素或验证 Electron 运行时的专用脚本仍需另备 Electron 工程，仅在运行对照命令时设置该变量。
- 初始源码来自 [Netcatty f08116415](https://github.com/binaricat/Netcatty/commit/f0811641599cb8fcfe87f8aba7010f037c69c9b8)，按 [GPL-3.0-or-later](LICENSE) 维护。CLI 的清单样本和 SDK 的图表、远程树验证样本保存在各自 test/fixtures 中，仅供测试。更新基准时应注明版本并复核差异。

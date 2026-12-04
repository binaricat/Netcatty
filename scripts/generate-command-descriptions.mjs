/**
 * Regenerate components/terminal/autocomplete/commandDescriptions.ts from the
 * Fig specs and the committed zh-CN/zh-TW description dictionaries.
 *
 * Commands whose spec has no root description use the reviewed table below.
 * Run with: node --import tsx scripts/generate-command-descriptions.mjs
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { createRequire } from 'node:module';

const rootDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const targetPath = path.join(rootDir, 'components/terminal/autocomplete/commandDescriptions.ts');
const descriptionDir = path.join(rootDir, 'components/terminal/autocomplete');
const electronDir = path.join(rootDir, 'electron');

const { loadFigSpec, registerFigSpecHandlers } = createRequire(import.meta.url)(
  path.join(electronDir, 'main/registerBridges.cjs'),
);
const handlers = new Map();
registerFigSpecHandlers({ handle: (name, handler) => handlers.set(name, handler) }, electronDir);

const simplified = JSON.parse(fs.readFileSync(path.join(descriptionDir, 'descriptions.zh-CN.json'), 'utf8'));
const traditional = JSON.parse(fs.readFileSync(path.join(descriptionDir, 'descriptions.zh-TW.json'), 'utf8'));
const { COMMAND_DESCRIPTIONS: existing } = await import(pathToFileURL(targetPath).href);

/**
 * Reviewed descriptions. Used when the Fig spec has none, and to override a
 * spec or dictionary hint whose Chinese translation is missing or wrong.
 */
const MANUAL = {
  agrippa: ['Generate a React app with a flexible generator', '使用灵活生成器创建 React 应用', '使用靈活產生器建立 React 應用'],
  airflow: ['Workflow scheduler for authoring, scheduling and monitoring data pipelines', '用于编写、调度和监控数据管道的工作流调度器', '用於編寫、排程和監控資料管道的工作流排程器'],
  argo: ['Workflow engine for Kubernetes', 'Kubernetes 工作流引擎', 'Kubernetes 工作流程引擎'],
  assimp: ['Open Asset Import Library', '开放资产导入库（3D 模型）', '開放資產匯入庫（3D 模型）'],
  babel: ['JavaScript compiler', 'JavaScript 编译器', 'JavaScript 編譯器'],
  barnard59: ['Streaming data pipelines with JavaScript', '使用 JavaScript 构建流式数据管道', '使用 JavaScript 構建串流資料管道'],
  bunx: ['Run a package binary with Bun', '使用 Bun 运行软件包二进制', '使用 Bun 執行軟體包二進位檔'],
  bw: ['Bitwarden CLI', 'Bitwarden 命令行工具', 'Bitwarden 命令列工具'],
  bwdc: ['Bitwarden Directory Connector', 'Bitwarden 目录连接器', 'Bitwarden 目錄連接器'],
  bws: ['Bitwarden Secrets Manager CLI', 'Bitwarden Secrets Manager 命令行工具', 'Bitwarden Secrets Manager 命令列工具'],
  cdk8s: ['CDK for K8s', 'Kubernetes 的 CDK', 'Kubernetes 的 CDK'],
  cl: ['Commerce Layer CLI', 'Commerce Layer 命令行工具', 'Commerce Layer 命令列工具'],
  commercelayer: ['Commerce Layer CLI', 'Commerce Layer 命令行工具', 'Commerce Layer 命令列工具'],
  cosign: ['Container image signing and verification', '容器镜像签名与验证', '容器映像簽章與驗證'],
  'create-next-app': ['Create a new Next.js app', '创建新的 Next.js 应用', '建立新的 Next.js 應用'],
  'create-redwood-app': ['Create a new RedwoodJS app', '创建新的 RedwoodJS 应用', '建立新的 RedwoodJS 應用'],
  'create-remix': ['Create a new Remix app', '创建新的 Remix 应用', '建立新的 Remix 應用'],
  csdx: ['Content Stack CLI', 'Contentstack 内容管理平台命令行工具', 'Contentstack 內容管理平台命令列工具'],
  defaults: ['Command line interface to a user\'s defaults', '用于读写用户默认设置（defaults）的命令行界面', '用於讀寫使用者預設設定（defaults）的命令列介面'],
  dotslash: ['Run portable executables with a metadata file', '使用元数据文件运行可移植可执行文件', '使用中繼資料檔案執行可攜式執行檔'],
  'elm-review': ['Static analysis for Elm', 'Elm 静态分析工具', 'Elm 靜態分析工具'],
  envchain: ['Set environment variables with macOS keychain or D-Bus secret service', '使用 macOS 钥匙串或 D-Bus 密钥服务设置环境变量', '使用 macOS 鑰匙圈或 D-Bus 密鑰服務設定環境變數'],
  expressots: ['ExpressoTS CLI', 'ExpressoTS 命令行工具', 'ExpressoTS 命令列工具'],
  ffmpeg: ['Play, record, convert, and stream audio and video', '播放、录制、转换和流式传输音频和视频', '播放、錄製、轉換及串流音訊和影片'],
  firebase: ['Firebase CLI', 'Firebase 命令行工具', 'Firebase 命令列工具'],
  gatsby: ['Gatsby CLI', 'Gatsby 命令行工具', 'Gatsby 命令列工具'],
  'git-flow': ['A collection of Git extensions to provide high-level repository operations for Vincent Driessen\'s branching model', '一组 Git 扩展，为 Vincent Driessen 的分支模型提供高级仓库操作', '一組 Git 擴充，為 Vincent Driessen 的分支模型提供高階倉庫操作'],
  goto: ['Jump to directories by name', '按名称跳转目录', '按名稱跳轉目錄'],
  graphcdn: ['GraphCDN CLI', 'GraphCDN 命令行工具', 'GraphCDN 命令列工具'],
  grex: ['Command-line tool for generating regular expressions from user-provided test cases', '根据用户提供的测试用例生成正则表达式的命令行工具', '根據使用者提供的測試案例生成正規表示式的命令列工具'],
  gt: ['Graphite.dev CLI', 'Graphite.dev 命令行工具', 'Graphite.dev 命令列工具'],
  homey: ['Homey CLI', 'Homey 命令行工具', 'Homey 命令列工具'],
  ibus: ['Input method framework for Linux', 'Linux 输入法框架', 'Linux 輸入法框架'],
  join: ['The join utility performs an \'equality join\' on the specified files and writes the result to the standard output. The \'join field\' is the field in each file by which the files are compared. The first field in each line is used by default. There is one line in the output for each pair of lines in file1 and file2 which have identical join fields. Each output line consists of the join field, the remaining fields from file1 and then the remaining fields from file2', 'join 工具对指定文件执行“等值连接”，并将结果写入标准输出。“连接字段”是各文件中用于比较的字段，默认使用每行的第一个字段。file1 与 file2 中连接字段相同的每一对行都会输出一行；每行由连接字段、file1 的其余字段和 file2 的其余字段组成', 'join 工具對指定檔案執行“等值聯結”，並將結果寫入標準輸出。“聯結欄位”是各檔案中用於比較的欄位，預設使用每行的第一個欄位。file1 與 file2 中聯結欄位相同的每一對行都會輸出一行；每行由聯結欄位、file1 的其餘欄位和 file2 的其餘欄位組成'],
  kitty: ['GPU-accelerated terminal emulator', 'GPU 加速的终端模拟器', 'GPU 加速的終端機模擬器'],
  klist: ['Reads and displays the current tickets in the credential cache (also known as the ticket file)', '读取并显示凭据缓存（也称为票据文件）中的当前票据', '讀取並顯示憑證快取（也稱為票證檔案）中的目前票證'],
  kubecolor: ['Colorized kubectl output', '为 kubectl 输出着色', '為 kubectl 輸出著色'],
  kubectl: ['Kubernetes command-line tool', 'Kubernetes 命令行工具', 'Kubernetes 命令列工具'],
  maigret: ['Maigret is an easy-to-use and powerful OSINT tool for collecting a dossier on a person by username only', 'Maigret 是一款易用且强大的 OSINT 工具，可仅通过用户名收集某人的档案资料', 'Maigret 是一款易用且強大的 OSINT 工具，可僅通過使用者名稱收集某人的個人背景資料'],
  make: ['Build automation tool', '构建自动化工具', '構建自動化工具'],
  mask: ['Run commands defined in a Markdown file', '运行 Markdown 文件中定义的命令', '執行 Markdown 檔案中定義的命令'],
  meroxa: ['The Meroxa CLI', 'Meroxa 命令行工具', 'Meroxa 命令列工具'],
  mgnl: ['Magnolia CLI is a command line interface (CLI) tool to set up and facilitate light development with Magnolia', 'Magnolia CLI 是一个命令行界面（CLI）工具，用于搭建并辅助 Magnolia 轻量开发', 'Magnolia CLI 是一個命令列介面（CLI）工具，用於搭建並輔助 Magnolia 輕量開發'],
  minectl: ['Create Minecraft Server on different cloud provider', '在不同的云服务提供商上创建 Minecraft 服务器', '在不同的雲端供應商上建立 Minecraft 伺服器'],
  mosh: ['Mobile shell for roaming SSH sessions', '支持漫游 SSH 会话的移动 shell', '支援漫遊 SSH 工作階段的行動 shell'],
  nextflow: ['Nextflow enables scalable and reproducible scientific workflows using software containers. It allows the adaptation of pipelines written in the most common scripting languages', 'Nextflow 使用软件容器实现可扩展且可复现的科学工作流，可调整以最常用脚本语言编写的流水线', 'Nextflow 使用軟體容器實現可擴充且可復現的科學工作流，可調整以最常用指令碼語言編寫的流水線'],
  ngrok: ['Tunnel local ports to public URLs and inspect traffic', '通过隧道将本地端口映射到公共 URL 并检查流量', '透過隧道將本地連接埠映射到公開 URL 並檢查流量'],
  nuxi: ['Nuxt 3 CLI', 'Nuxt 3 命令行工具', 'Nuxt 3 命令列工具'],
  nuxt: ['Vue framework for building web applications', '用于构建 Web 应用的 Vue 框架', '用於構建 Web 應用程式的 Vue 框架'],
  nvm: ['Node Version Manager', 'Node 版本管理器', 'Node 版本管理器'],
  'oh-my-posh': ['Prompt theme engine', '提示符主题引擎', '提示字元主題引擎'],
  onboardbase: ['Onboardbase manages app secrets and credentials securely with team work and contractors in mind', 'Onboardbase 安全管理应用机密和凭据，充分考虑团队协作与承包商', 'Onboardbase 安全管理應用機密和憑證，充分考慮團隊協作與承包商'],
  paste: ['The paste utility concatenates the corresponding lines of the given input files, replacing all but the last file\'s newline characters with a single tab character, and writes the resulting lines to standard output.  If end-of-file is reached on an input file while other input files still contain data, the file is treated as if it were an endless source of empty lines', 'paste 工具把各输入文件对应的行拼接起来，除最后一个文件外，把换行符替换为单个制表符，并将结果写入标准输出。若某个输入文件已到末尾而其他文件仍有数据，该文件被视作无限的空行来源', 'paste 工具把各輸入檔案對應的行拼接起來，除最後一個檔案外，把換行字元替換為單個定位字元，並將結果寫入標準輸出。若某個輸入檔案已到末尾而其他檔案仍有資料，該檔案被視作無限的空行來源'],
  pgcli: ['PostgreSQL CLI with autocompletion', '带自动补全的 PostgreSQL 命令行工具', '帶自動補全的 PostgreSQL 命令列工具'],
  pkgutil: ['Query and manipulate for macOS Installer packages and receipts', '查询和操作 macOS 安装程序软件包和收据', '查詢和操作 macOS 安裝程式軟體包和收據'],
  planter: ['Create and manage project planters', '创建和管理项目模板（planter）', '建立和管理專案範本（planter）'],
  playwright: ['End-to-end testing framework', '端到端测试框架', '端對端測試框架'],
  progressline: ['⏳Track commands progress in a compact one-line format', '⏳以紧凑的单行格式跟踪命令进度', '⏳以緊湊的單行格式追蹤命令進度'],
  publish: ['Publish and deploy websites', '发布和部署网站', '發布和部署網站'],
  pytest: ['Python testing framework', 'Python 测试框架', 'Python 測試框架'],
  sanity: ['Sanity CLI tool for managing Sanity installations, managing plugins, schemas and datasets', '用于管理 Sanity 安装、插件、模式和数据集的 Sanity CLI 工具', '用於管理 Sanity 安裝、外掛、結構描述和資料集的 Sanity CLI 工具'],
  sfdx: ['Salesforce CLI', 'Salesforce 命令行工具', 'Salesforce 命令列工具'],
  'shell-config': ['Manage shell configuration', '管理 shell 配置', '管理 shell 設定'],
  shortcuts: ['Command-line utility for running shortcuts', '用于运行快捷指令的命令行工具', '用於執行捷徑的命令列工具'],
  sidekiq: ['Background job framework for Ruby', 'Ruby 的后台作业框架', 'Ruby 的背景工作框架'],
  simctl: ['Control iOS simulators', '控制 iOS 模拟器', '控制 iOS 模擬器'],
  speedtest: ['Measure internet connection speed', '测量网络连接速度', '測量網路連線速度'],
  sta: ['Generate api via swagger scheme', '根据 Swagger 规范生成 API', '根據 Swagger 規格生成 API'],
  stepzen: ['The StepZen CLI is the primary way to build, deploy and test your schemas on StepZen', 'StepZen CLI 是在 StepZen 上构建、部署和测试 GraphQL 模式的主要方式', 'StepZen CLI 是在 StepZen 上構建、部署和測試 GraphQL 模式的主要方式'],
  su: ['Switch user or run a command as another user', '切换用户或以其他用户身份运行命令', '切換使用者或以其他使用者身分執行命令'],
  'swagger-typescript-api': ['Generate api via swagger scheme', '根据 Swagger 规范生成 API', '根據 Swagger 規格生成 API'],
  symfony: ['Symfony Binary', 'Symfony CLI 可执行文件', 'Symfony CLI 可執行檔'],
  systemctl: ['Control the systemd system and service manager', '控制 systemd 系统和服务管理器', '控制 systemd 系統與服務管理員'],
  tac: ['Concatenate and print files in reverse', '反向连接并打印文件', '反向串接並輸出檔案內容'],
  tailscale: ['WireGuard-based mesh VPN', '基于 WireGuard 的网状 VPN', '基於 WireGuard 的網狀 VPN'],
  tangram: ['Build and run Tangram applications', '构建和运行 Tangram 应用', '構建和執行 Tangram 應用程式'],
  task: ['Task runner', '任务运行器', '任務執行器'],
  traceroute: ['Print the route packets take to network host', '打印数据包到网络主机所经过的路由', '列印封包到網路主機所經過的路由'],
  trash: ['Trash, move files/folders to the trash', 'Trash，将文件/文件夹移到废纸篓', 'Trash，將檔案/資料夾移到垃圾桶'],
  vale: ['A syntax-aware linter for prose built with speed and extensibility in mind', '注重速度与可扩展性的语法感知文本检查工具', '注重速度與可擴充性的語法感知文字檢查工具'],
  visudo: ['Visudo edits the sudoers file, which defines the users and groups with administrator rights', 'Visudo 编辑 sudoers 文件，该文件定义了具有管理员权限的用户和组', 'Visudo 編輯 sudoers 檔案，該檔案定義了具有管理員權限的使用者和群組'],
  'wasm-pack': ['Build Rust-generated WebAssembly packages', '构建 Rust 生成的 WebAssembly 软件包', '構建 Rust 產生的 WebAssembly 軟體包'],
  webpack: ['JavaScript module bundler', 'JavaScript 模块打包器', 'JavaScript 模組打包器'],
  wget: ['A non-interactive network retriever', '非交互式网络下载工具', '非互動式網路下載工具'],
  wing: ['Wing language toolchain', 'Wing 语言工具链', 'Wing 語言工具鏈'],
  xcrun: ['Find and execute the named command line tool from the active xCode developer directory', '从当前活动的 Xcode 开发者目录中查找并执行指定的命令行工具', '從目前作用中的 Xcode 開發者目錄中尋找並執行指定的命令列工具'],
  z: ['Jump to frequently used directories', '跳转到常用目录', '跳轉到常用目錄'],
};

const names = (await handlers.get('netcatty:figspec:list')(null, 'linux'))
  .filter((name) => !name.includes('/'));
if (names.length === 0) {
  throw new Error('Fig spec list is empty; refusing to rewrite command descriptions');
}

const unknownManual = Object.keys(MANUAL).filter((name) => !names.includes(name));
if (unknownManual.length > 0) {
  throw new Error(`Manual command descriptions reference unknown commands: ${unknownManual.join(', ')}`);
}

const failures = [];
const specs = new Map(await Promise.all(names.map(async (name) => {
  try {
    return [name, await loadFigSpec(electronDir, name, 'linux')];
  } catch (error) {
    failures.push(`${name}: ${error?.message ?? error}`);
    return [name, null];
  }
})));
if (failures.length > 0) {
  throw new Error(`Failed to load Fig specs:\n${failures.join('\n')}`);
}

// Seed only commands that still exist so removed specs cannot linger forever.
const result = Object.fromEntries(
  names.filter((name) => existing[name]).map((name) => [name, existing[name]]),
);
for (const name of names) {
  const spec = specs.get(name);
  const manual = MANUAL[name];
  const en = manual?.[0] || spec?.description?.trim() || existing[name]?.en || '';
  if (!en) continue;
  // Only carry the previous translation over when the English source is
  // unchanged; otherwise the new description would silently pair with an old
  // translation.
  const sameEnglish = existing[name]?.en === en;
  const zhCN = manual?.[1] ?? simplified[en] ?? (sameEnglish ? existing[name]?.zhCN : undefined);
  const zhTW = manual?.[2] ?? traditional[en] ?? (sameEnglish ? existing[name]?.zhTW : undefined);
  result[name] = {
    en,
    ...(zhCN ? { zhCN } : {}),
    ...(zhTW ? { zhTW } : {}),
  };
}

const missingZhCN = Object.entries(result).filter(([, value]) => !value.zhCN).map(([name]) => name);
const missingZhTW = Object.entries(result).filter(([, value]) => !value.zhTW).map(([name]) => name);

const lines = Object.keys(result).sort().map((name) => {
  const value = result[name];
  const fields = [`en: ${JSON.stringify(value.en)}`];
  if (value.zhCN) fields.push(`zhCN: ${JSON.stringify(value.zhCN)}`);
  if (value.zhTW) fields.push(`zhTW: ${JSON.stringify(value.zhTW)}`);
  return `  ${JSON.stringify(name)}: { ${fields.join(', ')} },`;
});

fs.writeFileSync(targetPath, `// Generated from @withfig/autocomplete + local specs and the committed
// zh-CN/zh-TW autocomplete dictionaries. Regenerate when specs change.
export type CommandDescription = { en: string; zhCN?: string; zhTW?: string };

export const COMMAND_DESCRIPTIONS: Record<string, CommandDescription> = {
${lines.join('\n')}
};
`);

console.log(JSON.stringify({
  commands: names.length,
  entries: Object.keys(result).length,
  missingZhCN,
  missingZhTW,
}, null, 2));

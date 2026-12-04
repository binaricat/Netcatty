/**
 * Regenerate the zh-TW autocomplete description overlay from the committed
 * zh-CN dictionary.
 *
 * Conversion is OpenCC s2twp: Simplified Chinese to Traditional Chinese
 * (Taiwan standard) with Taiwan phrases, for example 文件→檔案, 默认→預設,
 * 网络→網路. English dictionary keys are copied unchanged.
 *
 * OpenCC's TWPhrases entry for 進程 lists 程序 first, then 進程 and 行程.
 * opencc-js keeps that first candidate, so plain s2twp turns 进程 into 程序.
 * Command descriptions use the Taiwan IT term 行程 instead: 进程 is held out
 * of the converter and restored as 行程. 程序 in the source still follows
 * s2twp (程序→程式).
 *
 * opencc-js is a devDependency used only by this script. The renderer loads
 * the committed JSON and does not import opencc-js.
 *
 * Usage: node scripts/generate-autocomplete-descriptions-zh-TW.mjs
 */
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import OpenCC from "opencc-js";

const rootDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const sourcePath = path.join(
  rootDir,
  "components/terminal/autocomplete/descriptions.zh-CN.json",
);
const outputPath = path.join(
  rootDir,
  "components/terminal/autocomplete/descriptions.zh-TW.json",
);

function printfTokens(text) {
  return text.match(/%[-+ #0]*\d*(?:\.\d+)?[a-zA-Z]|%%/g) ?? [];
}

// Private-use mark so s2twp cannot rewrite 进程 before it becomes 行程.
const PROCESS_MARK = "\u{E000}";

// s2twp picks the wrong Taiwan term where the zh-CN phrase is ambiguous at a
// word boundary or where OpenCC only has a mainland form. Each entry is a
// literal post-conversion fix, applied after the 进程 placeholder is restored.
const TAIWAN_PHRASE_FIXES = [
  ["擴充套件正規表示式", "擴充正規表示式"],
  ["擴充套件 E3", "擴充 E3"],
  ["欄位連線", "欄位聯結"],
  ["二進位制資料", "二進位資料"],
  ["后綴", "字尾"],
  ["執行檔例項", "執行檔"],
  ["屏幕", "螢幕"],
  ["文本", "文字"],
  // Number bases and generic “extended” wording; Taiwan drops 制 and 套件.
  ["進位制", "進位"],
  ["擴充套件", "擴充"],
  // “instance” in the cloud-resource sense.
  ["例項", "執行個體"],
  // Side effects of the generic 擴充套件→擴充 rule.
  ["擴充頭", "擴充標頭"],
  ["ALPN TLS 擴充", "ALPN TLS 擴充功能"],
  ["NPN TLS 擴充", "NPN TLS 擴充功能"],
  ["數據", "資料"],
  // “extension” as a noun keeps 功能; the generic rule above only covers the
  // adjective “extended” (擴充屬性, 擴充正規表示式, 擴充標頭).
  ["Apple 的擴充", "Apple 的擴充功能"],
  ["（Apple 擴充）", "（Apple 擴充功能）"],
];

/**
 * OpenCC s2twp resolves a few ambiguous simplified characters to the wrong
 * Traditional form in command descriptions. Each pattern below is limited to
 * the sense these descriptions use; the committed-dictionary test asserts the
 * bad forms never reach descriptions.zh-TW.json.
 */
const POST_CONVERSION_CORRECTIONS = [
  // 隻 is a measure word (一隻鳥); these descriptions mean "only" (只).
  [/隻/g, "只"],
  // 髮 means hair; the source is 发送 (send).
  [/髮/g, "發"],
  // 錶 means a wristwatch; the source is 表现 (behave/appear).
  [/錶/g, "表"],
  // 复用 (reuse) is 復用; 複 stays for 複雜 and 複製.
  [/複用/g, "復用"],
  // "and/also" is 並為; 合併為 (merged into) keeps 併.
  [/(?<!合)併為/g, "並為"],
  // 后 is a queen; the source is 后 (after), which is 後 in Traditional.
  [/后/g, "後"],
  // Taiwan util-linux wording.
  [/塊裝置/g, "區塊裝置"],
  [/分割槽表/g, "分割表"],
];

function applyPostConversionCorrections(text) {
  let corrected = text;
  for (const [pattern, replacement] of POST_CONVERSION_CORRECTIONS) {
    corrected = corrected.replace(pattern, replacement);
  }
  return corrected;
}

// Taiwan IT vocabulary that OpenCC leaves in its mainland form. Each pair is
// a reviewed term substitution; context-specific words such as 連線/連接 and
// 專案/項目 are handled by descriptionOverrides instead.
const TAIWAN_TERM_FIXES = [
  ["軟體包管理器", "套件管理器"],
  ["軟體包", "套件"],
  ["許可權", "權限"],
  ["訪問", "存取"],
  ["獲取", "取得"],
  ["域名", "網域"],
  ["令牌", "權杖"],
  ["所有者", "擁有者"],
  ["重置", "重設"],
  ["質量", "品質"],
  ["快捷方式", "捷徑"],
  ["搜索", "搜尋"],
  ["打印", "列印"],
  ["網絡", "網路"],
  ["集群", "叢集"],
  ["字符串", "字串"],
  ["運行", "執行"],
  ["添加", "新增"],
  ["名稱空間", "命名空間"],
  ["映象", "映像"],
  ["簽章", "簽名"],
  ["計劃", "計畫"],
  ["全域性", "全域"],
  ["自定義", "自訂"],
  ["回撥", "回呼"],
  ["響應", "回應"],
  ["郵箱", "電子信箱"],
  ["賬", "帳"],
  ["噹", "當"],
  ["避擴音示", "避免提示"],
  ["避擴音", "避免"],
  ["名稱稱", "名稱"],
  ["運算元量", "操作數量"],
  ["選專案前", "選項目前"],
  ["係統", "系統"],
  ["銷燬", "銷毀"],
  ["國家/地區程式碼", "國家/地區代碼"],
  ["國家程式碼", "國家代碼"],
  ["字母程式碼", "字母代碼"],
  ["SKU 程式碼", "SKU 代碼"],
  ["提供程式", "提供者"],
  ["自動過載", "自動重新載入"],
  ["時過載", "時重新載入"],
  ["解除安裝裝置架構", "卸載裝置架構"],
  ["解除安裝工具鏈", "卸載工具鏈"],
  ["解除安裝目標", "卸載目標"],
  ["移動開發者", "行動開發者"],
  ["全棧", "全端"],
  ["構建", "建置"],
  ["建置併", "建置並"],
  ["提交併", "提交並"],
  ["建立併", "建立並"],
  ["併發送", "並發送"],
  ["併發布", "並發布"],
  ["併建立", "並建立"],
  ["併將", "並將"],
  ["併以", "並以"],
  ["併在", "並在"],
  ["併非", "並非"],
  ["併不", "並不"],
  ["併且", "並且"],
  ["當前", "目前"],
  ["檢查詢到", "檢查找到"],
  ["嚐試", "嘗試"],
  ["資原始檔名", "資源檔名"],
  ["資原始檔", "資源檔案"],
  ["復制", "複製"],
  ["鑰匙串", "鑰匙圈"],
  ["克隆模式", "複製模式"],
  ["配置檔案", "設定檔"],
  ["更改", "變更"],
  ["平臺", "平台"],
  ["列表", "清單"],
  ["標識", "識別"],
  ["執行個體化", "實例化"],
  ["識別符號", "識別碼"],
  ["套接字", "通訊端"],
  ["蜂窩網路", "行動網路"],
  ["丟棄", "捨棄"],
  ["證書", "憑證"],
  ["匹配", "符合"],
  ["配置文件", "設定檔"],
  ["配置", "設定"],
  ["常量", "常數"],
  ["兆位元組", "百萬位元組"],
  ["新新增", "新增"],
  ["顏色程式碼", "色碼"],
  ["合並", "合併"],
  ["提交資訊", "提交訊息"],
  // Taiwan terminology from the zh-TW description audit. These terms have one
  // sense throughout this dictionary. Ambiguous terms stay per-description
  // below: 倉庫 for registry vs. repository, 標誌 for CLI flag vs. mark, and
  // 地址 for network address vs. the established 管理地址 wording.
  ["憑據", "憑證"],
  ["反饋", "回饋"],
  ["日志", "日誌"],
  ["跟蹤", "追蹤"],
  ["身份", "身分"],
  ["計算機", "電腦"],
  ["存儲", "儲存"],
  ["只讀", "唯讀"],
  ["超時", "逾時"],
  ["提供商", "供應商"],
  ["渠道", "頻道"],
  ["轉儲", "傾印"],
  ["會話", "工作階段"],
  ["發送", "傳送"],
  ["前臺", "前景"],
  ["安全形色", "安全角色"],
  ["吉位元組", "十億位元組"],
  ["來原始檔", "來源檔案"],
  ["原始原始檔", "原始來源檔案"],
  ["錯誤程式碼", "錯誤碼"],
  ["籤發", "簽發"],
  ["萬用字元字元", "萬用字元"],
  ["覆活節", "復活節"],
  ["套件管理器", "套件管理員"],
  ["控制程式碼", "控制碼"],
  ["促銷程式碼", "促銷代碼"],
  ["發票專案", "發票項目"],
  ["手表", "手錶"],
  ["併合併", "並合併"],
  ["求值表示式", "求值運算式"],
  ["併發度", "並行度"],
  ["併發運算元", "並行操作數"],
  ["通過 HTTP", "透過 HTTP"],
  ["通過命令列", "透過命令列"],
  ["通過管線", "透過管線"],
  ["通過 --set", "透過 --set"],
  ["重定向", "重新導向"],
  ["資料包", "封包"],
  ["克隆", "複製"],
  ["重命名", "重新命名"],
  ["補丁", "修補"],
  ["流水線", "管線"],
  ["製表符", "定位字元"],
  ["連字元", "連字號"],
  ["下劃線", "底線"],
  ["子網", "子網路"],
  ["掩碼", "遮罩"],
  ["組播", "多播"],
  ["資源組", "資源群組"],
  ["主機名", "主機名稱"],
  ["審批", "核准"],
  ["分割槽", "分割區"],
  ["堆棧", "堆疊"],
  ["棧", "堆疊"],
  ["宏", "巨集"],
  ["註釋", "註解"],
  ["便攜", "可攜式"],
  ["拉取請求", "提取要求"],
  ["類别", "類別"],
  ["管道", "管線"],
  ["執行執行時", "執行環境"],
  ["地址", "位址"],
];

const TAIWAN_TERM_PATTERNS = [
  [/用戶名/g, "使用者名稱"],
  // 用戶端 (client) keeps its Taiwan spelling.
  [/用戶(?!端)/g, "使用者"],
  [/嚮(?=應用|程式|平台|平臺)/g, "向"],
  // 校驗和 (checksum) is already the Taiwan form; only the verb changes.
  [/校驗(?!和)/g, "驗證"],
  // 併 is the conjunction 並 everywhere except inside 合併 (merge).
  [/(?<!合)併成功/g, "並成功"],
  // 區塊儲存 is already correct; keep the negative lookbehind to avoid
  // doubling it when a reviewed override already spells the full term.
  [/(?<!區)塊儲存/g, "區塊儲存"],
  // Git/package repositories are 儲存庫, but image/package registries keep
  // their established 倉庫 wording.
  [/(?<!映像|套件|軟體|外掛)倉庫/g, "儲存庫"],
];

function applyTaiwanTerms(text) {
  let fixed = text;
  for (const [from, to] of TAIWAN_TERM_FIXES) fixed = fixed.replaceAll(from, to);
  for (const [pattern, replacement] of TAIWAN_TERM_PATTERNS) fixed = fixed.replace(pattern, replacement);
  return fixed;
}

function toTraditionalTaiwan(text, convert) {
  if (text.includes(PROCESS_MARK)) {
    throw new Error("description already contains the 进程 placeholder");
  }
  const marked = text.replaceAll("进程", PROCESS_MARK);
  const converted = convert(marked);
  if (converted.includes("进程") || (marked.includes(PROCESS_MARK) && !converted.includes(PROCESS_MARK))) {
    throw new Error("OpenCC dropped the 进程 placeholder");
  }
  let traditional = converted.replaceAll(PROCESS_MARK, "行程");
  for (const [from, to] of TAIWAN_PHRASE_FIXES) {
    traditional = traditional.replaceAll(from, to);
  }
  // Phrase fixes run first so 后綴→字尾 is not broken by the 后→後 rule.
  return applyTaiwanTerms(applyPostConversionCorrections(traditional));
}

const source = JSON.parse(fs.readFileSync(sourcePath, "utf8"));
if (!source || typeof source !== "object" || Array.isArray(source)) {
  throw new Error("zh-CN description dictionary must be a JSON object");
}

// Keep reviewed command wording scoped to its description keys.
const descriptionOverrides = new Map([
  ["Copy all source arguments into the target directory", "將所有來源引數複製到目標目錄"],
  ["Copy directories recursively (legacy option; prefer -R for portability)", "遞迴複製目錄及其內容（舊版相容選項，跨平台使用時建議使用 -R）"],
  ["Copy directories recursively; a trailing slash on the source copies only its contents", "遞迴複製目錄及其內容；來源目錄以 / 結尾時只複製目錄內容"],
  ["Copy files and directories", "複製檔案和目錄"],
  ["Copy only when the source is newer than the destination", "僅當來源檔案比目標新時才複製"],
  ["Copy source symbolic links without following them", "複製來源符號連結本身，無須跟隨連結"],
  ["Control how sparse source files are expanded", "控制稀疏來源檔案的展開方式"],
  ["Do not copy Extended Attributes (EAs) or resource forks", "不複製擴充屬性（EA）或資源分支"],
  ["Follow all symbolic links in the source", "跟隨來源檔案和目錄中的所有符號連結"],
  ["Follow only symbolic links given as source arguments", "僅跟隨以來源引數傳入的符號連結"],
  ["Finds files matching a given query", "尋找符合指定查詢的檔案"],
  ["If the destination cannot be opened, remove it and retry the copy", "若無法開啟目標檔案，則刪除該檔案並重試複製"],
  ["Make a backup of each existing destination file", "為每個已存在的目標檔案建立備份"],
  ["Move all source arguments into the target directory", "將所有來源引數移動到目標目錄"],
  ["Move only when the source is newer than the destination", "僅當來源檔案比目標新時才移動"],
  ["Preserve file attributes such as permissions, ownership, and timestamps", "保留權限、所有者和所屬組、時間戳等檔案屬性"],
  ["Preserve permissions, ownership, and timestamps", "保留權限、所有者和所屬組及時間戳"],
  ["Prompt before overwriting an existing file", "覆蓋已有檔案前提示確認"],
  ["Search for files in a directory hierarchy", "在目錄階層中搜尋檔案"],
  ["Concatenate and print files", "串接並列印檔案"],
  ["Create bitmap entries without writing component files", "建立 .bitmap 項目而不寫入元件檔案"],
  ["First file in the join operation", "聯結操作的第一個檔案"],
  ["Join on the field'th field of both file1 and file2", "同時按 file1 和 file2 的第 field 個欄位聯結"],
  ["Join on the field'th field of file1", "按 file1 的第 field 個欄位聯結"],
  ["Join on the field'th field of file2", "按 file2 的第 field 個欄位聯結"],
  ["Resource in the white list that the rule applies to, repeat this flag for multiple items", "規則所適用的白名單資源，多個項目請重複此選項"],
  ["Retrieve a list of all the items on an invoice", "檢索發票上所有項目的清單"],
  ["Second file in the join operation", "聯結操作的第二個檔案"],
  ["Show list of available programmers", "顯示可用的燒錄器清單"],
  ["Src-pane will be joined to left of or above dst-pane", "源窗格將聯結到目標窗格的左側或上方"],
  ["The automatic limit for rows in a join when using --safe-updates", "使用 --safe-updates 時聯結操作中資料列的自動限制"],
  ["The max number of parallel operations (default: 5)", "最大並行操作數（預設：5）"],
  ["The cron expression to be set", "要設定的 cron 運算式"],
  ["Generate a JSON file of documentation", "產生說明文件的 JSON 檔案"],
  ["Enable/disable accurate seeking with -ss", "啟用/停用使用 -ss 精確定位"],
  ["Background Color for item", "項目的背景顏色"],
  ["Unregister all submodules in the working tree", "取消註冊工作區中的所有子模組"],
  ["Output documentation for plugin and tool", "輸出外掛和工具的說明文件"],
  ["Make `git gc --auto` return immediately and run in background if the system supports it. Default is true", "若系統支援，使 `git gc --auto` 立即返回並在背景執行。預設為 true"],
  ["Avoid running the watch process that compiles components in the background", "避免在背景執行編譯元件的監視行程"],
  ["Do not send policy checks metadata to the backend", "不向後端傳送策略檢查後設資料"],
  ["Find files modified the given number of days ago", "尋找在指定天數前修改的檔案"],
  ["Find files modified the given number of minutes ago", "尋找在指定分鐘數前修改的檔案"],
  ["Remove trailing slashes from source arguments", "去除來源引數末尾的斜線"],
  // Sense-specific fixes: a dictionary-wide replacement would blur items vs.
  // projects, concatenation vs. connection, code vs. program code, registry
  // vs. repository, and CLI flag vs. mark.
  ["A set of tools and services to help front-end web and mobile developers build scalable full stack applications", "一套協助前端 Web 與行動開發人員建置可擴充全端應用的工具和服務"],
  ["Add a native platform project to your app", "向應用程式新增原生平台專案"],
  ["The schedule on which to run this job.  Accepts cron expressions of the format (M H DoM M DoW) and schedule definition strings.  For example: \"0 * * * *\", \"@daily\", \"@weekly\", \"@every 1h30m\". AWS Schedule Expressions of the form \"rate(10 minutes)\" or \"cron(0 12 L * ? 2021)\" are also accepted", "執行此作業的排程。接受格式為 (M H DoM M DoW) 的 cron 運算式和排程定義字串。例如：\"0 * * * *\"、\"@daily\"、\"@weekly\"、\"@every 1h30m\"。也接受 \"rate(10 minutes)\" 或 \"cron(0 12 L * ? 2021)\" 形式的 AWS 排程運算式"],
  ["Start a tunnel to connect your local code with the app running in the development environment", "啟動隧道，將本機程式碼與開發環境中執行的應用程式連線"],
  ["Configure provider credentials", "設定提供者的憑證"],
  ["Build site with link paths prefixed (set pathPrefix in your config)", "建置網站並為連結路徑加字首（在設定中設定 pathPrefix）"],
  ["Log out of your Atlassian account", "登出你的 Atlassian 帳戶"],
  ["Sign out from all the current sessions", "登出所有目前的工作階段"],
  ["Emit COUNT random bytes of the given quality level", "生成指定品質等級的 COUNT 個隨機位元組"],
  ["Post a string directly to the maintainers' Slack so they can drown in praise, factor in your feedback, laugh at your jokes, cry at your insults, or fall victim to Slack injection attacks", "將字串直接張貼到維護者的 Slack，讓他們淹沒在讚美中、考慮你的回饋、嘲笑你的笑話、為你的辱罵哭泣，或成為 Slack 注入攻擊的受害者"],
  ["Link the site with a trusted TLS certificate", "使用受信任的 TLS 憑證連結網站"],
  ["X.509 extension name", "X.509 擴充名稱"],
  ["Unregister an alias", "取消註冊別名"],
  ["Unloads the specified service name", "卸載指定的服務名稱"],
  ["Mirror the image about a horizontal or vertical axis or both", "沿水平軸、垂直軸或兩者翻轉（鏡射）影像"],
  ["Country code of the image mirror to be used", "要使用的鏡像網站的國家/地區代碼"],
  ["Detach a volume", "卸離卷"],
  ["This flag will hide the error code [<code>] from error messages", "此旗標將從錯誤訊息中隱藏錯誤碼 [<code>]"],
  ["Unmount a directory from an instance", "從執行個體取消掛載目錄"],
  ["Flush the buffer after each query", "每次查詢後清除緩衝區"],
  ["This flag mode enables all optional error checking flags", "此旗標模式啟用所有可選的錯誤檢查旗標"],
  ["Set the user's name", "設定使用者的名稱"],
  ["Unregister Microsoft Entra ID application from your tenant", "從租戶中取消註冊 Microsoft Entra ID 應用程式"],
  ["Sign out of the Mac App Store", "登出 Mac App Store"],
  ["Display items in printer queue on system", "顯示系統中印表機佇列的項目"],
  ["Remove all items from dock", "從 Dock 中移除所有項目"],
  ["Concatenates any files and sends them to stdout", "串接任意檔案並傳送到標準輸出"],
  ["Reload processes (for apps using HTTP/HTTPS)", "重新載入行程（適用於使用 HTTP/HTTPS 的應用程式）"],
  ["API HTTPS server address (auto TLS via Let's Encrypt). The incoming --http address traffic also will be redirected to this address", "API HTTPS 伺服器位址（透過 Let's Encrypt 自動 TLS）。傳入的 --http 位址流量也會重新導向到此位址"],
  ["Deselect item (via node id prefix) during collection (multi-allowed)", "在收集期間取消選擇項目（透過節點 ID 字首）（可多次使用）"],
  ["Set the cellular operator/carrier name. Use '' for the empty string", "設定行動電信業者名稱。使用 '' 表示空字串"],
  ["List items modified in the specified last number of days (starting at 00:00:00 of first day to now; 0 for today)", "列出在指定最近天數內修改的項目（從第一天 00:00:00 到現在；0 表示今天）"],
  ["Only show provided columns (comma-separated)", "僅顯示提供的欄（逗號分隔）"],
  ["Set the size of the scrollback history buffer", "設定回捲歷史緩衝區的大小"],
  ["Preload access token from CLI config into 'part:@sanity/base/client' part", "將 CLI 設定中的存取權杖預載入到 'part:@sanity/base/client' 元件"],
  ["Concatenate and print files in reverse", "反向串接並列印檔案"],
  ["Default: read/write. If resolver is overridden: read-only", "預設：讀/寫。如果覆寫了解析器：唯讀"],
  ["Exit with specified code if the run is interrupted by an update to the target environment", "如果執行被目標環境的更新中斷，則以指定結束代碼退出"],
  ["Create a new SQLMesh repository", "建立新的 SQLMesh 儲存庫"],
  ["Limit the concurrency of task execution (use `1` for serial)", "限制任務執行的並行度（使用 `1` 表示依序執行）"],
  ["Whether to lookup the caller's name from the CNAM database and post it to your app. Can be: `true` or `false` and defaults to `false`", "是否從 CNAM 資料庫查詢來電者姓名並發布到您的應用程式。可為：`true` 或 `false`，預設為 `false`"],
  ["List items in the trash", "列出廢紙簍中的項目"],
  ["Use the American Registry for Internet Numbers (ARIN) database", "使用美國網際網路號碼註冊管理機構（ARIN）資料庫"],
  ["Use the Latin American and Caribbean IP address Regional Registry (LACNIC) database", "使用拉丁美洲和加勒比 IP 位址區域註冊管理機構（LACNIC）資料庫"],
  ["Detaches a block storage from an instance", "從執行個體卸離區塊儲存"],
  ["Retrieves a list of active block storage", "取得使用中的區塊儲存清單"],
  ["Skip prompts and use default preset", "跳過提示並使用預設的預設集"],
  ["Deregister an existing plugin in the catalog. If the plugin does not exist, no action is taken (the command is idempotent). The argument of type takes 'auth', 'database', or 'secret'", "從目錄中取消註冊現有外掛。若外掛不存在，則不執行任何操作（該命令是冪等的）。type 引數接受 'auth'、'database' 或 'secret'"],
  ["URL to redirect the user back to your app from the recovery email. Only URLs from hostnames in your project platform list are allowed. This requirement helps to prevent an [open redirect](https://cheatsheetseries.owasp.org/cheatsheets/Unvalidated_Redirects_and_Forwards_Cheat_Sheet.html) attack against your project API", "用於從恢復郵件將使用者重新導向回你的應用程式的 URL。僅允許來自專案平台清單中主機名的 URL。此要求有助於防止針對專案 API 的 [開放重新導向](https://cheatsheetseries.owasp.org/cheatsheets/Unvalidated_Redirects_and_Forwards_Cheat_Sheet.html) 攻擊"],
  ["Two-factor authentication code", "雙因素驗證碼"],
  ["The internal name of the block", "區塊的內部名稱"],
  ["Log the items changed. If <file> is not supplied or is “-“, will output to STDOUT. Warning: causes a significant slow down, similar or worse to enabling –precise or –regex", "記錄變更的項目。如果未提供 <file> 或為 “-“，則輸出到 STDOUT。警告：會導致顯著變慢，程度與啟用 –precise 或 –regex 類似或更嚴重"],
  ["Replace instances of the first string with this new string", "用此新字串替換第一個字串的所有出現位置"],
]);

const missingOverrideKeys = [...descriptionOverrides.keys()].filter((key) => !(key in source));
if (missingOverrideKeys.length > 0) {
  throw new Error(`Override keys missing from the zh-CN dictionary: ${missingOverrideKeys.join(", ")}`);
}

const convert = OpenCC.Converter({ from: "cn", to: "twp" });
const converted = {};

for (const [key, value] of Object.entries(source)) {
  if (typeof value !== "string") {
    throw new Error(`Expected a string value for ${JSON.stringify(key)}`);
  }
  const override = descriptionOverrides.get(key);
  const traditional = override ? applyTaiwanTerms(override) : toTraditionalTaiwan(value, convert);
  const sourceTokens = printfTokens(value);
  const convertedTokens = printfTokens(traditional);
  if (sourceTokens.join(" ") !== convertedTokens.join(" ")) {
    throw new Error(
      `Printf placeholders changed for ${JSON.stringify(key)}: ${sourceTokens.join(" ")} -> ${convertedTokens.join(" ")}`,
    );
  }
  converted[key] = traditional;
}

fs.writeFileSync(outputPath, `${JSON.stringify(converted, null, 2)}\n`);
console.log(
  `Wrote ${Object.keys(converted).length} zh-TW descriptions to ${path.relative(rootDir, outputPath)}`,
);

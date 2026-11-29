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
];

const TAIWAN_TERM_PATTERNS = [
  [/用戶名/g, "使用者名稱"],
  // 用戶端 (client) keeps its Taiwan spelling.
  [/用戶(?!端)/g, "使用者"],
  [/嚮(?=應用|程式|平台|平臺)/g, "向"],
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
  ["Find files modified the given number of days ago", "尋找在指定天數前修改的檔案"],
  ["Find files modified the given number of minutes ago", "尋找在指定分鐘數前修改的檔案"],
  ["Remove trailing slashes from source arguments", "去除來源引數末尾的斜線"],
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

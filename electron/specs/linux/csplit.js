// Generated from linux-command reference docs; Linux-only.
export default {
  name: "csplit",
  description: "Split a large file into smaller fragment files",
  options: [
    { name: ["-b","--suffix-format"], description: "Set the output suffix format; default names are xx00, xx01, etc.", args: { name: "输出格式" } },
    { name: ["-f","--prefix"], description: "Set the output file name prefix; the default is xx, so \"hello\" yields hello00, hello01, etc.", args: { name: "输出字首字符串" } },
    { name: ["-k","--keep-files"], description: "Keep output files even if an error or interrupt occurs" },
    { name: ["-n","--digits"], description: "Set the number of digits in output file names; 3 gives xx000, xx001, etc.", args: { name: "输出文件名位数" } },
    { name: ["-q","-s","--quiet","--silent"], description: "Do not show the execution process" },
    { name: ["-z","--elide-empty-files"], description: "Remove empty files of length 0 bytes" },
  ],
};

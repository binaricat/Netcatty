# Pull Request

## 首版范围

在 macOS 和 Linux 本地直接 shell 的 Compose Bar 中，查询当前 GitHub 分支关联的开放 PR。Chip 显示编号和开放／草稿状态，点击后在浏览器打开。查询中、无开放 PR、离线、限流和查询失败各有独立状态。工作树之外、分离的 HEAD、未产生首个提交的分支和不支持的 remote 会隐藏 Chip。

已通过 macOS 本地直接 shell 和 Ubuntu 26.04 ARM64 虚拟机本地 Bash 的桌面端人工验收。验收使用公开 GitHub 仓库，覆盖 fork PR 查询与打开、切换分支、跨仓库同名分支和离开工作树。

## 匹配规则

- 复用 Git Branch 的已确认目录、工作树和当前分支。优先使用 Git 识别到的推送目标及对应的远程分支名，其次使用跟踪分支，最后用 `origin` 或唯一的 remote 配合本地分支名。一个 remote 有多个推送 URL 或当前分支映射到多个目标分支时，按推送 URL 的配置顺序查询各公开 GitHub 仓库，在每个仓库内先查 Git 报告的目标分支，再查其余目标分支，显示首个匹配。`matching` 推送会查询同名分支，即使本地没有抓取该分支的引用，并在推送目标均未匹配时继续查询跟踪分支。
- 公开 fork 优先查直接上游，然后查原始仓库和 fork 本身。核对 PR 的来源仓库与区分大小写的分支名。第一个有匹配的目标仓库内，如有多个开放 PR，显示编号最大的一个。
- GitHub API 使用匿名 HTTPS 查询。只发送用于查询的仓库标识和分支名，先确认来源仓库公开，再查询分支。更新由终端上下文变化、恢复可见、网络状态变化和可见时的定时检查触发。同一来源仓库与分支的结果缓存 5 分钟。

## 后续扩展

私有仓库、GitHub Enterprise、GitLab、SSH 会话身份和写入操作按各自的能力边界评估。

[Chip 兼容矩阵](../README.md#chip-兼容矩阵) · [PR 开发顺序](../pr-roadmap.md) · [Warp Prompt](https://docs.warp.dev/terminal/appearance/prompt/)

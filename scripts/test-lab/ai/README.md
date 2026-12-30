# Catty 本地回环

仓库根目录运行 `python3 -I scripts/test-lab/ai/smoke.py`。只需 Python 3.9+ 标准库，无需 Cargo、桌面、供应商配置或密钥。自测在临时目录启动已有的 `../catty-tool-mock-llm.py`，仅监听 127.0.0.1，系统分配端口。依次验证两次 SSE 工具调用、合成结果回填、跨步参数引用、结束帧和日志顺序。成功或断言失败都会终止子进程、等待退出并清理临时目录。它不执行实际工具，也不证明应用审批通过。

手工调试可在仓库根目录运行以下命令，另一个终端使用输出端口向 `/v1/chat/completions` POST `{"messages":[{"role":"user","content":"fixture"}]}`。按 Ctrl+C 清理。每个计划单独启动一次，日志含原始工具结果，只用合成数据。

```sh
(
  set -eu
  d=$(mktemp -d)
  trap 'rm -rf "$d"' EXIT
  printf '%s\n' '{"steps":[],"final":"fixture complete"}' > "$d/plan.json"
  python3 -I scripts/test-lab/catty-tool-mock-llm.py 0 "$d/plan.json" /dev/stdout
)
```

应用测试使用 Rust 用例内建的独立回环模型，不要另启 Python 服务。已有 `ui-tests` 测试程序时，在隔离 HOME、禁钥匙串且仅允许本机回环的环境运行：

```sh
"$TEST_BIN" --test-threads=1 archived_activity chat_mirror_debounces chat_recent_empty chats_and_rebind compact_preserves ai_tool_history first_turn_titles host_mentions slash_picker_uses
```

这组覆盖归档活动、写回与重开、重绑定、压缩取消与摘要复用、工具历史、标题及输入辅助。不覆盖真实供应商、外部 SDK、插件进程、MCP 或实窗。

## 可选 Ollama Cloud 两轮验收（默认关闭）

先运行 `python3 -B scripts/test-lab/ai/test_ollama.py`。自测不读密钥、不联网，覆盖合成白名单、拒绝工具、跳转和限额。无参数运行 `ollama.py` 直接退出。

仅在获准使用云端的隔离测试机上运行 `python3 -I scripts/test-lab/ai/ollama.py --live`。转发进程从 `~/.config/netcatty-test/ollama-keys.txt` 读取首个独立行的点分密钥，目录 700、文件 600。客户端另用空 HOME、空资料库、禁钥匙串、仅本机回环，禁止挂载终端、真实工具或其他服务。不要复制凭据到客户端。Linux 使用独占 Xvfb 和同一隔离回环，无法隔离时停用。不要启用请求调试、录制配置或记录请求头。

新建 OpenAI-compatible 配置，地址用启动时输出的回环地址，密钥填占位值 `fixture`，模型 `gpt-oss:20b`，关闭自动标题，使用 Observer。在同一个新 Catty 聊天中依次输入：

1. `Remember the code MAPLE-473. Reply exactly: I have stored the code for the next turn.`
2. 首答严格等于 `I have stored the code for the next turn.` 才发送 `What was the code? Reply only with the code.`，核对流式正文和最终 `MAPLE-473`。

仅按固定历史重建请求，不转发系统上下文、工具或客户端请求头。每次启动最多向 `https://ollama.com/v1/chat/completions` 发两次请求，不跟随重定向，不重试。发生异常、限额或内容不符时立即停止，不切换密钥。仅记录轮次、帧数和匹配结果。两轮后退出，空闲最多五分钟，也可 Ctrl+C，随后删除合成客户端目录。这是受控转发，不是原生直配或工具验收。

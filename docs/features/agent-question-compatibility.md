# Runtime user questions

Use a runtime's native question callback when one is available. Keep its
protocol mapping in the driver; share the application form and its lifecycle.
An answer provides context, not permission. It does not change Auto, Confirm,
or Observer. Never turn a question into tool approval or collect credentials
through the question card.

## Integration points

For an in-app SDK turn, the registry can pass `requestUserForm(form, signal)`
into a driver. The form uses the existing SDK elicitation create/complete events
and the existing renderer form. The broker generates the response ID and
accepts a single answer from the originating renderer. It clears the form on
cancel, timeout, or turn teardown; delegated turns do not receive this hook.
Timeout and cancellation do not fabricate an answer. The existing SDK answer
privacy handling applies to renderer replies.

Grok ACP uses this hook for `_x.ai/ask_user_question`. The adapter checks the
ACP session, presents bounded text or offered choices, and maps answers back
to Grok's native `accepted` or `cancelled` response. Observer can answer a question
without obtaining write permission. Grok's rich previews and special Plan
interview actions are out of scope for this adapter.

## Compatibility snapshot

| Runtime | Native path and Netcatty status |
| --- | --- |
| Grok ACP | Native question request wired through the shared SDK form. Streaming-JSON is not changed. |
| Codex App Server | Already wired in Netcatty: `item/tool/requestUserInput` is separately routed, answered and tested. A future renderer consolidation can reuse the form without changing the Codex protocol. |
| Codex SDK | Do not assume App Server support applies to the SDK path. No equivalent reverse request is wired here. |
| Claude Agent SDK | Native `AskUserQuestion` input and SDK tool callbacks exist. Netcatty currently disallows this tool in the Claude UI driver; a separate adapter must own its answer path before removing the block. |
| CodeBuddy | Existing SDK MCP elicitation is already wired to this form. That does not enable its separate native `AskUserQuestion` tool. |
| GitHub Copilot SDK | SDK offers `onUserInputRequest` for `ask_user`; the current driver does not register it. A separate adapter is needed. |
| Cursor CLI, OpenCode, MiMo | This change does not wire or verify a native question path. Inspect the specific runtime before advertising support. |

No public MCP capability or configuration is added. A future optional
MCP question tool should require an identified, live chat and opt-in, expose
only bounded non-secret inputs, and apply rate/cancellation limits. A Skill can
guide when to ask, but does not grant permissions or implement a reply channel.

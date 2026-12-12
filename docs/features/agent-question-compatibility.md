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
| Codex App Server | Native `item/tool/requestUserInput` is already routed. The per-agent opt-in enables `features.default_mode_request_user_input` for its conversation threads without changing sandbox or approval rules. Codex SDK is unchanged. |
| Codex SDK | Do not assume App Server support applies to the SDK path. No equivalent reverse request is wired here. |
| Claude Agent SDK | Native `AskUserQuestion` input and SDK tool callbacks exist. Netcatty currently disallows this tool in the Claude UI driver; a separate adapter must own its answer path before removing the block. |
| CodeBuddy | Existing MCP elicitation is unchanged. The separate per-agent opt-in exposes only native `AskUserQuestion`; the driver uses its typed answer callback before tool approval logic, including in Auto and Observer. |
| GitHub Copilot SDK | SDK offers `onUserInputRequest` for `ask_user`; the current driver does not register it. Local CLI 1.0.117 reported protocol 4 while both the pinned SDK 1.0.0 and the separately tested 1.0.34 supported protocol 3. Fix transport compatibility before enabling a question adapter. |
| OpenCode 1.x | Optional native questions use the local sidecar's `question.asked` and reply/reject APIs. The driver probes the API before sending a prompt, routes only the current session, and does not change edit, shell, or network policies. Verified with CLI 1.19.6. |
| OpenCode 2.x | Not enabled by this change. It has a separate transport adapter and needs separate validation. |
| Cursor CLI, MiMo | This change does not wire or verify a native question path. Inspect the specific runtime before advertising support. |

The new per-agent settings default off. They affect optional native questions, not
plan approvals or tool grants. No public MCP capability is added. A future optional
MCP question tool should require an identified, live chat and opt-in, expose
only bounded non-secret inputs, and apply rate/cancellation limits. A Skill can
guide when to ask, but does not grant permissions or implement a reply channel.

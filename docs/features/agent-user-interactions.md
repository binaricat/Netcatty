# In-app agent interactions

Some agent runtimes need a decision from the user before they can continue.
For example, Grok submits its implementation plan for review through its
`_x.ai/exit_plan_mode` ACP request. Approving the plan is not the same as
granting another tool permission.

## First integration: Grok plan review

- The Grok ACP adapter validates the runtime session and maps the specific
  reverse request to a chat-scoped `plan-review` interaction. The existing
  main-process approval bridge and renderer approval store handle delivery,
  response correlation, and cancellation.
- **Approve and implement** grants only this plan review. **Keep planning**
  declines the review without granting permission to implement. There is no
  persistent or session-wide grant. A running turn can be stopped normally;
  a timeout or missing review channel never approves the plan.
- Generic tool auto-approval does not answer this request. Observer and
  delegated turns cannot approve implementation through this path.
- Unsupported reverse requests return an explicit method-not-found error.
  The adapter never guesses an answer or converts a different request into a
  successful permission grant.

The bridge and interaction discriminator are internal extension points, not
public MCP or plugin APIs. A new runtime should map only requests it
recognizes, preserve the runtime's decision semantics, and use the existing
chat/turn lifecycle rather than opening a second approval channel.

Today the Grok driver calls
`requestApprovalFromRenderer(label, { plan }, chatSessionId, context)`
with `interactionKind: "plan-review"`, `requireFreshApproval: true`, and the
turn's abort signal in `context`. A literal `true` maps to Grok's
`approved` outcome; a negative or unavailable decision maps to `cancelled`
while the turn is still live. A terminated turn cannot receive a late approval.
This boolean interface is suitable for a decision, not for answers with values.

## Follow-up design (not implemented)

Add a second concrete runtime integration first, such as a structured user
question with typed choices. Share the request envelope and lifecycle across
runtimes, but keep separate response types for questions, plan reviews, tool
approvals, and authentication. Approval IDs should be host-owned, bound to
the originating agent session and turn, and settled once. A reply from a
stale turn or a different chat must not be accepted.

Keep interaction policy separate from action permission:

- **Auto:** keep approving eligible tool actions as before; still ask the user
  when an explicitly supported runtime request requires a human decision.
- **Confirm:** keep normal action approvals and also present required runtime
  interactions. A plan approval does not replace any required action approval.
- **Observer:** allow informational questions if enabled, but do not approve
  implementation or grant write permissions.

If an unattended run cannot obtain a required answer, report that it could
not continue. Do not silently approve or try to override a runtime restriction.
A per-agent preference for optional questions can be considered separately from
required runtime interactions.

An MCP capability could later let supported agents without a native interaction
protocol ask a structured, chat-scoped question, subject to capability
advertising, session validation, and rate limits. Start with a bounded
question, not a generic authorization endpoint. A Skill can tell an agent when
to invoke the capability, but cannot implement the UI, suspend execution, or
grant permissions on its own.

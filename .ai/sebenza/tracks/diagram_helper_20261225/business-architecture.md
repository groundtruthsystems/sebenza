# Business Architecture — Diagram chat helper

[Back to the design](./design.md)

## Narrative

The feature adds assisted diagram authoring. The operator can ask about any permitted shared diagram,
request changes or new diagrams, and reuse shared components, instead of doing it all by hand. The
helper (a read-only agent) only proposes. The daemon (the Sebenza server) works out what would change,
and the operator decides.

The operator is the only decision-maker and the main beneficiary: faster edits without losing control
of content, or of what reaches the agent's provider (the agent CLI and the service that receives its
data). A CLI user can send messages and read the conversation.

Editing gains two separate gates: **disclosure** (what may be sent) and **approval** (what may be
saved). The operator now has to:

- pick the diagrams to change and attach the components they want used;
- decide whether to allow withheld (sensitive-looking) items;
- preview proposals and tick each change or removal;
- save or discard unsaved editor changes before applying.

Out of scope: item and solution notes, linked BPMN components, library changes and deleting diagrams
from chat.

## Business Rules

| Subject | Rule |
|---|---|
| Who decides | Only the operator allows disclosure, approves, applies or ignores. The helper authorises nothing. |
| Additions | Listed, and covered by Apply. |
| Changes and removals | Each existing part is approved separately, unticked by default, with no "approve all". One picked diagram may be pre-allowed for changes, never for removals. |
| Extra confirmation | A diagram the operator did not ask to change; a component they did not attach; sensitive-looking text being saved. |
| Never automatic | Saving, removing, disclosing a flagged item, or altering sensitive text in a diagram or proposal. In the helper's chat messages, credentials are removed and patient data hides the message. |
| Patient data | Must not be put in messages or diagrams. The operator is responsible for the provider's agreement and retention terms. |
| Application | A proposal is applied whole or not at all; a diagram changed since it was read is refused. |
| Disclosure | A permission covers one item, revision, provider and conversation. It ends on a new revision, provider change, Clear or revocation. Data already sent cannot be recalled. |
| Conversation | One for the Diagrams page. Clear removes messages, proposals and permissions. |
| Expiry | After 7 days a proposal still awaiting a decision loses its body and shows as stale, with the reason. Messages past the newest 200 are deleted with their proposals. |
| Where consent is given | In the web page only, where the preview is. The CLI sends and reads messages, and says so when consent is needed. |

## Diagram

```mermaid
flowchart LR
  subgraph understand["Understand"]
    ask["Answer questions about diagrams"]
  end
  subgraph author["Author"]
    change["Change a diagram"]
    create["Create a diagram"]
    reuse["Reuse a shared component"]
  end
  subgraph control["Operator control"]
    disclose{{"Gate 1: what the provider may see"}}
    approve{{"Gate 2: what may be saved"}}
  end
  operator([Operator]) --> disclose
  disclose --> ask
  disclose --> change
  disclose --> create
  reuse --> change
  reuse --> create
  change --> approve
  create --> approve
  operator --> approve
  approve --> diagrams[("Shared diagrams")]
```

## Decisions

- The helper proposes and the operator decides: the operator stays accountable for diagram content.
- Approval is per changed or removed part, so a plausible rewrite cannot silently drop steps, properties or links.
- Disclosure and save approval are separate: agreeing to keep text is not agreeing to send it out.
- One conversation per page, independent of inbox items, because a request can span several diagrams.
- Manual editing and the existing save rules stay as they are.

## Risks

- **R-17** Approval fatigue: a broad rewrite needs many ticks and may be approved unread; clear part descriptions counter this.
- **R-18** Withheld diagrams can make an answer incomplete, so the panel lists what the helper did not see.
- **R-19** The sensitive-text scan can miss content, and what it misses is sent to the provider.
- **R-20** An agent CLI that cannot be confined to the copies cannot be used, which today leaves only `claude`.
- **R-21** "Only the operator approves" holds for the API, which refuses worktree agents. An agent running as the operator's own user can still edit files or forge a session (T-024).

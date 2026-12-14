> ## AI Agent Context
> - Full documentation index: https://aistudio.google.com/llms.txt
> - Gemini Docs MCP server (consistent live info): https://gemini-api-docs-mcp.dev
> - Coding agent skills & setup guide: https://aistudio.google.com/docs/coding-agents.md
> - Step-by-step agent setup instructions: https://aistudio.google.com/docs/agent-setup-prompt.md

# Gemini deprecations

This page lists the known deprecation schedules for [stable
(GA)](/docs/models#stable) and [preview](/docs/models#preview) models and for
managed agents in the Gemini API. A "**deprecation**" is the announcement that
we no longer provide support for a model, and that it will be "**shut down**" in
the near future. Once a model is "**shutdown**", it is completely turned off, and
the endpoint is no longer available.

Deprecation announcements are made on the [Release notes](/docs/changelog) page,
and the announced earliest shutdown dates are tracked on this page. To pick an upgrade target for your workload, see [Choosing a model](/docs/choosing-a-model#upgrade-paths).
Already-shutdown models and agents are listed under the **Deprecated models**
and **Deprecated agents** sections.

{% callout type="note" %}
  Note: The **shutdown dates listed in the table indicate the *earliest possible
  dates* on which a model might be retired**. We will communicate the exact
  shutdown date to users with advance notice to ensure a smooth transition to a
  replacement model.

{% /callout %}

## Gemini 4 models  {% id="gemini-4-models" %}

{% callout type="caution" %}
  `gemini-4-argon` is deprecated. Effective December 15, 2026, it will no longer
  be available to select in Google AI Studio. API requests to `gemini-4-argon`
  will automatically route to [`gemini-4-carbon`](/docs/models/gemini-4-carbon) at
  [Gemini 4 Carbon rates](/docs/pricing#gemini-4-carbon). Update your model string
  to `gemini-4-carbon`, or use [`gemini-4-neon`](/docs/models/gemini-4-neon) for
  faster responses. Review the
  [Gemini 4 Carbon migration guide](/docs/whats-new-gemini-4-carbon#migrate-from-gemini-4-argon)
  or the
  [Gemini 4 Neon migration guide](/docs/whats-new-gemini-4-neon#migrate-from-gemini-4)
  before December 15, 2026.

{% /callout %}

{% table %}
  * Model
  * Release date
  * Shutdown date
  * Recommended replacement

  ---

  * `gemini-4-live`
  * December 2, 2026
  * No shutdown date announced
  * 

  ---

  * `gemini-4-live-translate`
  * December 2, 2026
  * No shutdown date announced
  * 

  ---

  * `gemini-4-neon`
  * November 18, 2026
  * No shutdown date announced
  * 

  ---

  * `gemini-4-hydrogen`
  * November 12, 2026
  * No shutdown date announced
  * 

  ---

  * `gemini-4-carbon`
  * November 10, 2026
  * No shutdown date announced
  * 

  ---

  * `gemini-4-argon`
  * October 13, 2026
  * December 15, 2026
  * `gemini-4-carbon` (`gemini-4-argon` is deprecated. Effective December 15, 2026, API requests will automatically route to `gemini-4-carbon`. Consider `gemini-4-neon` for faster responses.)
{% /table %}
### Deprecated models  {% id="gemini-3-deprecated-models" %}

{% table %}
  * Model
  * Release date
  * Shutdown date
  * Recommended replacement

  ---

  * `gemini-3-pro-preview`
  * November 18, 2025
  * March 9, 2026
  * `gemini-3.1-pro-preview`

  ---

  * `gemini-3.1-flash-lite-preview`
  * March 3, 2026
  * May 25, 2026
  * `gemini-3.1-flash-lite`
{% /table %}


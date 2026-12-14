> ## AI Agent Context
> - Full documentation index: https://aistudio.google.com/llms.txt
> - Gemini Docs MCP server (consistent live info): https://gemini-api-docs-mcp.dev
> - Coding agent skills & setup guide: https://aistudio.google.com/docs/coding-agents.md
> - Step-by-step agent setup instructions: https://aistudio.google.com/docs/agent-setup-prompt.md

# Release notes

This page documents updates to the Gemini API.

## December 11, 2026  {% id="12-11-2026" %}

*   **Upcoming Gemini 4 prompt caching updates and pricing changes (effective
    January 12, 2027)**: Starting January 12, 2027, cache writes on all Gemini
    4 models cost 1.25x your service tier's base input rate. In exchange,
    prompt caching becomes more predictable with a default minimum 5-minute TTL
    for the 95% read discount (0.05x). See
    [Upcoming Gemini 4 caching and pricing changes](/docs/caching#gemini-4-caching-pricing-changes)
    for details and how to opt out ahead of time.

## December 10, 2026  {% id="12-10-2026" %}

*   **Gemini Transcribe 1 (`gemini-transcribe-1`)**: Released
    [Gemini Transcribe 1](/docs/models/gemini-transcribe-1) on the
    [Interactions API](/docs/transcribe) and
    [`generateContent`](/docs/transcribe?generate-content=true) API as a drop-in
    upgrade from `gemini-3.5-transcribe`. Supports up to 8 hours of audio and
    word-level timestamps, 8-speaker diarization (up to 15 minutes), 1,000-term
    custom vocabulary, up to 93 languages, and Smart transcription with voice
    editing (`source_text`). Paid-tier pricing is 37% lower than
    `gemini-3.5-transcribe` ($1.25 audio input / $7.50 text output per 1M
    tokens, ~$0.0032/min). See the [Audio transcription guide](/docs/transcribe),
    [Pricing](/docs/pricing#gemini-transcribe-1), and
    [rate limits](/docs/rate-limits#gemini-transcribe-1).

*   **Gemini Transcribe Live 1 (`gemini-transcribe-live-1`)**: Released
    [Gemini Transcribe Live 1](/docs/models/gemini-transcribe-live-1) on the
    [Gemini Live API](/docs/live-api/live-transcribe) as a drop-in upgrade from
    `gemini-3.5-transcribe-live`. Delivers lower turn-taking latency, improved
    8 kHz (`audio/pcm;rate=8000`) and 16 kHz (`audio/pcm;rate=16000`) telephony
    and noisy-environment accuracy, 1,000-term custom vocabulary, 88 languages,
    and Smart transcription with multi-turn voice editing across sessions up to
    10 minutes. See the
    [Live transcription guide](/docs/live-api/live-transcribe),
    [Pricing](/docs/pricing#gemini-transcribe-live-1), and
    [rate limits](/docs/rate-limits#gemini-transcribe-live-1).

*   **Gemini Omni 1.1 Flash deprecation**: `gemini-omni-1.1-flash` is
    [deprecated](/docs/deprecations#gemini-omni-flash-deprecated-models) and is
    no longer available to select in Google AI Studio. Effective December 10,
    2026, API requests to `gemini-omni-1.1-flash` route to
    [`gemini-omni-1.2-flash`](/docs/models/gemini-omni-flash) at
    [Gemini Omni 1.2 Flash rates](/docs/pricing#gemini-omni-1.2-flash). Update
    your model string to `gemini-omni-1.2-flash` and review the
    [Gemini Omni Flash guide](/docs/omni).


## November 19, 2026  {% id="11-19-2026" %}

*   **Genie 4 (`genie-4`) generally available (GA)**: Released
    [Genie 4](/docs/models/genie-4) (`genie-4`) on the
    [Interactions API](/docs/genie) (`v1beta`) for real-time interactive world
    generation, streaming steerable 24 fps 16:9 video with synchronized
    48 kHz stereo audio over WebRTC and WebSockets. Seed worlds from text, a
    16:9 reference image, or both, and steer live with WASD/arrow keys and
    mid-session text events. Available on the paid tier at
    [pricing](/docs/pricing#genie-4) of $1.50 per 1M input tokens, $9.00
    per 1M text output tokens, and $17.50 per 1M video output tokens
    (~$0.10/sec, stereo audio included); see
    [Interactive world generation with Genie 4](/docs/genie), the
    [Genie 4 prompt and controls guide](/docs/genie-prompting), and
    [rate limits](/docs/rate-limits#genie-4).

*   **Tool retrieval (Preview)**: The Interactions API can now search your tool
    library and load function schemas on demand, so large tool sets no longer
    have to be sent in full on every request. Mark tools with `defer_loading:
    true` and add a `{"type": "tool_search"}` tool to let Gemini retrieve
    schemas for you, or set `execution: "client"` to run your own retrieval
    logic. Remote MCP servers support `defer_loading` as well.

    Tool Retrieval works with Gemini 3.6 and later models, including all Gemini
    4 models, in the Interactions API. See the
    [Tool retrieval](/docs/tool-retrieval) guide.



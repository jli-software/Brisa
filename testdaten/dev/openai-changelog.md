# Changelog

> For the complete documentation index, see [llms.txt](/llms.txt). Markdown versions of documentation pages are available by appending `.md` to the page URL.

> The latest features and updates to the OpenAI API.

Upcoming deprecations are listed on the [deprecations page](/api/docs/deprecations).

## December, 2026

### Dec 11

Feature · Model: gpt-6.3-astra · API: v1/responses · API: v1/chat/completions

[GPT-6.3 Astra](https://developers.openai.com/api/docs/models/gpt-6.3-astra) is available in the Responses API and Chat Completions for complex coding, visual design, and research. In the Responses API, you can [send audio directly](https://developers.openai.com/api/docs/guides/audio-understanding) and ask about speech or other sounds without transcribing the recording first.

See how to [migrate from GPT-6.2 Astra](https://developers.openai.com/api/docs/guides/latest-model?model=gpt-6.3-astra#gpt-6.3-astra-migration-quickstart).

### Dec 11

Feature · Model: gpt-6.3-astra · API: v1/responses

Use the [video understanding tool](https://developers.openai.com/api/docs/guides/tools-video-understanding) (`video_read`) in the Responses API to let GPT-6.3 Astra choose which parts of a video to inspect. It can revisit a segment to sample more frames or listen to the audio.

### Dec 11

Feature · Model: gpt-6.3-astra · API: v1/responses

[Persistent reasoning](https://developers.openai.com/api/docs/guides/persistent-reasoning) is now in beta in the Responses API. Give GPT-6.3 Astra a goal and up to 24 hours per turn to use tools, check its work, and try another approach.

### Dec 11

Feature · Model: gpt-6.3-astra-healthcare · Model: gpt-6.1-terra-healthcare · Model: gpt-6-luna-healthcare · API: v1/responses

[Eligible customers](https://help.openai.com/en/articles/20001656-healthcare-model-configurations-in-the-openai-api) can now use [Healthcare model configurations](https://developers.openai.com/api/docs/pricing#healthcare-model-configurations) for GPT-6.3 Astra, GPT-6.1 Terra, and GPT-6 Luna in the Responses API. When these models use [web search](https://developers.openai.com/api/docs/guides/tools-web-search), they search a dedicated index of medical sources.

### Dec 11

Feature · API: v1/organization/text_watermarking · API: v1/organization/projects/{project_id}/text_watermarking

If your organization has access to text watermarking, you can now use an Admin API key to read and update which models watermark their output. Projects inherit the [organization default](https://developers.openai.com/api/reference/resources/admin/subresources/organization/subresources/text_watermarking/methods/update/) unless you [set a project override](https://developers.openai.com/api/reference/resources/admin/subresources/organization/subresources/projects/subresources/text_watermarking/methods/update/).

### Dec 6

Update

Released [OpenAI Java SDK 5.0](https://github.com/openai/openai-java/releases/tag/v5.0.0) with improved extensibility, updated runtime dependencies, a standalone Responses API package, and removal of retired APIs.

### Dec 4

Feature · API: v1/organization · API: v1/organization/service_tier_settings · API: v1/organization/api_key_settings

Use an Admin API key to read and update your organization’s profile and settings. Set its display name and description, choose which optional service tiers projects can use, and control creation of user-owned project API keys and service account API keys.

Manage these settings through the [Admin API](https://developers.openai.com/api/reference/resources/admin/subresources/organization/), the [OpenAI CLI](https://github.com/openai/openai-cli), supported [OpenAI SDKs](https://developers.openai.com/api/docs/guides/admin-apis#use-an-admin-api-key-with-the-sdk), or the [OpenAI Terraform provider](https://github.com/openai/terraform-provider-openai).

### Dec 3

Feature

Released [Health alerts](https://developers.openai.com/api/docs/guides/health-alerts) which allows platform users to get notified when certain metrics violate thresholds or when certain events are triggered, through the configured notification mechanisms.

### Dec 2

Update

Released [OpenAI Go SDK 4.0](https://github.com/openai/openai-go/releases/tag/v4.0.0) with support for base64-encoded embeddings, improved request serialization, stronger authentication and webhook verification, and removal of retired APIs.

## November, 2026

### Nov 24

Update · Model: chat-latest

Updated the **chat-latest** snapshot, which points to the latest model available in ChatGPT for Plus, Pro, Business and Enterprise users. We recommend leveraging the [GPT-6.2 model family](https://developers.openai.com/api/docs/guides/latest-model?model=gpt-6.2-astra) for production API usage, but feel free to use this model to test the latest improvements for chat use cases. The underlying model snapshot will be regularly updated. Read more [here](https://developers.openai.com/api/docs/models/chat-latest).

### Nov 24

Feature · Model: gpt-6.2-astra-healthcare · Model: gpt-6.2-sol-healthcare · Model: gpt-6-astra-healthcare · Model: gpt-6.1-sol-healthcare · API: v1/responses

Released [Healthcare model configurations](https://developers.openai.com/api/docs/pricing#healthcare-model-configurations) for the Responses API, pairing select OpenAI models with a harness tailored to clinical questions. When the model uses [web search](https://developers.openai.com/api/docs/guides/tools-web-search), it searches a dedicated index of medical sources.

### Nov 21

Update

Released [OpenAI Ruby SDK 1.0](https://github.com/openai/openai-ruby/releases/tag/v1.0.0) with stronger compatibility guarantees, improved Responses API types, support for named graders, and removal of retired APIs.

### Nov 19


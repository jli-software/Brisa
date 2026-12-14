# Deprecations

> For the complete documentation index, see [llms.txt](/llms.txt). Markdown versions of documentation pages are available by appending `.md` to the page URL.

## Upcoming deprecations




| Shutdown date    | Affected model                                                                                                        | Status                                                       | Recommended replacement                                    | Notice date  |
| ---------------- | --------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------ | ---------------------------------------------------------- | ------------ |
| **Dec 11, 2026** | <a id="2026-06-11-gpt-5-and-o3-model-deprecations"></a>`gpt-5`, `gpt-5-2025-08-07`                              | Deprecated | `gpt-6.2-sol`                                              | Jun 11, 2026 |
| **Dec 11, 2026** | `gpt-5-mini`, `gpt-5-mini-2025-08-07`                                                                                 | Deprecated | `gpt-6.1-terra`                                            | Jun 11, 2026 |
| **Dec 11, 2026** | `gpt-5-nano`, `gpt-5-nano-2025-08-07`                                                                                 | Deprecated | `gpt-6-luna`                                               | Jun 11, 2026 |
| **Dec 11, 2026** | `gpt-5-pro`, `gpt-5-pro-2025-10-06`                                                                                   | Deprecated | `gpt-6.2-sol` (`reasoning.mode: pro`) in the Responses API | Jun 11, 2026 |
| **Dec 11, 2026** | `o3`, `o3-2025-04-16`                                                                                                 | Deprecated | `gpt-6.2-sol`                                              | Jun 11, 2026 |
| **Dec 11, 2026** | `o3-pro`, `o3-pro-2025-06-10`                                                                                         | Deprecated | `gpt-6.2-sol` (`reasoning.mode: pro`) in the Responses API | Jun 11, 2026 |
| **Jan 6, 2027**  | <a id="2026-10-01-text-to-speech-models"></a>`tts-1`                                                            | Deprecated | `gpt-realtime-2.1-mini`                                    | Oct 1, 2026  |
| **Jan 6, 2027**  | `tts-1-hd`                                                                                                            | Deprecated | `gpt-realtime-2.1-mini`                                    | Oct 1, 2026  |
| **Jan 6, 2027**  | `gpt-4o-mini-tts`, `gpt-4o-mini-tts-2025-03-20`, `gpt-4o-mini-tts-2025-12-15`                                         | Deprecated | `gpt-realtime-2.1-mini`                                    | Oct 1, 2026  |
| **Jan 14, 2027** | <a id="2026-10-14-gpt-4-series-model-deprecations"></a>`gpt-4o`, `gpt-4o-2024-08-06`, `gpt-4o-2024-11-20`       | Deprecated | `gpt-6-luna`                                               | Oct 14, 2026 |
| **Jan 14, 2027** | `gpt-4o-mini`, `gpt-4o-mini-2024-07-18`                                                                               | Deprecated | `gpt-6-luna`                                               | Oct 14, 2026 |
| **Jan 14, 2027** | `gpt-4.1`, `gpt-4.1-2025-04-14`                                                                                       | Deprecated | `gpt-6-luna`                                               | Oct 14, 2026 |
| **Jan 14, 2027** | `gpt-4.1-mini`, `gpt-4.1-mini-2025-04-14`                                                                             | Deprecated | `gpt-6-luna`                                               | Oct 14, 2026 |
| **Jan 20, 2027** | <a id="2026-07-20-legacy-audio-realtime-and-transcription-models"></a>`gpt-realtime`, `gpt-realtime-2025-08-28` | Deprecated | `gpt-realtime-2.1`                                         | Jul 20, 2026 |
| **Jan 20, 2027** | `gpt-audio`, `gpt-audio-2025-08-28`                                                                                   | Deprecated | `gpt-audio-1.5`                                            | Jul 20, 2026 |
## Feature and endpoint deprecations




| Shutdown date    | Affected feature or endpoint                                                                     | Status                                                                     | Recommended replacement                                                                                                                                                     | Notice date  |
| ---------------- | ------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------ |
| **Dec 15, 2026** | Self-serve fine-tuning API and dashboard                                                         | Restricted access | See the [fine-tuning timeline](#update-to-openais-self-serve-fine-tuning).                                                                                                  | May 7, 2026  |
| **Jan 11, 2027** | GPT-5.2, GPT-5.4, and GPT-5.4 mini with EU data residency and `service_tier: fast` or `priority` | Deprecated               | The same models with EU data residency and Standard processing (`service_tier: default`), or the [GPT-6.2 model family](https://developers.openai.com/api/docs/guides/latest-model/gpt-6.2-astra.md). | Nov 18, 2026 |
| **Feb 26, 2027** | `/v1/audio/translations`                                                                         | Deprecated               | [`/v1/realtime/translations`](https://developers.openai.com/api/docs/guides/realtime-translation.md)                                                                                                        | Aug 26, 2026 |

## Past deprecations






| Shutdown date                                                                                | Affected model or feature                                                                                                                                                                             | Listed replacement                                                                                    | Notice date  |
| -------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------- | ------------ |
| **Dec 1, 2026**                                                                              | <a id="2026-06-02-gpt-image-model-deprecations"></a>`gpt-image-1-mini`                                                                                                                          | `gpt-image-2.6-sunburst` or `gpt-image-2.6-flare`                                                     | Jun 2, 2026  |
| **Dec 1, 2026**                                                                              | `gpt-image-1.5`, `gpt-image-1.5-2025-12-16`                                                                                                                                                           | `gpt-image-2.6-sunburst` or `gpt-image-2.6-flare`                                                     | Jun 2, 2026  |

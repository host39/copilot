# Local Models and Voice Hardware

Status: recommendation for [#34](https://github.com/host39/copilot/issues/34), written on 2026-12-22 from published tests. Nothing here was measured on our own hardware, and prices move quickly. Chat needs none of it.

## Recommendation

1. **Try before buying.** Copilot already connects to Ollama, llama.cpp, vLLM, and LiteLLM ([PROVIDERS.md](../PROVIDERS.md)). Run a small model on a computer you have, for a week of real requests with your own tools.
2. **Start with a model of about 4 to 20 GB** that calls tools well. That covers short tasks, home control, and documents that must stay at home. Keep a hosted model for long or difficult work.
3. **If the trial is worth it, buy memory for one machine that can stay on.** A Ryzen AI Max+ 395 machine is the cheapest of the three below that runs a 120B model.
4. **For voice, use Home Assistant's Voice Preview Edition with Home Assistant.** Build no hardware, and no speech in Copilot, until that falls short.

## Local Models

### Accuracy With Tools

Copilot depends on tool calls. In one test of 40 cases, small models did as well as larger ones ([J. D. Hodges, March 2026](https://www.jdhodges.com/blog/local-llms-on-tool-calling-2026-pt1-local-lm/)).

| Model | Size | Cases passed |
| --- | --- | --- |
| Qwen3.5 4B | 3.4 GB | 97.5% |
| GLM-4.7-Flash | 18 GB | 95% |
| Qwen3 8B | 5 GB | 85% |
| gpt-oss-20b | 12 GB | 85% |

These are short, single tasks. They say little about long chats, many tools at once, or resisting harmful text in a web page, so leave tools on Ask. The author thinks the test program caused some low scores of other models.

### Speed

Reading the prompt matters as much as writing. A turn with many tools and a long chat easily has 10,000 tokens to read. On a Ryzen AI Max+ 395 with 128 GB ([From the Matrix, March 2026](https://fromthematrix.dev/posts/local-llm-speed-benchmark-strix-halo/)):

| Model | Reads, tokens a second | Writes, tokens a second | 10,000 tokens read in |
| --- | --- | --- | --- |
| gpt-oss-20b | 1,040 | 70 | about 10 s |
| Qwen3-Coder-30B-A3B | 779 | 66 | about 13 s |
| gpt-oss-120b | 404 | 52 | about 25 s |

The last column is our arithmetic. A server that keeps the start of a prompt in its cache needs that time only once.

### Machines

From [a comparison of October 2026, prices read in November](https://computingforgeeks.com/dgx-spark-vs-strix-halo-vs-mac-studio/), which collects other people's tests. Settings differ between them, so these are trends.

| Machine, 128 GB | Price in US dollars | gpt-oss-120b writes, tokens a second | Power |
| --- | --- | --- | --- |
| GMKtec EVO-X2 (Ryzen AI Max+ 395) | 3,500 to 3,700 | about 50 | 120 to 140 W under load |
| Mac Studio M5 Max | 5,000 to 5,200 | about 88 | Not given |
| NVIDIA DGX Spark | 6,900 to 7,100 | 41 to 59 | 240 W power supply |

The DGX Spark and the Mac read prompts several times faster than the Ryzen. None of the three is fast with a dense 70B model, so choose mixture-of-experts models. Memory has become expensive this year, which is one more reason to try first.

## Voice

| Step | What | State |
| --- | --- | --- |
| Now | Push to talk in Copilot with a model that takes audio | Built |
| Next, no work in Copilot | Voice Preview Edition with Home Assistant, for the home | Can be bought |
| Later, if wanted | Copilot sends speech to a transcription server the operator runs, and text to a speech server | Needs the owner's opt-in ([ADR-005](../adr/005-copilot-architecture.md#voice-only-where-native)) |
| Last | A device of our own, or a tablet on the wall | Not recommended now |

- **The device.** Home Assistant's [Voice Preview Edition](https://www.home-assistant.io/voice-pe/) costs 69 US dollars. It listens for its wake word on the device, its switch cuts the power of the microphones, and its hardware and software are open. It has no screen. This meets "listening only when enabled".
- **The computer behind it.** Fixed phrases for home control run on small hardware. Free speech with Whisper needs at least an Intel N100, by the same page, and more for some languages.
- **The model behind it.** Home Assistant can use a local model on [llama.cpp](https://www.home-assistant.io/integrations/llama_cpp) or [Ollama](https://home-assistant.io/integrations/ollama), so it can share the machine Copilot uses.
- **What is missing.** That voice reaches Home Assistant, not Copilot's agents. Connecting them needs an API for other programs with its own access token, which Copilot does not have.
- **Speech recognition is no longer the hard part.** Its authors measured [a C++ port of Parakeet](https://localai.io/blog/parakeet-cpp-asr-on-cpu/) at more than 20 times real time on a 20-core processor, for English.

## What to Measure in the Trial

- Which of 20 real requests end right, with the tools you use.
- Seconds until the first word, for a new chat and a long one.
- Power at rest and under load, over a day.

Buy when the small model is good enough for a kind of work you do daily, and speed is what holds it back.

# Model Router — Intelligence Router

Dream Agent is provider-independent: it does not train a model and
does not depend on any single provider. The Intelligence Router
(`dream-reasoning`) picks the best model for each *operation*.

## The routing table

| Task | Preferred model type | Default provider/model |
|---|---|---|
| Simple questions | Fast, inexpensive model | Groq / llama-3.3-70b-versatile |
| Research | Strong research model | OpenAI / gpt-5.1 |
| Complex programming | High-reasoning model | Anthropic / claude-opus-4-5 |
| Code review | Independent second model | OpenAI / gpt-5.1 |
| Image understanding | Vision model | Google / gemini-3-pro |
| Local/private tasks | Local model | Ollama / llama3.1 |
| Final verification | Different model from implementation | Google / gemini-3-pro |

View it live: `dream router`.

Key design points:

- **Code review uses an independent second model**, not the model
  that wrote the code.
- **Final verification uses a different model from implementation.**
- **Private tasks stay local.** Anything involving passwords,
  secrets, health or banking is routed to Ollama on this machine.
- **The user can override every automatic decision** — per task type,
  in `config.json` (`router_config.user_override`).

## Fallback

If a provider fails, hits a rate limit or becomes unavailable, the
router falls back automatically:

```
<provider> → ollama → demo
```

A `ModelFallback` event is written to the journal with the reason.
The Demo provider is offline and deterministic; it exists so the
agent loop can run and be tested without any key or network.

## Cost-aware intelligence

The router estimates the cost of a task **before** selecting a
model, from the configured per-1k-token prices and the expected
token counts (default 1000 in / 500 out). The estimate is printed
in `dream router` and in every run report. It is an estimate from
configured prices — never presented as a bill. The real cost depends
on actual tokens and the provider's price at call time.

## Providers

| Provider | Key env var | Notes |
|---|---|---|
| demo | — | Offline, deterministic |
| openai | `OPENAI_API_KEY` | OpenAI-compatible chat completions |
| anthropic | `ANTHROPIC_API_KEY` | `v1/messages`, system prompt as `system` |
| google | `GOOGLE_API_KEY` | Gemini `generateContent` |
| deepseek | `DEEPSEEK_API_KEY` | OpenAI-compatible |
| mistral | `MISTRAL_API_KEY` | OpenAI-compatible |
| qwen | `DASHSCOPE_API_KEY` | OpenAI-compatible |
| groq | `GROQ_API_KEY` | OpenAI-compatible, fast/cheap default |
| openrouter | `OPENROUTER_API_KEY` | OpenAI-compatible |
| ollama | — | Local, `http://127.0.0.1:11434` |
| compatible | `COMPATIBLE_API_KEY` | Any OpenAI-compatible endpoint |

Endpoints are the providers' documented public endpoints as of
November 2026. If a provider changes its API, only its adapter
changes — the rest of the agent is untouched.

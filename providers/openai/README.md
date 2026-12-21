# OpenAI provider adapter

Implemented in Phase 1 inside the `dream-providers` crate (`providers/src/lib.rs`, `ProviderKind::OpenAi`): OpenAI-compatible `POST {base}/chat/completions`, key from `OPENAI_API_KEY`, default model `gpt-5.1`. This directory is the contract home for provider-specific notes; the code lives in the shared crate so all OpenAI-compatible providers share one tested path.

# Ollama provider adapter (local models)

Implemented in Phase 1 inside `dream-providers` (`ProviderKind::Ollama`): `POST http://127.0.0.1:11434/api/chat`, no key, default model `llama3.1`. The local/private path: private tasks are routed here by the Intelligence Router so data never leaves the machine. Requires `ollama serve` and a pulled model.

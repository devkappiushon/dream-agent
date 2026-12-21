# Anthropic provider adapter

Implemented in Phase 1 inside `dream-providers` (`ProviderKind::Anthropic`): `POST https://api.anthropic.com/v1/messages`, key from `ANTHROPIC_API_KEY`, default model `claude-opus-4-5`. System prompt is sent as a top-level `system` field, per the Anthropic API.

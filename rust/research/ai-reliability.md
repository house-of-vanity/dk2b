# Durable assistant protocol

`ai_requests` archives question, partial/final text, status/error, model,
timestamps, anchor packet, retry relationship, finish reason and tool trace.
Short-lived independent SQLite WAL connections keep AI reads and progress writes
out of the recorder's in-memory mutex. Generations belong to the daemon, not the
WebSocket. Reconnect restores saved state. Hard restart marks unfinished jobs
interrupted, preserves partial text and offers retry. Retry pins the original
snapshot; client IDs deduplicate replay. Terminal guards prevent late flushes
from replacing final outcomes.

SSE parsing handles split UTF-8 and tool-call arguments; a separate 200ms timer
persists deltas even when the model stalls after writing them. Normal JSON model
responses also work. Empty, length, filter, HTTP and transport outcomes become
explicit errors. Reasoning content is not mistaken for final text. The complete
request deadline is 600 seconds including queue wait and tool rounds.

Six bounded read tools cannot write to the archive, execute SQL, invoke a shell
or control the game. Current entity constants carry source/cache/patch limits;
they are not falsely attributed to a historical match's patch.

Primary references:
- [OpenAI stream schema](https://developers.openai.com/api/reference/resources/chat/subresources/completions/streaming-events): deltas, tool calls and finish reasons.
- [Qwen model card](https://huggingface.co/Qwen/Qwen3.6-35B-A3B): thinking defaults, optional template parameters and tools.
- [OpenDota constants](https://github.com/odota/dotaconstants): entity definitions and hero-to-ability mappings.

Tests cover fragment parsing, idempotency, retry anchors, terminal guards,
per-match history, v1 migration and the complete release protocol against a local
streaming model. They do not validate the configured real model's advice or
template support and do not wait ten real minutes for deadline expiry.

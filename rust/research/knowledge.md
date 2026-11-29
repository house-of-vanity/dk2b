# Initial domain knowledge and response grounding

The assistant now uses a small embedded, reviewable conditional rulebook (`knowledge.rs`): item choices, positioning, economy and objectives. Keyword retrieval includes at most three relevant sections. These are patch-independent heuristics, not a claim of current meta or guaranteed optimal play.

A shared alias resolver handles common Russian/English entity names. Before generation, question entities take priority over the observed hero and inventory (five names maximum). Existing locally cached OpenDota constants are read without network access and projected to useful mechanics fields. Automatic facts have an 18 KB budget; full tool lookup remains available when more detail is needed. A missing cache is explicit and does not block the initial request. Normal `lookup_entities` populates/refreshes the existing cache and retains its stale fallback and patch warnings.

The stable instruction prefix requires checking item effects/prices, respecting the budget, avoiding unsupported patch/meta assertions, and correcting earlier chat mistakes. Dynamic state follows the stable prefix. This arrangement permits prefix reuse where the model server supports it; no server cache setting is assumed or changed.

Fresh snapshots (<120 seconds at question time), unless postgame, receive concise live instructions (three sentences, roughly 40–60 words). Other snapshots receive historical analysis instructions. This is a freshness heuristic, not an explicit UI mode selector; recently ended incomplete captures can still receive concise instructions. Output length is a model instruction, not forced truncation.

Automatic retrieval selection and style are saved in the request's existing tool trace. No model retraining or fresh meta statistics are included. Smoke coverage checks actual outbound prompt grounding from an offline fixture, alongside durable jobs, historical tools and SSE recovery; this does not establish strategic accuracy of a particular model.

## Entity grounding correction and chat presentation

The Desolator incident's persisted trace contained only sniper/wraith_band/tpscroll, no lookup of the questioned item. This was an unresolved Russian alias followed by an ungrounded model answer, not a source price of 250. The installed local constants report desolator cost=3500. The compact projection also omitted item abilities, where OpenDota keeps passive effects; it now includes these effects and hint.

Shared entities.rs matches complete words/longest names, common Cyrillic aliases and conservative grammatical forms, plus all cached heroes/items/abilities by canonical and English display names. UI refreshes this catalogue on a background worker. Recognized mentions in both new and archived answers receive bold labels and existing asynchronously cached CDN icons; unknown names remain plain and unavailable icons never block text. Basic strong markup is interpreted. Arbitrary unrecognized translations and other entity types require more aliases/icon sources.

Question entities take precedence; missing question definitions trigger a normal bounded constants lookup when tools are enabled. Facts and lookup failures are persisted in automatic_context. Definitions follow old conversation history so current facts are adjacent to the question. The generation indicator now shows only spinner and elapsed timer; errors/retry/cancel remain explicit.

Regression coverage checks Russian Desolator resolution, target cost and passive effects in actual outgoing context, word boundaries and case endings, and durable SSE/tool flows. scripts/ai_grounding_probe.py is an opt-in synthetic-match check against configured real providers. A real local-model run reproduced the correct 3500 cost after grounding, but did not establish strategic quality: models can still reason poorly about future builds versus current spending, so this must not be described as a guarantee against hallucinations.

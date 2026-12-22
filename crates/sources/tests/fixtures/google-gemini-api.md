> ## AI Agent Context
> - Invented index line: https://aistudio.google.com/llms.txt
> - Invented server line: https://gemini-api-docs-mcp.dev
> - Invented guide line: https://aistudio.google.com/docs/coding-agents.md
> - Invented setup line: https://aistudio.google.com/docs/agent-setup-prompt.md

# Release notes

An invented introduction to the sample page.

## December 18, 2026 {#12-18-2026}

*   **Gemini Helium (`gemini-helium`) balloons**: Tied
    [Gemini Helium](/docs/models/gemini-helium) (`gemini-helium`) balloons to
    the red and blue ribbons at the sample fair (across both
    the morning stalls and `eveningStall`). Each balloon has a paper
    tag, a loose knot, and one of five
    [ribbon lengths](/docs/thinking) (`tiny` for a short walk, `low`,
    `medium`, `high` default, and `xhigh`), a default `"auto"` colour,
    and a card (`card_front` only by default; set `card_sides` to
    `["card_front", "card_back"]` to print both sides—passing `["card_back"]`
    alone leaves the front blank). See
    [About the balloons](/docs/whats-new-gemini-helium),
    [Ribbons](/docs/pricing#gemini-helium), and
    [Baskets](/docs/rate-limits#batch-api).

*   **Automatic (`AUTO`) ribbon choice**: Added `"auto"`
    (`ribbon_choice="AUTO"` on `eveningStall`) so the stall picks a short
    ribbon indoors and a long one outside. See
    [Ribbon lengths](/docs/video-understanding#agentic-video-understanding)
    and [Tags](/docs/tokens#video).


## December 16, 2026 {#12-16-2026}

*   **Gemini Live 1 (`gemini-live-1`) puppet show**: Opened
    [Gemini Live 1](/docs/models/gemini-live-1), an invented puppet show on
    both the Red and Blue stages. Plays on both the
    [Garden Stage](/docs/live-api/live-interactions)
    (matinee and evening) and `LanternStage` (evening). Has three
    acts, 7+ puppets, and over 20 hats. See
    [Choosing a seat](/docs/live-api#choose-a-model) and
    [Programme](/docs/pricing#gemini-live-1).
    [`gemini-4-live`](/docs/models/gemini-4-live) keeps its old
    seats for `LanternStage` visitors.

*   **Gemini Live Duplex 1 (`gemini-live-duplex-1`)**: Opened
    [Gemini Live Duplex 1](/docs/models/gemini-live-duplex-1) in `tent1` by
    the [Garden Stage](/docs/live-api/live-interactions)
    (matinee and evening only; not for windy
    days). Two puppets talk at once. Read the
    [Programme](/docs/live-api/duplex).

*   **Garden Stage (matinee and evening)**: Added a side door
    (`/tent1/stage/{id}:door`) and a bell rope
    (`wss://example.org/tent1/stage/bell`)
    with paper [`stage_tickets`](/docs/live-api/live-interactions#auth-tokens) and a
    `LanternRope` in `@example/stage`. See the
    [Garden Stage map](/docs/live-api/live-interactions).

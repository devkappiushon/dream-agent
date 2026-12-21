# Multimodal vision — Dream Agent (Phase 7, System 10)

`dream vision describe <image.png>` describes an image. There are
two honest tiers, and the output always says which one was used:

## Tier 1 — AI vision (`vision: ai`)

When `OPENAI_API_KEY` is set, the image is sent (base64) to a
vision-capable chat model (`gpt-4o-mini` by default,
`DREAM_VISION_MODEL` to override) at `OPENAI_BASE_URL`
(OpenAI-compatible). The answer is the model's own words. The call
goes through `dream-http` (native rustls first, system curl
fallback), so it works behind the same proxies as the research
engine.

## Tier 2 — local analysis (`vision: local`)

Always available when the file can be read. It reports, computed
from the file itself:

- format, dimensions, bit depth, colour type — parsed from the
  PNG/JPEG/GIF/BMP headers (no decoding library needed);
- file size;
- dominant colours — real pixels sampled via `ffmpeg` (scaled to
  ≤64×64, raw RGB24, quantised into buckets, top 5 with shares).
  When ffmpeg is missing, colours are omitted and the output says
  so;
- metadata (EXIF/tags) via `ffprobe` when present.

The output is labelled **"Local image analysis (not AI vision)"** —
it never pretends to understand the picture's content.

## Attaching an image to a goal

```
dream run "What does this chart show?" --image chart.png
```

The image is described first (AI vision when configured, else
local analysis) and the description is appended to the goal,
labelled by tier, so the agent reasons over a real description.

## OCR

```
dream vision ocr <image.png>
```

Runs the system `tesseract` binary when installed (same as the
Phase 4 screenshot path). Without tesseract it errors honestly —
no text is invented.

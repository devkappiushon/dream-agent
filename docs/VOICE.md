# Voice — Dream Agent (Phase 7, System 10)

Voice input and output are thin wrappers around real local tools.
Nothing is faked: when no engine is installed, the command says so
and does nothing.

## Transcription

```
dream voice transcribe <audio.wav>
dream voice run <audio.wav>        # transcribe, then run the text as a goal
```

Engines, in order:

1. **whisper.cpp (local)** — a whisper.cpp binary on PATH
   (`whisper-cpp`, `whisper-cli`, `whisper`, `main`) or pointed to
   by `$WHISPER_CPP_BIN`. Non-WAV input is converted to 16 kHz mono
   WAV with ffmpeg first when ffmpeg is present. Runs fully offline.
2. **OpenAI Whisper API** — when `OPENAI_API_KEY` is set (endpoint
   overridable with `OPENAI_BASE_URL`). The call goes through
   system curl, the same fallback transport as the research engine.

When neither is available:

```
Could not transcribe:
no transcription engine available.
Checked:
WHISPER_CPP_BIN=(unset)
  whisper-cpp on PATH: no
  ...
  OPENAI_API_KEY set: false

Install whisper.cpp (https://github.com/ggerganov/whisper.cpp) ...
```

No transcript is ever invented. A silent or empty transcript is
reported as empty, and `dream voice run` refuses to run an empty
goal. Every transcript is stored in memory with
`[voice transcript, engine: …]` so a spoken goal is traceable.

Audio probing (duration, sample rate, channels, codec) uses
`ffprobe`, falling back to parsing `ffmpeg -i` output. Unknown
fields are shown as unknown, never guessed.

## Text-to-speech

```
dream voice speak "Hello, world"
dream voice speak "Hello" --out hello.wav
```

Engines: `espeak-ng`, `espeak`, `festival`, macOS `say` — the first
one found on PATH. Without one, the command prints what was checked
and how to install one. `festival` cannot write a WAV through this
path; use `espeak-ng` for `--out`.

## Dashboard

The dashboard has a Voice tab: record in the browser with
MediaRecorder and send the audio to `POST /v1/voice/transcribe`
(base64 JSON). The same engine rules apply on the server side.

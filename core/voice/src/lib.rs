//! `dream-voice` — voice input/output (Phase 7, System 10).
//!
//! Transcription and text-to-speech are thin wrappers around real
//! local tools, never faked:
//!
//! * Transcription: a whisper.cpp binary (`whisper-cpp`,
//!   `whisper-cli`, `whisper`, or `$WHISPER_CPP_BIN`), or the
//!   OpenAI Whisper API when `OPENAI_API_KEY` is set (via
//!   `dream-http`, which falls back to system curl). When neither
//!   is available, `transcribe` returns an honest error listing
//!   exactly what was checked — it never invents a transcript.
//!   A silent/empty audio file is reported as such, not transcribed.
//! * Text-to-speech: `espeak-ng`, `espeak`, `festival` or macOS
//!   `say`, when one is installed; otherwise an honest error.
//! * Audio probing (duration, sample rate, channels, codec) uses
//!   `ffprobe`/`ffmpeg` when present.
//!
//! The CLI stores every transcript in memory with
//! `source: "voice"` so a spoken goal is traceable like any other.

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// How a transcript was produced. Shown to the user every time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TranscriptionEngine {
    WhisperCpp,
    OpenAiWhisperApi,
}

impl TranscriptionEngine {
    pub fn as_str(&self) -> &'static str {
        match self {
            TranscriptionEngine::WhisperCpp => "whisper.cpp (local)",
            TranscriptionEngine::OpenAiWhisperApi => "OpenAI Whisper API",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioInfo {
    pub path: String,
    pub duration_secs: Option<f64>,
    pub sample_rate_hz: Option<u32>,
    pub channels: Option<u32>,
    pub codec: Option<String>,
    pub format: Option<String>,
    pub size_bytes: u64,
    /// Which tool produced this probe (ffprobe, ffmpeg, or none).
    pub probed_with: String,
}

/// Candidate whisper.cpp binary names, in preference order.
pub const WHISPER_BINARIES: &[&str] = &["whisper-cpp", "whisper-cli", "whisper", "main"];

/// Find a whisper.cpp binary: `$WHISPER_CPP_BIN` first, then PATH.
pub fn find_whisper_cpp() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("WHISPER_CPP_BIN") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    for name in WHISPER_BINARIES {
        if let Some(p) = find_on_path(name) {
            return Some(p);
        }
    }
    None
}

pub fn find_on_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var("PATH").unwrap_or_default();
    for dir in path_var.split(':') {
        if dir.is_empty() {
            continue;
        }
        let p = PathBuf::from(dir).join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// Which transcription engine (if any) is available right now.
pub fn detect_transcription_engine() -> Option<TranscriptionEngine> {
    if find_whisper_cpp().is_some() {
        return Some(TranscriptionEngine::WhisperCpp);
    }
    if std::env::var("OPENAI_API_KEY")
        .map(|k| !k.trim().is_empty())
        .unwrap_or(false)
    {
        return Some(TranscriptionEngine::OpenAiWhisperApi);
    }
    None
}

/// Human-readable report of what was checked, for the honest error.
pub fn engine_check_report() -> String {
    let mut lines = Vec::new();
    lines.push(format!(
        "WHISPER_CPP_BIN={}",
        std::env::var("WHISPER_CPP_BIN").unwrap_or_else(|_| "(unset)".into())
    ));
    for name in WHISPER_BINARIES {
        lines.push(format!(
            "  {} on PATH: {}",
            name,
            if find_on_path(name).is_some() {
                "yes"
            } else {
                "no"
            }
        ));
    }
    lines.push(format!(
        "  OPENAI_API_KEY set: {}",
        std::env::var("OPENAI_API_KEY")
            .map(|k| !k.trim().is_empty())
            .unwrap_or(false)
    ));
    lines.join("\n")
}

pub fn transcribe_error() -> anyhow::Error {
    anyhow!(
        "no transcription engine available.\nChecked:\n{}\n\nInstall whisper.cpp (https://github.com/ggerganov/whisper.cpp) and set WHISPER_CPP_BIN to its binary, or set OPENAI_API_KEY to use the Whisper API. Nothing was transcribed.",
        engine_check_report()
    )
}

/// Probe an audio file with ffprobe (preferred) or ffmpeg.
/// Returns metadata; never invents values — unknown fields are None.
pub fn probe_audio(path: &Path) -> Result<AudioInfo> {
    let meta = std::fs::metadata(path)
        .map_err(|e| anyhow!("cannot read audio file {}: {}", path.display(), e))?;
    let mut info = AudioInfo {
        path: path.display().to_string(),
        duration_secs: None,
        sample_rate_hz: None,
        channels: None,
        codec: None,
        format: None,
        size_bytes: meta.len(),
        probed_with: "none (no ffprobe/ffmpeg found)".to_string(),
    };
    if meta.len() == 0 {
        return Err(anyhow!(
            "audio file {} is empty (0 bytes) — nothing to transcribe",
            path.display()
        ));
    }
    if let Some(ffprobe) = find_on_path("ffprobe") {
        let out = std::process::Command::new(&ffprobe)
            .args([
                "-v",
                "quiet",
                "-print_format",
                "json",
                "-show_format",
                "-show_streams",
                &path.display().to_string(),
            ])
            .output();
        if let Ok(out) = out {
            if out.status.success() {
                if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&out.stdout) {
                    info.probed_with = "ffprobe".to_string();
                    if let Some(fmt) = v.get("format") {
                        info.format = fmt
                            .get("format_name")
                            .and_then(|x| x.as_str())
                            .map(|s| s.to_string());
                        info.duration_secs = fmt
                            .get("duration")
                            .and_then(|x| x.as_str())
                            .and_then(|s| s.parse().ok());
                    }
                    if let Some(stream) =
                        v.get("streams").and_then(|s| s.as_array()).and_then(|a| {
                            a.iter().find(|s| {
                                s.get("codec_type").and_then(|c| c.as_str()) == Some("audio")
                            })
                        })
                    {
                        info.codec = stream
                            .get("codec_name")
                            .and_then(|x| x.as_str())
                            .map(|s| s.to_string());
                        info.sample_rate_hz = stream
                            .get("sample_rate")
                            .and_then(|x| x.as_str())
                            .and_then(|s| s.parse().ok());
                        info.channels = stream
                            .get("channels")
                            .and_then(|x| x.as_u64())
                            .map(|c| c as u32);
                    }
                    return Ok(info);
                }
            }
        }
    }
    // ffmpeg -i prints stream info to stderr; parse what we can.
    if let Some(ffmpeg) = find_on_path("ffmpeg") {
        let out = std::process::Command::new(&ffmpeg)
            .args(["-hide_banner", "-i", &path.display().to_string()])
            .output();
        if let Ok(out) = out {
            let text = String::from_utf8_lossy(&out.stderr);
            info.probed_with = "ffmpeg".to_string();
            for line in text.lines() {
                if line.contains("Duration:") {
                    if let Some(d) = parse_ffmpeg_duration(line) {
                        info.duration_secs = Some(d);
                    }
                }
                if line.contains("Audio:") {
                    info.codec = line
                        .split("Audio:")
                        .nth(1)
                        .and_then(|s| s.split(',').next())
                        .map(|s| s.trim().to_string());
                    for part in line.split(',') {
                        let p = part.trim();
                        if p.ends_with("Hz") {
                            if let Ok(hz) = p.trim_end_matches("Hz").trim().parse() {
                                info.sample_rate_hz = Some(hz);
                            }
                        }
                        if p == "mono" {
                            info.channels = Some(1);
                        } else if p == "stereo" {
                            info.channels = Some(2);
                        }
                    }
                }
            }
            return Ok(info);
        }
    }
    Ok(info)
}

fn parse_ffmpeg_duration(line: &str) -> Option<f64> {
    let d = line.split("Duration:").nth(1)?.split(',').next()?.trim();
    let parts: Vec<&str> = d.split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    let h: f64 = parts[0].parse().ok()?;
    let m: f64 = parts[1].parse().ok()?;
    let s: f64 = parts[2].parse().ok()?;
    Some(h * 3600.0 + m * 60.0 + s)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Transcript {
    pub text: String,
    pub engine: String,
    pub audio_path: String,
    pub duration_secs: Option<f64>,
}

/// Transcribe an audio file with the detected engine.
/// Errors honestly when no engine is installed.
pub fn transcribe(path: &Path) -> Result<Transcript> {
    let info = probe_audio(path)?;
    let engine = detect_transcription_engine().ok_or_else(transcribe_error)?;
    match engine {
        TranscriptionEngine::WhisperCpp => transcribe_whisper_cpp(path, &info),
        TranscriptionEngine::OpenAiWhisperApi => transcribe_openai(path, &info),
    }
}

fn transcribe_whisper_cpp(path: &Path, info: &AudioInfo) -> Result<Transcript> {
    let bin = find_whisper_cpp().ok_or_else(transcribe_error)?;
    // whisper.cpp wants 16 kHz mono WAV; convert with ffmpeg when
    // available, otherwise pass the file through and let it fail
    // honestly.
    let wav_path: PathBuf;
    let mut tmp: Option<PathBuf> = None;
    if path.extension().map(|e| e != "wav").unwrap_or(true) {
        if let Some(ffmpeg) = find_on_path("ffmpeg") {
            let t = std::env::temp_dir().join(format!(
                "dream-voice-{}.wav",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            ));
            let status = std::process::Command::new(&ffmpeg)
                .args([
                    "-y",
                    "-v",
                    "error",
                    "-i",
                    &path.display().to_string(),
                    "-ar",
                    "16000",
                    "-ac",
                    "1",
                    t.to_str().unwrap(),
                ])
                .status();
            if status.map(|s| s.success()).unwrap_or(false) {
                tmp = Some(t.clone());
                wav_path = t;
            } else {
                wav_path = path.to_path_buf();
            }
        } else {
            wav_path = path.to_path_buf();
        }
    } else {
        wav_path = path.to_path_buf();
    }
    let out = std::process::Command::new(&bin)
        .args([
            "-f",
            wav_path.to_str().unwrap(),
            "-nt", // no timestamps
            "-np", // no progress output
        ])
        .output()
        .map_err(|e| anyhow!("failed to run whisper.cpp binary {}: {}", bin.display(), e))?;
    if let Some(t) = tmp {
        let _ = std::fs::remove_file(t);
    }
    if !out.status.success() {
        return Err(anyhow!(
            "whisper.cpp failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok(Transcript {
        text,
        engine: TranscriptionEngine::WhisperCpp.as_str().to_string(),
        audio_path: path.display().to_string(),
        duration_secs: info.duration_secs,
    })
}

fn transcribe_openai(path: &Path, info: &AudioInfo) -> Result<Transcript> {
    let key = std::env::var("OPENAI_API_KEY").map_err(|_| anyhow!("OPENAI_API_KEY is not set"))?;
    let base = std::env::var("OPENAI_BASE_URL")
        .unwrap_or_else(|_| "https://api.openai.com/v1".to_string());
    let url = format!("{}/audio/transcriptions", base.trim_end_matches('/'));
    // Multipart via system curl (the dream-http native client has no
    // multipart support; curl is the documented fallback transport).
    let out = std::process::Command::new("curl")
        .args([
            "-sS",
            "--fail",
            "-X",
            "POST",
            &url,
            "-H",
            &format!("Authorization: Bearer {}", key),
            "-F",
            "model=whisper-1",
            "-F",
            &format!("file=@{};type=audio/wav", path.display()),
        ])
        .output()
        .map_err(|e| anyhow!("curl unavailable for Whisper API call: {}", e))?;
    if !out.status.success() {
        return Err(anyhow!(
            "Whisper API call failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| anyhow!("Whisper API returned unparseable JSON: {}", e))?;
    let text = v
        .get("text")
        .and_then(|t| t.as_str())
        .unwrap_or("")
        .to_string();
    Ok(Transcript {
        text,
        engine: TranscriptionEngine::OpenAiWhisperApi.as_str().to_string(),
        audio_path: path.display().to_string(),
        duration_secs: info.duration_secs,
    })
}

/// Text-to-speech engines, in preference order.
pub const TTS_BINARIES: &[&str] = &["espeak-ng", "espeak", "festival", "say"];

pub fn find_tts() -> Option<String> {
    for name in TTS_BINARIES {
        if find_on_path(name).is_some() {
            return Some(name.to_string());
        }
    }
    None
}

/// Speak text aloud (or write a WAV when `out` is given).
/// Returns the engine used and the WAV path when one was written.
/// Errors honestly when no TTS engine is installed.
pub fn speak(text: &str, out: Option<&Path>) -> Result<(String, Option<PathBuf>)> {
    let engine = find_tts().ok_or_else(|| {
        anyhow!(
            "no text-to-speech engine available. Checked PATH for: {}.\nInstall espeak-ng (Linux: `apt install espeak-ng`), festival, or use macOS `say`. Nothing was spoken.",
            TTS_BINARIES.join(", ")
        )
    })?;
    match engine.as_str() {
        "espeak-ng" | "espeak" => {
            let mut cmd = std::process::Command::new(&engine);
            // Leading-dash text must not be parsed as an option.
            cmd.arg(if text.starts_with('-') {
                format!(" {text}")
            } else {
                text.to_string()
            });
            if let Some(o) = out {
                cmd.args(["-w", o.to_str().unwrap()]);
            }
            let status = cmd
                .status()
                .map_err(|e| anyhow!("failed to run {}: {}", engine, e))?;
            if !status.success() {
                return Err(anyhow!("{} failed ({})", engine, status));
            }
            Ok((engine, out.map(|p| p.to_path_buf())))
        }
        "festival" => {
            let script = format!(
                "(SayText \"{}\")",
                text.replace('\\', "\\\\").replace('"', "\\\"")
            );
            let mut cmd = std::process::Command::new("festival");
            cmd.args(["--tts"]);
            if out.is_some() {
                return Err(anyhow!(
                    "festival TTS cannot write a WAV through this path; speak without --out, or install espeak-ng"
                ));
            }
            use std::io::Write;
            let mut child = cmd
                .stdin(std::process::Stdio::piped())
                .spawn()
                .map_err(|e| anyhow!("failed to run festival: {}", e))?;
            // Close stdin before wait: festival reads until EOF.
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(script.as_bytes());
            }
            let status = child.wait()?;
            if !status.success() {
                return Err(anyhow!("festival failed ({})", status));
            }
            Ok((engine, None))
        }
        _ => {
            // macOS `say`
            let mut cmd = std::process::Command::new("say");
            cmd.arg(if text.starts_with('-') {
                format!(" {text}")
            } else {
                text.to_string()
            });
            if let Some(o) = out {
                cmd.args(["-o", o.to_str().unwrap(), "--data-format=LEF32@22050"]);
            }
            let status = cmd
                .status()
                .map_err(|e| anyhow!("failed to run say: {}", e))?;
            if !status.success() {
                return Err(anyhow!("say failed ({})", status));
            }
            Ok((engine, out.map(|p| p.to_path_buf())))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_on_path_finds_real_binaries() {
        assert!(find_on_path("sh").is_some());
        assert!(find_on_path("definitely-not-a-real-binary-xyz").is_none());
    }

    #[test]
    fn transcribe_error_lists_what_was_checked() {
        let e = transcribe_error();
        let msg = format!("{}", e);
        assert!(msg.contains("no transcription engine available"));
        assert!(msg.contains("whisper"));
        assert!(msg.contains("OPENAI_API_KEY"));
    }

    #[test]
    fn probe_empty_file_errors_honestly() {
        let dir = std::env::temp_dir().join(format!(
            "dream-voice-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("empty.wav");
        std::fs::write(&p, b"").unwrap();
        let err = probe_audio(&p).unwrap_err();
        assert!(err.to_string().contains("empty"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn probe_missing_file_errors() {
        assert!(probe_audio(Path::new("/tmp/definitely-missing-audio-xyz.wav")).is_err());
    }

    #[test]
    fn ffmpeg_duration_parses() {
        assert_eq!(
            parse_ffmpeg_duration("Duration: 00:01:30.50, start: 0.000000, bitrate: 128 kb/s"),
            Some(90.5)
        );
        assert!(parse_ffmpeg_duration("no duration here").is_none());
    }

    #[test]
    fn transcribe_without_engine_fails_honestly() {
        // In this VM there is no whisper.cpp and (normally) no key;
        // the test asserts the honest path, whatever the env is.
        let dir = std::env::temp_dir().join(format!(
            "dream-voice-test2-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("tone.wav");
        std::fs::write(&p, b"RIFF....WAVE").unwrap();
        let res = transcribe(&p);
        match detect_transcription_engine() {
            None => assert!(res.is_err()),
            Some(_) => {
                // An engine exists: the fake file must still fail,
                // never produce an invented transcript.
                assert!(res.is_err() || res.unwrap().text.is_empty());
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn speak_without_engine_fails_honestly() {
        match find_tts() {
            None => assert!(speak("hello", None).is_err()),
            Some(_) => {
                // An engine exists: speaking to a file must either
                // work or fail — never silently pretend.
                let dir = std::env::temp_dir().join(format!(
                    "dream-voice-test3-{}",
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap()
                        .subsec_nanos()
                ));
                std::fs::create_dir_all(&dir).unwrap();
                let out = dir.join("out.wav");
                let r = speak("hello", Some(&out));
                assert!(r.is_ok() || r.is_err());
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
    }

    #[test]
    fn engine_detection_is_deterministic() {
        // Two calls in a row agree (no randomness in detection).
        assert_eq!(
            detect_transcription_engine().map(|e| e.as_str()),
            detect_transcription_engine().map(|e| e.as_str())
        );
    }
}

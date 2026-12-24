# Hey Eva on Windows

## Run the portable build

1. Quit the other Holmbar copy from the tray so it releases its shortcuts.
   Unzip the voice build into a fresh writable folder. Keep `voice` next to
   `holmbar.exe`. Launch the executable from that folder.
2. In Windows Settings, allow microphone access for desktop apps and select
   the intended default input. In Holmbar Settings, check **Voice commands**.
   The switch defaults to on with a complete bundle. A saved off switch wins.
3. Say **“Hey Eva, open Calculator”**. Look for Listening, Processing and the
   result on the closed notch. Speak one request per wake. Ctrl+Alt+H resets
   the listener. A bare “open Calculator” after pressing it should do nothing.
4. Try **“Hey Eva, close Calculator”**. Close requests go to the app’s windows.
   The app decides whether to ask about unsaved work, minimize or exit.
5. Ask **“Hey Eva, what is a solar eclipse?”**. Questions use the first
   configured non-Ollama provider in Holmbar’s provider list, otherwise local
   Ollama. An answer requires a working model. An unavailable provider should
   show an error within about 15 seconds. You can still use local app commands.

A complete runtime needs `sherpa-onnx-c-api.dll`, `onnxruntime.dll`, and
`kws` and `asr` subfolders, each with `tokens.txt` and an encoder, decoder
and joiner ONNX model. Use the matching English Zipformer models and runtime
from the bundle. A DLL with a different C API layout can be incompatible.
Default lookup tries complete sets in `data\voice`, `voice`, then the older
`app\voice`. Explicit model paths remain available. Relative overrides resolve
beside the executable. Restart after installing files.

When the offline engine cannot load, manually enabled voice can use the
Windows list recognizer for app commands. Say “Hey Eva”, wait for Listening,
then speak the command. This fallback requires a Windows speech language and
has no free-form questions.

## What to check with a real microphone

- Try ten wakes each in a quiet room and with a fan and typing. Count Listening
  as a wake, count misses and note the actual app and action for every command.
  Keep a separate count for requests to repeat. Try a natural pause, no pause,
  fast speech, a soft voice, “um, can you open Notepad?” and “Chrome khol do”.
- Leave the assistant idle for ten minutes each with TV, music and conversation.
  Count false Listening states and unintended requests separately. Also try
  “Hey Steve”, “Eva” alone and app commands without a wake. Avoid sensitive
  conversations while testing with a remote provider.
- In an empty editor type disposable text and request close. Check its normal
  save prompt or session restore. Never use important work for this test.
- Disconnect and reconnect the microphone mid-request. Change the default input.
  Allow up to 30 seconds for retry or press the voice shortcut. Ask a question
  offline, then restore the connection and ask another.
- With another app focused, test Search, Screenshot and Voice shortcuts. Confirm
  the corresponding features are enabled and change any chord reported as taken.
  Test swapping two shortcuts. Turn off Voice commands and verify capture stops.

Keyword spotting and speech recognition are local. There is no speaker
identification. Another person or a recording saying the phrase can trigger
Eva. A local keyword hit must be followed by a wake transcript at the start
of the utterance. Stable final text, a bounded listening window and conservative
name matching reduce incorrect actions. Stability is a heuristic. An English
model can still make confident mistakes. Hinglish support covers a limited
set of app-command phrases and transliterations.

## Build and test without disturbing a running installation

Run from the project root with the Windows build tools and a matching voice
bundle in `app\voice`. Use the project environment from CLAUDE.md.

```powershell
cargo test --quiet
cargo test --quiet --features store --target-dir target/store
cargo test --quiet -- --ignored live_shortcuts_register voice_loopback
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\test-voice-window.ps1
cargo test --quiet replay_eva -- --ignored --nocapture
Remove-Item Env:HOLMBAR_FEED -ErrorAction SilentlyContinue
cargo build --release
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\portable.ps1 -VoiceDir app\voice -OutFile dist\Holmbar-Eva-portable-x64.zip
```

The shortcut check temporarily registers Ctrl+Alt+Shift+F17 through F19.
The close check launches a hidden disposable form and verifies its close
handler ran. The chat check uses a temporary loopback server with no keys.
To check a ZIP, extract it under a fresh temporary directory, copy the
default Rust test executable beside `holmbar.exe` and run the test executable
with `--ignored portable_voice_starts`. It loads both models without using
the microphone. Do not redistribute the test folder. Package only through
`portable.ps1`. Omitting `-VoiceDir` produces the small executable-only ZIP.

## Local speech replay

The optional replay uses two untracked synthetic fixtures in `.tmp`. Each
is headerless PCM, signed 16-bit little-endian mono at 16 kHz. `noise.pcm`
contains 16 seconds of fan and keyboard noise. `speech.pcm` contains twelve
four-second clips in the following order.

| Clip | Spoken text |
| --- | --- |
| 1 | Hey Eva, open Chrome. |
| 2 | Hey Eva, close Chrome. |
| 3 | Hey Eva, please open Calculator. |
| 4 | Hey Eva, um, can you open Notepad? |
| 5 | Hey Eva, close Calculator please. |
| 6 | Hey Eva, Chrome khol do. |
| 7 | Hey Eva, Chrome band karo. |
| 8 | Hey Eva, what is the capital of India? |
| 9 | Open Chrome. |
| 10 | Hey Steve, close Chrome. |
| 11 | Have you ever tried it? |
| 12 | Eva, can you come here? |

With replacement fixtures, adjust the silent intervals in the replay test.
The two pause cases splice the silence between the wake and request. Speed
changes also change pitch. Noise gain uses the RMS of the whole four-second
clip. Replay runs the local recognizers and a three-app test catalog. It
checks chat routing and exact question text without sending requests. No
application is launched or closed by replay. Results can vary with model
precision and hardware. These are development fixtures and were also used
for tuning. They cannot estimate accuracy for new speakers.

### Development replay results

The same 12 synthetic clips were used for every row. A wake means Eva reached
Listening. Command scores include missed wakes. A correct question requires
the expected text and route. The four negative clips produced zero wakes in
each condition. The standalone 16 seconds of fan and typing noise produced
no wake. No incorrect app action or unexpected chat route occurred in this run.

| Condition | Wakes | Misses | Correct app commands | Exact question |
| --- | ---: | ---: | ---: | ---: |
| Quiet | 8/8 | 0 | 5/7 | 1/1 |
| Fan and typing, +10 dB speech-to-noise ratio | 6/8 | 2 | 4/7 | 0/1 |
| Fan and typing, 0 dB | 1/8 | 7 | 0/7 | 0/1 |
| Pause removed | 7/8 | 1 | 5/7 | 1/1 |
| Two-second pause | 8/8 | 0 | 3/7 | 1/1 |
| 0.1× volume | 8/8 | 0 | 5/7 | 1/1 |
| 2× volume | 8/8 | 0 | 5/7 | 1/1 |
| 1.15× speed | 7/8 | 1 | 4/7 | 1/1 |
| 0.85× speed | 7/8 | 1 | 4/7 | 0/1 |

The quiet run asked for repetition on the hesitant Notepad request and
“Chrome band karo”. “Chrome khol do” succeeded in quiet and failed with
fan and typing. Test on your actual microphone before relying on these
phrases. The replay skips the Windows device, speaker acoustics, actual
desktop app catalog, live chat service and notch rendering.

# Hey Eva on Windows

## Optional setup

Choose **Settings → Voice** or skip the first-run offer with **Not now**.
Turn on Hey Eva or Dictation. If voice files are missing, choose **Download voice models** at the top of the page. The requested feature starts when verification finishes. The first-run model download enables Hey Eva. Use **Use** to switch between installed models. Pause leaves a partial
file for resume. After restart choose Download again to continue. Cancel
discards the current partial. Completed shared files stay available.
The managed library and license notices are in data/eva-v1. Disable Hey Eva and Dictation
before deleting the current model. Deleting a model never deletes an old
portable bundle. Uninstall can keep or remove the entire data directory.

Whisper Small is the default recommendation. The Whisper models are
multilingual Q5 variants with Hindi support. Parakeet V3 is int8 and has
no Hindi support. The memory figures are indicative system RAM budgets.
Eva commands use English recognition including Hinglish aliases. Dictation
uses automatic language detection on managed Whisper models. The managed
worker checks for speech with Silero before transcription.

Enable **Dictation** separately. Hey Eva can stay off. In that mode the
microphone opens only for a dictation. Click the shortcut field, press a
combination such as Ctrl+Alt+D, or press Escape to cancel. Focus a text field,
then hold the shortcut while speaking. In toggle mode press again to finish.
A phrase ends after 17 seconds. Changing the active window cancels insertion.
Avoid sensitive fields. Browser tabs and fields can share a native window.
Speech and dictation are local. Questions use the configured chat service.

### Verify the optional build on your microphone

1. Start from a fresh writable folder. Choose Not now and check that the
   microphone is idle. Reopen Settings, choose Voice, download Small and
   select Use. Wait for Listening for Hey Eva.
2. With an empty document, say “Hey Eva, open Notepad”, then “Hey Eva,
   Notepad band karo”. Check that a save prompt stays in control if one
   appears. Try ten times in quiet and again near a fan. Say “open Notepad”
   without the wake word and check that nothing happens.
3. Say “Hey Eva, what is the capital of India?” and check the notch with
   your existing provider. Try an ambiguous app name and cancel.
4. Turn on Dictation. In a blank document dictate “The meeting starts at eleven” in both modes.
   Try Hindi with a Whisper model. Switch apps halfway through and check
   that neither receives the text. Disable voice and check Windows mic use.
5. Switch to another model, then remove the unused one. Restart HolmBar
   and check the retained selection and your pet settings.

## Legacy portable builds

The following comparison test uses the older bundle with Test-Eva.cmd and both Whisper files. For the optional download build use the microphone checklist below or test directly from Settings.

### Compare the models on this microphone

Quit HolmBar from the tray. In the extracted folder double-click
`Test-Eva.cmd`. For each prompt click OK, wait one second and speak
naturally. Keep the room quiet. The test records for five seconds per
prompt and asks before recording. Cancel between clips to resume later.

| Phrase | Trials |
| --- | ---: |
| Hey Eva, open Chrome | 10 |
| Hey Eva, close Notepad | 10 |
| Hey Eva, Chrome band karo | 10 |
| Hey Eva, what is the capital of India? | 3 |

After recording, approve the local comparison. Leave it running until
the completion message appears. Turbo can take several minutes on a CPU.
`data\voice-tests\results.txt` gives one row per clip per model. It
shows filtered words, intent, selected app, result and extra decoding time.
Each phrase has a separate score. Count only direct matches toward 9/10.
A confirmation prompt needs an additional action. Zero milliseconds for
the original recognizer means there is no second decoding pass.

The harness checks intent and installed names, including for close requests.
It never opens an application, closes a window or calls chat. Verify actual
actions separately with disposable work, including any save prompts.
Check the app identity and use “Hey Eva, cancel” for any incorrect prompt.
Never send the data directory. To start a new recording set, move the
`voice-tests` folder to a secure local location or delete it.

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

### Matching and confirmation

Use the full name shown in the Windows Start menu, for example “Hey Eva,
open Visual Studio Code”. Try “Hey Eva, Calculator khol do” or “Hey Eva,
Calculator band karo”. Eva checks running windows for close requests and
also checks registered applications, Start menu shortcuts and app paths
for open requests. Unregistered portable programs may need a Start menu
shortcut. Some setup and system tools are excluded.

Clear commands with one matching app run immediately. If two apps match,
click the row showing the intended action and app. If Eva is unsure about
one app, click its action or Cancel. Spoken “Hey Eva, confirm” still works
for a single proposal. Choices expire after 15 seconds. A new request
replaces the old one. Eva checks the selected target again before acting.
Closing an app requests normal closure of its eligible windows. The app
may refuse or show a save dialog.

Turn on **Settings → Tabs → Voice diagnostics** to troubleshoot the bundled
recognizer. Say one test request at a time. Check `data/voice-debug.log`
beside the executable for wake verification, filtered speech, intent,
matched name and action result. Times are milliseconds since Windows startup.
An underscore hides unrecognized words. A missing wake line can indicate
that the phrase was missed. Questions and replies stay out of this file.
The file resets after about 256 KiB. Turn the switch off after testing.
Delete the file to erase old entries. Share only relevant lines after
checking the app names. Never send the full data directory.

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

With the synthetic fixtures available and Calculator closed, run
`cargo test --quiet -- --ignored desktop_voice_trace real_catalog_and_calculator --nocapture`.
The first test uses the real installed catalog without taking actions.
The second checks name resolution across the catalog, plays the Calculator
fixtures through local recognition in memory, launches Windows Calculator
and verifies the new window closes. It refuses to proceed if an existing
Calculator window is detected.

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

### Building with optional voice

Run these from the repository root using Visual Studio C++ build tools and CMake.

    ./scripts/build-desktop.ps1
    ./scripts/portable.ps1

The build script checks the source hashes and builds a static CPU helper.
The executable embeds it. Managed voice requires x64 AVX2, FMA and F16C.
The legacy bundle continues to support its original recognizer.
The optional portable package contains the executable alone.

### Legacy bundle

In the legacy app/voice/whisper directory keep the existing eva-whisper.exe,
the upstream MIT licenses as `whisper-cpp-license.txt` and
`whisper-model-license.txt`, and two multilingual files from
`ggerganov/whisper.cpp`. The tested model SHA-256 digests are

- `ggml-small-q5_1.bin` — `ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb`
- `ggml-large-v3-turbo-q5_0.bin` — `394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2`

Use the portable packaging command above. The worker keeps one model loaded
and uses anonymous pipes. It has no network endpoint. The normal build uses
small. Turbo is available in the comparison tool. A continuous utterance
may include overlapping wake audio so the first command word survives.
A pause allows the recognizer to cut the wake phrase before decoding.
Only a verified request may be routed. The original local engine supplies
the endpoint and a second intent check. Confidence is a heuristic based on
token scores and agreement. Keep the old model set in place.

### Whisper development measurements

These Windows x64 CPU measurements use synthetic fixtures. No results
from the owner's microphone were available during development.

| Test | Small Q5_1 | Large-v3-turbo Q5_0 |
| --- | ---: | ---: |
| Raw commands with the expected meaning before spelling repair | 6/7 | 6/7 |
| Median worker time across eight pre-cut clips | 2.03 s | 13.70 s |
| Peak worker working set | 375 MiB | 762 MiB |

The worker measurements exclude HolmBar itself and endpoint detection.
Other build and test jobs ran during some measurements, so timings vary.
The shorter encoder window lost words and caused repetitions in a turbo
sample. The packaged worker uses the normal encoder context.

On the final integrated 30 ms replay against the installed names, the
original recognizer produced two direct routes and five confirmations.
Small produced five direct routes, one confirmation and one repeat. Both
routed the question correctly. Small added a median 2.65 seconds after
endpoint detection on this run. “Chrome band karo” routed directly.
“Chrome khol do” needed a repeat. The separate live Calculator test used
the small model and verified a real window opened and closed. No other
applications were launched or closed for this comparison.

### Earlier development replay results before Whisper

In a separate test I prefixed each clip with three seconds of silence,
fed 30 ms packets and matched against the installed Windows catalog. The
previous build matched 3 of 7 app requests. Two missed the wake and two
were rejected after transcription. The offset detector recovered both
missed wakes. The new local matcher gave two direct matches and five
correct confirmation prompts. The question went to chat and none of the
four negative clips woke Eva. The real Calculator open and close were
verified separately. I did not authorize the other proposed actions.

The catalog contained 227 entries. Previously 207 normalized display names
resolved directly to their own entry. With exact display names taking
priority, 222 resolved directly and five required confirmation. These counts
measure text lookup, not how often the microphone will recognize a name.

The table below uses the same recordings and the three-app fixture catalog
with 40 ms frames. A direct match needs no confirmation. A proposal means
the correct action and app were identified for review. It does not count
as execution. Scores include missed wakes. A correct question requires
the expected text and route. The four negative clips produced zero wakes
in each condition. The separate 16 seconds of fan and typing noise produced
no wake. No wrong app selection or unexpected chat route occurred in this run.

| Condition | Wakes | Misses | Direct | Proposed | Exact question |
| --- | ---: | ---: | ---: | ---: | ---: |
| Quiet | 8/8 | 0 | 2/7 | 4/7 | 1/1 |
| Fan and typing, +10 dB speech-to-noise ratio | 6/8 | 2 | 2/7 | 3/7 | 0/1 |
| Fan and typing, 0 dB | 2/8 | 6 | 0/7 | 0/7 | 0/1 |
| Pause removed | 8/8 | 0 | 2/7 | 4/7 | 1/1 |
| Two-second pause | 8/8 | 0 | 0/7 | 5/7 | 1/1 |
| 0.1× volume | 8/8 | 0 | 2/7 | 4/7 | 1/1 |
| 2× volume | 8/8 | 0 | 2/7 | 4/7 | 1/1 |
| 1.15× speed | 8/8 | 0 | 1/7 | 4/7 | 1/1 |
| 0.85× speed | 7/8 | 1 | 2/7 | 3/7 | 0/1 |

Both speech tests use a small tuning set. Neither tests a physical
microphone, live chat provider, spoken confirmation round or notch rendering.
The local provider test simulates a timeout, a refused connection, a server
error, a malformed reply and a successful answer.

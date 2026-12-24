<div align="center">

<img src="package/content/Assets/logo.png" width="88" alt="Holmbar's logo">

# Holmbar

**A small floating island and a glass dock for Windows 11, with AI chat that runs on your own keys. One small file, written in Rust.**

[![Latest release](https://img.shields.io/github/v/release/AkkhileshCod3s/Holmbar)](https://github.com/AkkhileshCod3s/Holmbar/releases/latest)
[![Licence: MIT](https://img.shields.io/badge/licence-MIT-blue)](LICENSE)
![Windows 11](https://img.shields.io/badge/Windows-11-0078D4)

### [⬇ Download Holmbar-Setup.exe](https://github.com/AkkhileshCod3s/Holmbar/releases/latest/download/Holmbar-Setup.exe)

Free, open source, and no account needed.

![The closed island](docs/pictures/closed.png)

</div>

Holmbar sits at the top of your screen as a small pill with the time. Point at
it and it opens: music, search, clipboard history, notes, reminders, quick
settings, AI chat and more. If you like, it also replaces the taskbar with a
glass dock.

- **Light.** One small file of a few MB, with next to no processor time while
  you work.
- **Private.** No account and no tracking. What it keeps stays in one folder on
  your PC, and your AI keys are encrypted there.
- **Out of the way.** It hides for games and fullscreen videos, and shrinks to
  a thin line over maximised windows. It can also hide completely until you
  point at it, which is good for OLED screens.

## Contents

[Install](#install) · [The island](#the-island) · [Voice](#voice) · [AI chat](#ai-chat) ·
[The dock](#the-dock) · [File preview](#file-preview) · [Updates](#updates) ·
[Uninstall](#uninstall) · [What goes online](#what-goes-online) ·
[Your data](#your-data) · [Questions](#questions) ·
[Build it yourself](#build-it-yourself) · [Contributing](#contributing) ·
[Licence](#licence)

## Install

You need Windows 11.

### With the setup file

1. Download
   [Holmbar-Setup.exe](https://github.com/AkkhileshCod3s/Holmbar/releases/latest/download/Holmbar-Setup.exe)
   and open it.
2. Windows may say "Windows protected your PC", because the file isn't signed
   with a paid certificate. Click **More info**, then **Run anyway**.
3. Choose a folder if you want another one, and click **Install**.
4. Windows asks for permission once. Say **Yes** if you want notifications in
   the island. With **No**, everything else still works, and you can allow it
   later in the Notifications tab.

That's all. Holmbar starts right away, and again each time you sign in. You
can switch that off in Settings.

<details>
<summary><b>What is that one permission for?</b></summary>

Windows lets an app read notifications only if the app belongs to a *package*,
and takes a package only if it trusts the certificate that signed it. Holmbar
carries a tiny package with its own certificate. Adding the certificate to this
PC's "Trusted People" needs an administrator's Yes. Uninstalling takes both
away again.

</details>

On PCs with **Smart App Control** switched on, Windows may block the setup
altogether, as it does with most small unsigned apps.

### Portable, without installing

Download
[Holmbar-portable-x64.zip](https://github.com/AkkhileshCod3s/Holmbar/releases/latest/download/Holmbar-portable-x64.zip),
unzip it anywhere and open `holmbar.exe` inside. It is the same app: its
settings stay in a `data` folder beside it, and updates replace it where it is.

## The island

Point at the pill to open it. Right-click Holmbar's icon near the clock for
Settings. Every tab can be switched on or off there. Holmbar speaks 13
languages: English, Deutsch, Español, Français, हिन्दी, 日本語, 한국어, Português
(Brasil), Русский, Türkçe, Tiếng Việt, 简体中文 and עברית. It follows Windows, or pick one
in **Settings, General**.

| | |
|---|---|
| **Music**: whatever plays on your PC, with a seek bar, volume and, if you like, synced lyrics. The closed island can show the time beside the music.<br>![Music](docs/pictures/music.png) | **Search** (Alt+Space): apps, settings and files. With nothing typed, the last 10 things you opened.<br>![Search](docs/pictures/search.png) |
| **AI**: chat with the model you choose, using your own API key, and open ChatGPT, Claude, Gemini and others in your browser with one click. [More below.](#ai-chat)<br>![AI](docs/pictures/ai.png) | **Calendar**: the month, and reminders. Write "call mum 6pm", and the island tells you then.<br>![Calendar](docs/pictures/calendar.png) |
| **Notes**: write something down. It is saved by itself.<br>![Notes](docs/pictures/notes.png) | **File shelf**: drop files on the island, go to another folder or app, and drag them out again.<br>![File shelf](docs/pictures/shelf.png) |
| **Widgets**: weather, your drives and a timer.<br>![Widgets](docs/pictures/widgets.png) | **Wallpapers**: sections such as Calm, Nature and Space, cut to your screen. "Daily" brings a new one every day.<br>![Wallpapers](docs/pictures/wallpapers.png) |
| **Tools**: screenshots, and files into other formats.<br>![Tools](docs/pictures/tools.png) | **Task Manager**: what your PC is doing, and an ✕ to end an app.<br>![Task Manager](docs/pictures/taskmgr.png) |
| **Screen time**: how long you used each app, today and in the last 7 days.<br>![Screen time](docs/pictures/screentime.png) | **Clipboard**: what you copied, to paste, pin, search or drag out.<br>![Clipboard](docs/pictures/clipboard.png) |
| **Notifications**: the same ones as in Windows' notification centre. A small count on the closed island says how many are new; click one to open its app, or swipe it aside.<br>![Notifications](docs/pictures/notifications.png) | **Quick Controls**: volume, brightness, Wi-Fi, Bluetooth, night light and more.<br>![Quick Controls](docs/pictures/controls.png) |

**Todo**: tasks to tick off. Write "pay rent friday" and it gets that day; overdue ones turn red, and done ones fold away under "3 done".

**Popups**: volume, brightness, microphone, Caps Lock, Bluetooth devices,
reminders and new notifications show in the island for a moment. A Wi-Fi
network joined or left, and a Bluetooth device going away, can too: both are
off at first, in **Settings, Popups**.

**Colours**: in **Settings, Appearance** there are several sets. "Wallpaper"
takes its colour from your desktop picture and changes with it. **Windows accent
colour** uses the one you picked in Windows, and **Opacity** sets how much of
what is behind shows through the island and the dock.

**When nothing is playing**, the closed island can show a clock, a thin line, an
empty pill, or nothing at all until you point at it (**Hidden**, good for OLED
screens). That is in **Settings** too.

**Drives** in Widgets open in File Explorer with a click.

*The pictures are drawn by the app itself with made-up content.*

### Keys

| Key | What it does |
|---|---|
| Alt+Space | Search. Enter opens, Ctrl+Enter shows the file's folder, Esc closes |
| Ctrl+Print Screen | Screenshot: drag over an area or click a window; Enter takes the whole screen, Esc nothing |
| Space on a file in Explorer | Preview |
| Win+1 to Win+9 | The dock's apps, while the dock is on |

Search and screenshots can have other keys, or none, in Settings. Alt+Space
normally opens a window's menu; that comes back when you pick another key.

### Reminders

Type what and when into the box in the Calendar tab, and press Enter. While you
type, the line above says what was understood.

| You write | You are told |
|---|---|
| call mum 6pm | today at 18:00, or on the day you picked in the calendar |
| dentist tomorrow 9:30 | tomorrow at 9:30 |
| report friday 10am | next Friday at 10:00 |
| tea in 5 min | five minutes from now |

Days with a reminder have a dot. If the island is hidden at that time, for
example behind a game, you hear the sound and see the reminder afterwards. If
the PC was off, you see it at the next start.

### Your calendars

The Calendar tab can show the events of Google Calendar, Outlook or Todoist
too, each calendar with a colour of its own. In **Settings, Calendar**, pick
where your calendar is, follow the three steps to copy its secret link, and
press **Paste link**: Holmbar checks it at once and says how many events it
found. There is no sign-in, and Holmbar only reads the calendar, every half
hour. Ten minutes before an event, the island says so; that can be switched
off on the same page.

### The file shelf

Hold the files over the pill until it opens, and drop them on "Keep on the
shelf". They stay where they are; the shelf only remembers them. The switch at
the top says what dragging out does:

- **Copy**: like copy and paste. The original stays, and the file stays on the
  shelf for the next place.
- **Move**: like cut and paste. The file goes to the new folder and leaves the
  shelf.

### Convert files

Open the Tools tab and choose files, or drag files onto the island and drop them
on "Convert". The new file goes next
to the original, which is never changed or overwritten.

| From | Into |
| --- | --- |
| Pictures | PNG, JPG, TIFF, BMP, or one PDF of several |
| Sound | MP3, M4A, WAV, FLAC |
| Video | MP4, a smaller MP4, or just the sound |
| PDF | Word, text, a picture of each page |
| Word, RTF, ODT, text | PDF, Word, text, RTF, pictures |
| Excel, ODS, CSV | PDF, Excel, CSV (a file for each sheet) |
| PowerPoint, ODP | PDF, PowerPoint, pictures |

Documents need Microsoft Office or LibreOffice (free) on the PC. Pictures,
sound, video and PDF pages need nothing. Everything happens on your PC. Files
with a password, and videos Windows can't play, can't be converted.

### Quick Controls

A click on a tile switches it. The **›** opens a page inside the island: Wi-Fi
networks, Bluetooth devices, accessibility, projecting and casting. Scroll over
the tiles for the second page. What your PC doesn't have, such as Wi-Fi on a
desktop with a cable, is grey and comes last.

## Voice

The Whisper portable includes local speech models and a guided microphone
test. Quit the tray app and run `Test-Eva.cmd` to compare the original
recognizer with Whisper small and large-v3-turbo. This optional test saves
recordings locally. See [test instructions and privacy](docs/voice.md).

Extract the entire voice-enabled portable ZIP and open `holmbar.exe`. With a
complete `voice` folder, **Voice commands** starts on by default. An existing
off setting is respected. Allow Windows microphone access for desktop apps.

Say **“Hey Eva, open Calculator”** or **“Hey Eva, close Calculator”**. You can
also pause after the wake phrase. Apps get a normal close request and can ask
you to save. Ctrl+Alt+H restarts listening and still requires “Hey Eva”.

For a question like **“Hey Eva, what is a solar eclipse?”**, the notch shows
the reply from the first configured chat provider in Holmbar’s list, with
local Ollama as the default if none are configured. Speech recognition runs
locally. Only the text of a recognized non-app request goes to chat. Recognition
can make mistakes, especially with other voices nearby. Switch Voice commands
off in Settings to release the microphone. See the [voice guide](docs/voice.md)
for compatibility, limitations and tests.

## AI chat

Chat with an AI model from inside the island, using **your own API key**.
Holmbar has no server and no subscription: your messages go straight from your
PC to the service you picked, and that service bills you, not Holmbar.

<!-- Add a picture here once you have one: ![Chat](docs/pictures/chat.png) -->

### Set it up

1. Get an API key from a provider (see the list below).
2. Open **Settings, AI providers**. Paste the key, check the **model name**, and
   click **Save**.
3. Open the island, go to the **AI** tab and click **Chat**.
4. Pick a provider at the top, type, and press **Enter** to send
   (**Shift+Enter** for a new line). **New chat** starts again.

You can save keys for several providers and switch between them in the chat.

| Provider | Key needed | Notes |
|---|---|---|
| OpenAI | yes | |
| Anthropic | yes | |
| Google Gemini | yes | |
| OpenRouter | yes | One key for many models |
| Groq | yes | Has a free tier |
| DeepSeek | yes | |
| Mistral | yes | |
| Ollama | no | Runs on your own PC, works offline. Start Ollama first |
| Custom | yes | Any service that works like OpenAI's: give it a name, its address, a key and a model |

Model names change often, so the model is a box you can edit: type the name
exactly as your provider lists it.

### Your keys and your chats

- Keys are stored on your PC, encrypted so that only your Windows account can
  read them. They are shown only as their last four characters, and are never
  written to the settings file or to any log.
- A chat is kept only while the island is open. Nothing is saved to disk.
- Only the conversation and the model name are sent, and only when you press
  Enter.
- Use **Remove** next to a provider in Settings to delete its key from your PC.
  If you ever pasted a key somewhere by mistake, also delete it on the provider's
  website.

## The dock

![The dock](docs/pictures/dock.png)

Off at first. Switch it on in **Settings, Taskbar**, and it takes the place of
Windows' taskbar:

- your pinned apps, running apps, and live previews of their windows
- tray icons (on the main screen or on every one), battery, microphone, and a
  clock if you want one
- unread notifications counted on the apps
- at the bottom, top, left or right, on one screen or all
- hanging from the edge like the island, or floating
- hidden while a window is maximised, always, or never

With **Tray icons** set to **Main screen**, only the date and time follow
the apps on other docks. Choose **Every screen** for all system controls.

Drag apps to reorder them. Drop a file on an app to open it there.
Right-click the Start button for Windows' quick links menu (as Win+X), and an
app for its Jump List (recent items and tasks), plus **End task** when it is on in Windows' settings. To get
Windows' own taskbar back, right-click the dock or Holmbar's tray icon.
Right-clicking the dock also gives Windows' Task Manager, Settings, Pause
notch, Restart and Quit,
so the tray icon can be switched off in **Settings, General** while the dock
is on; with the dock off the icon stays, since it is then the way to Settings
and Quit. If Holmbar
ever stops unexpectedly, Windows' taskbar comes back by itself.

## File preview

Select a file in Explorer or on the desktop and press **Space**. The arrow keys
go on to the next file; Space or Esc closes it. Pictures and text always work;
other files, such as PDF and Office ones, work when Windows has a preview for
them. A folder lists what it holds: click an item to look at it, double-click to
open it.

## Updates

Holmbar looks for a new version here on GitHub every ten minutes. When there is
one, an **Update** button shows in the island. One click puts it in place, and
your settings stay. Nothing is installed without that click, and only updates
signed with this project's own key are accepted.

To look right now: **Settings, Data & about**. To switch it off: **Settings,
General**.

## Uninstall

**Windows Settings, Apps, Installed apps, Holmbar, Uninstall.** You can keep
your settings and history, or delete them too.

## What goes online

Only this. There is no account and no tracking, and nothing about you or your
files is sent.

| Service | When | What it gets |
|---|---|---|
| GitHub | every ten minutes, with "Look for updates" on | a request for the newest version |
| Open-Meteo | in the Widgets tab, once you typed a place | that place |
| Wallhaven, Picsum, Bing | in the Wallpapers tab, and once a day with "Daily" on | the section you look at |
| LRCLIB | while music plays, with "Synced lyrics" on (off at first) | the song's title and artist |
| Your calendar's service (Google Calendar, Outlook, Todoist) | every half hour, once you pasted its link in Settings, Calendar | a request for that calendar, by its link |
| Google | only when you pick "Search the web for …" | the words you typed |
| The AI provider you chose | when you send a chat message or Eva recognizes a non-app request | the conversation or spoken question as text, and the model name |

As with any website, these services see your internet address. The whole
[privacy page](PRIVACY.md) is short, too.

## Your data

Everything is in the `data` folder next to `holmbar.exe`. Unless you chose
another folder, that is `%LOCALAPPDATA%\Programs\Holmbar\data`.

| What | Where |
|---|---|
| Settings | `config.toml` |
| Clipboard history (at most 200 items; pictures at most 200 MB) | `clipboard\` |
| Screenshots, until you delete them | `screenshots\` |
| Wallpapers you picked, and a copy of your own one | `wallpapers\` |
| The last things opened from Search | `search.json` |
| Notes | `notes.json` |
| Reminders, until a week after their time | `reminders.json` |
| The links of the calendars you follow, always encrypted (their events are not kept) | `calendars.json` |
| Your AI keys and model names, always encrypted | `ai-keys.json` |
| Where the files on the shelf are, not the files themselves | `shelf.json` |
| How long each app was in front and in the background, for at most 14 days | `screentime.json` |

Copies from password managers are encrypted, so only your Windows account can
read them. You can also leave them out, in Settings.

**Screen time** never leaves your PC. It counts only names of apps and minutes,
not what you do in them. "Background" is how long an app ran behind another one,
also in the tray, while you were at the PC; it counts for apps you have opened in
the last days, and isn't part of the total. To stop it, switch the tab off in **Settings, Tabs**; the
bin in the tab deletes what was counted.

## Questions

**I see every notification twice.** Windows still shows its own banner. Turn
off "Show notification banners" in Windows Settings, System, Notifications.

**A song doesn't show up.** The app that plays it must appear in Windows' own
media controls. Browsers, Spotify and most players do.

**AI chat says "That key was refused."** The key is wrong, has expired, or has
a stray space. Paste it again in **Settings, AI providers**.

**AI chat says "That model wasn't found."** The model name doesn't match your
provider's list. Copy it exactly from their website.

**AI chat says "Too many requests".** You hit your provider's limit. Wait a
minute, or check your plan.

**Ollama doesn't answer.** Make sure Ollama is running, and that you have
downloaded the model you named.

**Something is wrong.**
[Open an issue](https://github.com/AkkhileshCod3s/Holmbar/issues) and say what
you did, what happened, and your Windows version.

## Build it yourself

You need [Rust](https://rustup.rs) with the Visual Studio C++ build tools.

```powershell
git clone https://github.com/AkkhileshCod3s/Holmbar
cd Holmbar
cargo test
cargo build --release
```

`target\release\holmbar.exe` is the app. Renamed to `Holmbar-Setup.exe`
it is the setup. How the code is put together and how releases are made is in
[CLAUDE.md](CLAUDE.md), for people as well as for coding agents.

## Contributing

Want to help? Thank you! Here is how it works:

1. Pick an [open issue](https://github.com/AkkhileshCod3s/Holmbar/issues), or
   open one first if yours isn't there.
2. Open a pull request that names it (`Fixes #123`). It gets checked and tested.
3. **Keep it small: one fix or one feature per pull request.** Small ones are
   checked and merged much sooner.
4. Fill in the pull request template.

## Licence

[MIT](LICENSE). Built on open-source work by Rover1218 (MIT licence).

The logos in `res/brands` belong to their owners and are only used to point to
their services; see [res/brands/LICENSE.txt](res/brands/LICENSE.txt). Holmbar
has nothing to do with Microsoft, Apple or any of the services it links to.
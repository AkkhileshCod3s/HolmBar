<p align="center">
  <img src="docs/brand/logo-master.png" width="104" alt="HolmBar robot mascot">
</p>

# HolmBar for Windows 11

HolmBar puts a small, expandable notch at the edge of your desktop. Hover to control music, find a file, check your calendar or ask a question. Add a dock, a pair of eyes or a pet if you want them. Voice is optional.

**[Windows x64 releases](https://github.com/AkkhileshCod3s/Holmbar/releases/latest)** · [Setup](#get-started) · [Screenshots](#inside-the-notch) · [Voice](#hey-eva-and-dictation) · [Shortcuts](#shortcuts) · [Build](#build-from-source)

<!-- ![HolmBar demonstration with music, a calendar, the file shelf and dock](docs/pictures/film.webp) -->

*The screenshots use HolmBar’s Windows renderer with sample content. This guide describes the source tree. Published releases may differ.*

## Get started

1. Choose **Holmbar-Setup.exe** from Releases for a per-user installation. For a portable copy, extract **Holmbar-portable-x64.zip** into a writable folder and run `Holmbar/holmbar.exe`.
2. Right-click the tray icon and open **Settings**. Choose a language and startup preference under **General**. Use **Tabs** to decide what appears when the notch opens.
3. If you want Windows notifications in the notch, review the optional permission request. Registering the notification package requires administrator approval for its certificate. You can skip this and continue using the other features.

Windows may flag unsigned desktop builds. Check the source of your download before running it.

| Setup | Uninstall |
| --- | --- |
| ![Installation folder and options](docs/pictures/setup.png) | ![Uninstall with optional history removal](docs/pictures/uninstall.png) |

## Make it yours

In **Settings → Appearance**, choose **White** or **Black** for Settings and uninstall. The mascot switches contrast automatically. The notch and dock have separate appearance controls, including wallpaper colours, Windows accent, shape, size and opacity.

| White · clock on the right | Black · clock on the taskbar |
| --- | --- |
| ![Light settings with the clock beside the eyes](docs/pictures/appearance-white.png) | ![Dark settings with Time position set to Off](docs/pictures/appearance-black.png) |

- **Eyes** follow your pointer and blink at varied intervals. Pick white, blue, green, yellow, orange, pink-red or purple. With eyes enabled, **Time position** offers **Left**, **Right** and **Off**. Off keeps the time on the taskbar. Switching eyes off restores your usual clock settings.
- **Pets** can live on the notch, the taskbar or both. Choose a cat, dog, monkey, wolf, panda, bear, chicken, duck, cow, rabbit, fox, penguin or frog. Preview each animation, select a coat and adjust count, size and speed. Pets make room for voice responses.
- **Behaviour and popups** control opening and closing delays, idle appearance and alerts for sound, brightness, microphone, Caps Lock, Bluetooth, Wi-Fi, reminders and notifications. Idle styles include a clock, a line, an empty pill and a hidden notch.

| Pet gallery | Voice setup |
| --- | --- |
| ![Animated pet selection and size controls](docs/pictures/pets.png) | ![Local speech models and dictation shortcut](docs/pictures/voice.png) |

## Inside the notch

| Everyday controls | Workspace tools |
| --- | --- |
| **Music**<br>Seek, change volume and follow synced lyrics while a track plays.<br>![Music](docs/pictures/music.png) | **Search**<br>Find apps, files and Windows settings or reopen a recent result.<br>![Search](docs/pictures/search.png) |
| **AI**<br>Chat with your chosen model or open an AI service in your browser.<br>![AI conversation](docs/pictures/ai-chat.png) | **Calendar**<br>Browse events, switch months and schedule reminders in everyday language.<br>![Calendar](docs/pictures/calendar.png) |
| **Notes**<br>Jot down an idea. HolmBar saves edits automatically.<br>![Notes](docs/pictures/notes.png) | **File shelf**<br>Stage files for another window, then drag them out to copy or move them.<br>![File shelf](docs/pictures/shelf.png) |
| **Widgets**<br>Check local weather, inspect drives or start a countdown.<br>![Widgets](docs/pictures/widgets.png) | **Wallpapers**<br>Explore curated collections or enable a new background each day.<br>![Wallpapers](docs/pictures/wallpapers.png) |
| **Tools**<br>Capture a window or region and convert files locally.<br>![Tools](docs/pictures/tools.png) | **Task Manager**<br>Review resource use and end a process when necessary.<br>![Task Manager](docs/pictures/taskmgr.png) |
| **Screen time**<br>Compare today’s app usage with the past seven days.<br>![Screen time](docs/pictures/screentime.png) | **Clipboard**<br>Search, pin, paste or drag recent clipboard items.<br>![Clipboard](docs/pictures/clipboard.png) |
| **Notifications**<br>Open an app from an alert, swipe to dismiss or mute a source.<br>![Notifications](docs/pictures/notifications.png) | **Quick Controls**<br>Adjust brightness, sound, Wi-Fi, Bluetooth and night light.<br>![Quick Controls](docs/pictures/controls.png) |
| **AI shortcuts**<br>Launch a service in your browser or choose Chat to stay in the notch.<br>![AI shortcuts](docs/pictures/ai.png) | **Todo**<br>Type “pay rent Friday” to set a due date. Overdue tasks appear in red and completed items collapse into a list.<br>![Todo list](docs/pictures/todo.png) |

### Shortcuts

| Default | Action |
| --- | --- |
| Alt + Space | Search apps, files and settings. Enter opens a result. Ctrl + Enter reveals its folder. |
| Ctrl + Print Screen | Drag a region or click a window. Enter captures the screen. Esc cancels. |
| Space in Explorer or on the desktop | Preview a selected file. Use the arrow keys to browse. |
| Win + 1 through 9 | Activate a dock app when the dock is enabled. |
| Ctrl + Alt + D | Dictate into the focused app when dictation is enabled. |
| Ctrl + Alt + H | Restart Eva’s listener. The wake phrase is still required. |

### Everyday workflows

**Move files between apps.** Hold a selection over the notch, then drop it on the file shelf. The shelf remembers paths. Choose Copy to leave originals in place or Move to transfer them when dragged out.

**Plan your day.** Type “tea in 5 min” or “dentist tomorrow 9:30” in Calendar. Connect read-only Google Calendar, Outlook or Todoist feeds in Settings. Treat the private calendar links like passwords. Open Widgets to start a timer, check the weather or open a drive in Explorer.

**Use Quick Controls.** Click a tile to toggle it, open its arrow for more options or scroll to the next page. Available controls depend on your hardware and include networks, Bluetooth devices, accessibility, projection and casting.

<details>
<summary>Local file conversion formats</summary>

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

</details>

## Hey Eva and dictation

Open **Settings → Voice** and download a speech model. You can pause, resume, retry or cancel a transfer, switch models and remove unused downloads. Existing compatible bundled voice files can also be used.

| Local model | Language guidance |
| --- | --- |
| Whisper Small | Recommended starting point. Supports Hindi and English. |
| Whisper Medium, Turbo and Large v3 | Multilingual options, including Hindi. Check the memory and download estimates before choosing. |
| Parakeet V3 | Supports English and other European languages. No Hindi support. |

For Hinglish, start with a multilingual Whisper model. Results depend on the microphone, accent, background noise and PC. Wake detection, silence detection and transcription run locally.

- Enable **Hey Eva** and try “Hey Eva, open Chrome” or “Hey Eva, Chrome band karo”. Eva checks installed apps and aliases. If two candidates appear, click the one you mean. Closing requests a normal window close so the app can prompt you to save.
- Try “Hey Eva, explain why the sky is blue”. The recognised question goes to your configured chat provider as text. The answer appears on the notch.
- Enable **Dictation**, choose an available shortcut and put the cursor in a text field. Hold the shortcut while speaking or choose toggle mode and press again to finish. No wake phrase is needed. Use phrases of up to 17 seconds.

## AI chat

Choose a provider under **Settings → AI providers**, enter its model name and save the credentials it needs. Open the AI tab to chat or use a shortcut to open a service in your browser.

HolmBar supports OpenAI, Anthropic, Google Gemini, OpenRouter, Groq, DeepSeek, Mistral, Ollama and custom OpenAI-compatible endpoints. For local chat, start Ollama and choose an installed model. Hosted providers may charge for use.

Keys are encrypted for your Windows account. **Remove** deletes a saved key locally. Revoke exposed credentials with the provider. Chat messages and recognised questions can contain private chnaginformation, so check which provider is selected before sending them.

## The dock

![Dock with a magnified music app, running apps, system indicators and clock](docs/pictures/dock.png)

Turn on **Settings → Taskbar** to replace the Windows taskbar. Choose the edge, monitors, fitted or full width, floating or attached shape, icon size, zoom and automatic hiding. Show tray icons, network speed, battery, microphone, language, clock and unread badges where you need them.

Drag apps to reorder them, hover for window previews, drop a file onto an app to open it or right-click for its Jump List. Right-click Start for Windows quick links. The dock menu can restore the Windows taskbar, pause the notch or quit HolmBar.

## Updates and removal

**Settings → Data & about** checks for updates and opens the data folder. Automatic checks can be turned off in General. The desktop updater verifies signed releases and keeps settings and downloaded models.

To uninstall, open **Windows Settings → Apps → Installed apps → HolmBar**. Review the option to delete settings and history before confirming. For a portable copy, quit HolmBar and back up any data you want before removing its folder.

## Privacy and storage

The desktop build keeps its `data` folder beside `holmbar.exe`. It may contain settings, clipboard items, screenshots, notes, reminders, search history, file paths, wallpapers, screen-time records and encrypted credentials. Keep it out of shared archives and source control. You can exclude apps from clipboard capture, mute notifications and turn off screen-time collection.

| Feature | Network use |
| --- | --- |
| Updates and voice setup | Release checks and downloads of selected models and runtime files |
| Chat and spoken questions | Conversation or question text and model name sent to the selected provider |
| Synced lyrics | Song title and artist sent to LRCLIB when enabled |
| Weather and wallpapers | Place name sent to Open-Meteo and wallpaper requests to image providers |
| Calendar feeds | Periodic requests to subscribed calendar URLs |
| Web search | Selected search terms sent to Google |

See the [privacy policy](PRIVACY.md) for more detail.

## Build from source

Use Windows 11 x64, the Rust MSVC toolchain, Visual Studio C++ Build Tools, the Windows SDK and CMake. From the repository root, run the following in PowerShell.

```powershell
cargo test
.\scripts\build-desktop.ps1
.\scripts\portable.ps1
```

The desktop build prepares the speech helper and produces `target/release/holmbar.exe`. A copy named `Holmbar-Setup.exe` runs as the installer. The portable script creates `dist/Holmbar-portable-x64.zip`. See the [development guide](CLAUDE.md) for architecture and build details.

## Contributing

When reporting a problem, include the Windows build, monitor scaling, HolmBar version, steps to reproduce and expected result. Redact personal details from screenshots. Never attach credentials, private calendar links or a live data folder.

## Licence and credits

HolmBar is distributed under the [MIT licence](LICENSE) and builds on MIT-licensed work by Rover1218. Third-party service marks belong to their owners. See [brand credits](res/brands/LICENSE.txt).

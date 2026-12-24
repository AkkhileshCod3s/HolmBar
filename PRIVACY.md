# Privacy

Last changed: 24 December 2026. This is for Holmbar from the Microsoft Store
and from GitHub.

**In short:** Holmbar has no account, no advertising and no tracking. Its
maker, Rover1218, receives nothing about you. What the app keeps stays on your
PC.

## What the app uses on your PC

| What | What for | Kept |
|---|---|---|
| What you copy | the clipboard history | at most 200 items unless you choose another number, until you delete them |
| Your notifications, if Windows gives it access | to show them in the island | not saved |
| The microphone with Voice commands on (the default with a complete voice bundle) | to detect “Hey Eva” and recognize speech on this PC | a rolling two seconds in memory for wake verification, then temporary recognition buffers. Normal listening never saves or uploads audio. The optional local recording test is described below. Optional Voice diagnostics records filtered command words, matched app names and results locally |
| Which app is in front and which run behind it | screen time: names of apps and minutes | at most 14 days |
| Wi-Fi networks nearby, when you open their list | to show and join them. Windows counts this as your location and asks you first | not saved |
| What plays on your PC | the music tab | not saved |
| Notes and reminders you write | to show them and remind you | until you delete them; reminders until a week after their time |
| The link of each calendar you follow | to show its events | until you remove it, always encrypted for your Windows account; the events are not saved |
| Your AI chat keys, if you add any | to send messages to the provider you chose | until you remove them, always encrypted for your Windows account; chat history is kept in memory only |
| Files you put on the shelf | to drag them out again | only where they are, not the files |
| Screenshots you take, wallpapers you pick | to show and use them | until you delete them |
| The last things you opened from Search | to offer them again | the last 10 |

All of it is in the app's own data folder on your PC, and so are your settings,
with the place you typed for the weather.

In the copy from the Microsoft Store, text that is kept (clipboard, notes,
reminders, screen time, the shelf and Search) is encrypted for your Windows
account. Copies from password managers are left out unless you switch them on.
In the copy from GitHub, copies from password managers are encrypted, and you
can leave them out. Pictures and settings are ordinary files in both.

**Test-Eva.cmd** is an optional local recording test. After you approve a
prompt, it records five seconds of microphone audio to `data/voice-tests`.
The test compares local models only. No requests go to chat and no apps
are controlled during replay. Delete that folder to erase recordings and
test results. Do not share the folder or include it in a ZIP.

**Voice diagnostics** in Settings → Tabs is off by default. If enabled,
`data/voice-debug.log` can reveal which applications you request. It omits
question text, chat replies and credentials. Turn the switch off to stop
new entries. Delete the log to remove previous entries.

## What goes online

| Service | When | What it gets |
|---|---|---|
| [Open-Meteo](https://open-meteo.com) | in the Widgets tab, once you typed a place | that place |
| [Wallhaven](https://wallhaven.cc), [Picsum](https://picsum.photos), [Bing](https://www.bing.com) | in the Wallpapers tab, and once a day with "Daily" on | the section you look at |
| [LRCLIB](https://lrclib.net) | while music plays, with "Synced lyrics" on (off at first) | the song's title and artist |
| Your calendar's service (Google Calendar, Outlook, Todoist) | every half hour, once you pasted a calendar's link in Settings | a request for that calendar, by its link |
| Google | only when you pick "Search the web for …", in your browser | the words you typed |
| Your configured AI provider | when you send a chat message or Eva recognizes a non-app request | the conversation or spoken request as text, with formatting instructions and model name |
| GitHub | only the copy from GitHub: every ten minutes, with "Look for updates" on | a request for the newest version |

Eva uses the first configured provider in the app’s list, or local Ollama
if none are configured. Recognition errors can cause unintended requests.
Turn off Voice commands in Settings to stop listening.

AI chat messages go straight to the provider you chose with your own key (or to
Ollama on this PC). Keys are stored on this PC, sealed for your Windows account,
and Holmbar has no server of its own.

As with any website, these services see your internet address, and their own
privacy rules apply. Nothing is sold or given to anyone else.

Microsoft runs the Store and has
[its own privacy statement](https://privacy.microsoft.com/privacystatement). It
shows the maker of an app totals, such as how often it was installed or crashed,
but not who you are.

## What you can do

- Switch off any tab in **Settings, Tabs**. Screen time and notifications stop
  with theirs; the clipboard history has its own switch in Settings.
- Take back the access to notifications in Windows' Settings, under Privacy &
  security, Notifications.
- Delete single entries or everything in each tab, or delete the data folder.
- Uninstalling the copy from the Store deletes its data, screenshots too: copy
  the ones you want to keep first. The one from GitHub asks whether to.

## Questions

[Open an issue](https://github.com/AkkhileshCod3s/Holmbar/issues). Don't put
anything private in it: everyone can read it.

# UI ↔ core contract (Tauri commands and events)

The UI owns the show document while editing (undo/redo lives in the UI store).
After every change it sends the whole show to the engine with `engine_set_show`.
The engine owns playback and reports state ~30 times a second.

All payload field names are camelCase. Types: see `src/types.ts` (mirrors `crates/engine/src/show.rs`
and `crates/engine/src/player.rs`).

## Commands (`invoke(name, args)`)

| Command | Args | Returns | Notes |
| --- | --- | --- | --- |
| `engine_set_show` | `{ show: Show, baseDir: string \| null }` | `void` | baseDir = folder of the show file (.sg), null for an unsaved show |
| `engine_go` | – | `"fired" \| "ignored" \| "endOfShow"` | Space / Enter in Run. While paused: resumes everything and starts the next cue. The UI first makes sure the engine has the last change (`flushShowToEngine`) |
| `engine_stop_all` | – | `void` | Esc |
| `engine_panic` | – | `void` | Esc Esc. Cues, pads and tones; not the separate background player |
| `engine_stop_cue` | `{ cueId: string }` | `void` | S |
| `engine_toggle_under` | `{ cueId: string \| null }` | `void` | U; null = most recent running cue |
| `engine_release_vamp` | `{ cueId: string \| null }` | `void` | V |
| `engine_set_playhead` | `{ cueId: string \| null }` | `void` | Skip to / click in Build. null = the end of the show; an id that does not exist changes nothing |
| `audio_list_outputs` | – | `OutputDevice[]` (`{ name: string, isDefault: boolean }`, default first) | for the output picker |
| `audio_set_output` | `{ name: string \| null }` | `void` | part of the device name (case-insensitive), null = Windows default; saved per machine (`settings.json` in dataDir, default "Qu-24"); rebuilds the engine, so it cuts running sound (not in Run). Result comes as `engine://output` |
| `audio_output_status` | – | `OutputStatus \| null` | the last `engine://output` payload, for a UI that subscribed late; null before the engine first started |
| `show_open` | `{ path: string }` | `Show` | a file in a `backups` folder gets full media paths, so it finds its sound |
| `show_save` | `{ path: string, show: Show }` | `Show` | returns the show with file paths rewritten to `media/…`; UI must adopt it. The previous version goes to `backups/<name>-<ms>.sg`, the last 20 of this show |
| `analyze_file` | `{ baseDir: string \| null, file: string }` | `Analysis` | slow (decodes the file); runs off the UI thread; cached per path. `loudness.lufs` / `truePeakDb` are null when there is nothing to measure (silent, or shorter than 0.4 s); `loudness.fileMs` = the time of the file that was measured |
| `app_info` | – | `{ version: string, portable: boolean, dataDir: string }` | |

File pickers use `@tauri-apps/plugin-dialog` (`open`, `save`) from the UI.
Audio file filter: mp3, wav, flac, m4a, aac, ogg, opus. Show filter: sg (and cueplay, so older shows still open). New shows are saved as `.sg`; backups are `backups/<name>-<time>.sg`.

## Events (`listen(name, cb)`)

| Event | Payload | Rate |
| --- | --- | --- |
| `engine://state` | `EngineState` | ~30 Hz, always (also when idle, so meters fall back) |

`EngineState.meter` = `{ peakL, peakR, grDb, overs, lufsS }`: `lufsS` is the short-term loudness (EBU R128, 3 s window) of
the output after the limiter, in LUFS, updated ~10×/s; −70 means silence.
| `engine://output` | `OutputStatus` = `{ outputName: string, outputFound: boolean, preferred: string \| null }` | on start and whenever the output changes. `outputFound: false` = preferred device missing, playing on the Windows default; the core looks again every 2 s while nothing plays and switches over by itself |
| `engine://error` | `string` | when the audio device fails or a command errors |

## Engine extras

| Command | Args | Returns | Notes |
| --- | --- | --- | --- |
| `engine_pad` | `{ padId: string }` | `void` | Pad press (keys 1–9, 0 in Run). Toggle/loop pads stop on a second press |
| `engine_go_from` | `{ cueId: string, at: number }` | `void` | Rehearsal: start a cue at `at` seconds into its file (a marker). Moves the playhead past it |
| `engine_tone` | `{ kind: "pink" \| "line" \| null, hz?: number }` | `void` | Preflight calibration: pink noise at the show's `targetLufs`, or a sine at −20 dBFS (`hz`, default 1000; 20–20 000, rounded to 0.1 Hz so the 10 s loop has no click). null = stop. Stop all also stops it |

## Headphone preview (second output, never through the show master)

A second engine on its own thread and device. It shares nothing with the show engine.

| Command | Args | Returns | Notes |
| --- | --- | --- | --- |
| `audio_set_preview_output` | `{ name: string \| null }` | `void` | part of the device name; null = Windows default device. Saved per machine (`previewDevice` in `settings.json`) |
| `preview_play` | `{ cue: Cue, baseDir: string \| null, at: number }` | `void` | Plays one cue (or a pad's cue, or a swap candidate) from `at` s into its file. Replaces any running preview. Errors if the file can't be opened or there is no preview output |
| `preview_stop` | – | `void` | |

Event `preview://state` → `PreviewState = { playing: boolean, name: string \| null, position: number, length: number, outputName: string, sameAsShow: boolean }`
(~10 Hz while playing, once when it stops, once when the preview output is (re)opened).
`sameAsShow: true` = the preview device is also the show output: warn "preview would go to the hall!".

## Crash resume

| Command | Args | Returns | Notes |
| --- | --- | --- | --- |
| `app_session` | `{ showPath: string \| null, mode: "build" \| "preflight" \| "run" }` | `void` | UI calls this on open/save/mode change, so the resume file knows the show. An unsaved show (null) is never written |
| `engine_resume` | `{ items: { cueId: string, position: number }[] }` | `void` | Restarts those cues at those file positions (no fade-in), standalone (no follow). Each start or skip is written to the show log (kind `resume` / `skip`). Pad cues are found too |
| `app_resume_info` | – | `ResumeInfo \| null` | Present only when the previous session ended without a clean exit while in Run |
| `app_resume_dismiss` | – | `void` | |

`ResumeInfo = { showPath: string, playhead: string | null, running: { cueId: string, name: string, position: number }[], savedAtMs: number }`.
The shell writes `resume.json` to the data dir every second while in Run (when something plays or the playhead
moved), deletes it when leaving Run, and deletes it on clean exit. `position` is the position in the file (trim included),
so `running` can be passed to `engine_resume` as is. Suggested UI flow: `app_resume_info` → open the show →
`engine_set_show` → `engine_set_playhead(playhead)` → `engine_resume(running)`.

## USB dropout (no commands)

When the show device disappears mid-show, sound moves to the Windows default output (kira does this itself and
running cues keep their place). The core logs it (kind `output`), emits `engine://error` with a readable text and
`engine://output` with `outputFound: false`. If the running cues have not moved on 1.5 s later, the core rebuilds
on the default output and restarts them at their last positions (log kind `rescue`). When the preferred device is back
and nothing plays (no cue, no tone), it switches back (log kind `output`).

## YouTube import (yt-dlp, ffmpeg) and conversion

Binaries live in `<dataDir>/bin/`. The installer and the portable zip ship yt-dlp.exe and ffmpeg.exe (copied into
`<dataDir>/bin` on first start); Settings › Install / Update downloads fresh copies from GitHub.
ffmpeg (only `ffmpeg.exe` from the BtbN build; no ffprobe) is needed for MP3/WAV, for "Original" when a video has no
M4A stream, and for `media_convert`. yt-dlp only downloads the audio stream (M4A preferred, no post-processing); every
conversion is done by the core's own ffmpeg call, and the downloaded stream is deleted afterwards.

| Command | Args | Returns | Notes |
| --- | --- | --- | --- |
| `yt_status` | – | `{ ytDlp: string \| null, ffmpeg: boolean, binDir: string }` | ytDlp = version or null when missing |
| `yt_install` | `{ what: "ytDlp" \| "ffmpeg" }` | `void` (resolves when finished) | progress via `yt://install` `{ what, percent, done, error? }`; `done: true` once, with `error` on failure |
| `yt_resolve` | `{ lines: string[] }` | `YtItem[]` | each line: a video link, a playlist link (expands to all videos) or plain "artist – title" text (top search result). A failed line gives one item with `error` set (id `error:<line>`). Duplicate videos get ids `<id>#2`, … |
| `yt_download` | `{ items: { id: string, url: string, title: string }[], format: "original" \| "mp3" \| "wav", destDir: string }` | `void` | queue, 2 at a time; progress via `yt://progress`. Original = YouTube's M4A stream as is; Opus/WebM-only videos are converted to M4A (AAC 256k). MP3 = 320k, WAV = 16-bit PCM. Without ffmpeg, MP3/WAV fail at once and Opus-only videos fail after download, with "… needs ffmpeg — install it in Settings". Status `converting` is sent while our ffmpeg runs |
| `media_convert` | `{ path: string, destDir: string }` | `string` (new path) | converts a file the engine can't decode (.opus, .webm, …) to `<destDir>/<name>.m4a` (AAC 256k, no video); never overwrites (`name (2).m4a`). Error if ffmpeg is missing |

`YtItem = { id: string, input: string, url: string, title: string, channel: string, duration: number, playlist: string | null, error: string | null }`
`yt://progress` → `{ id: string, percent: number, status: "queued" | "downloading" | "converting" | "done" | "error", file: string | null, error: string | null }`.
`destDir`: the show's `media/` folder when the show is saved, else `<dataDir>/downloads`.

Note: the engine (symphonia) does not decode Opus/WebM. When the user adds such a file, call `media_convert` first.

## Files, watching and UI settings

| Command | Args | Returns | Notes |
| --- | --- | --- | --- |
| `show_export_zip` | `{ showPath: string, dest: string }` | `string[]` | zips the show file (`.sg`, or an older `.cueplay`) and the sound it uses (cues, pads, originals of swapped cues) into `dest`. Returns the files that could not be included; empty = complete. Media is stored uncompressed (already compressed audio), so it's quick |
| `media_watch` | `{ dir: string \| null }` | `void` | `dir` = the show folder (same as `baseDir`); watches `<dir>/media` recursively (created if missing). null = stop. Replaces any earlier watch |
| `file_exists` | `{ paths: string[] }` | `boolean[]` | same order as `paths`; true only for existing files |
| `file_times` | `{ paths: string[] }` | `(number \| null)[]` | when each file was last changed (ms), 0 = exists but unknown, null = no such file. Compared with `loudness.fileMs`: another time = measure again before Run |
| `show_in_folder` | `{ path: string }` | `void` | Explorer opens with the file selected (macOS: Finder; Linux: the folder) |
| `window_fullscreen` | `{ on: boolean }` | `void` | main window full screen; the UI leaves it on Esc only (lib/fullscreen.ts) |
| `window_ask_before_close` | `{ on: boolean }` | `void` | on while there are unsaved changes or the UI is in Run: closing the window then sends `app://close` instead |
| `window_close_seen` | – | `void` | the UI got `app://close` and is asking. Without it, a second try more than 2 s later closes anyway |
| `window_close` | – | `void` | the operator chose to close |
| `settings_get` | – | `object` | the UI's own per-machine settings (`ui` in `<dataDir>/settings.json`); `{}` the first time |
| `settings_set` | `{ patch: object }` | `object` | shallow merge: each top-level key replaces the stored one, `null` removes it. Returns the merged object |

Event `media://changed` → `{ path: string, kind: "modified" | "removed" | "created" }`, sent once per file after it has been
quiet for 500 ms. The core also drops that file from the `analyze_file` cache, so the next `analyze_file` really re-analyses it.

## AUDAC (MTX48/MTX88 zone remote)

A remote for the school's AUDAC matrix over the network (TCP port 5001, AUDAC's MTX command set; see
`src-tauri/src/audac/protocol.rs`). Not linked to cues. The MTX allows **one** connection: the core holds it while
connected (so Touch 2 on a phone can't change zones meanwhile) and keeps retrying every 3 s until `audac_disconnect`.
Zones and inputs count from 1. Setup (IP, names, which zones/inputs to show) is UI-only, in `settings.ui.audac`.

| Command | Args | Returns | Notes |
| --- | --- | --- | --- |
| `audac_connect` | `{ host: string, port?: number }` | `void` | port defaults to 5001. Connects and holds the link; retries every 3 s |
| `audac_disconnect` | – | `void` | lets go of the MTX |
| `audac_get_state` | – | `AudacState` | |
| `audac_set_volume` | `{ zone: number, db: number }` | `void` | `db` = dB below max (0 loudest … 70 quietest). Slider-friendly: only the newest value per zone is sent |
| `audac_step_volume` | `{ zone: number, up: boolean }` | `void` | ±3 dB (the MTX's own step) |
| `audac_set_input` | `{ zone: number, input: number }` | `void` | input 1–8 (MTX input list), 0 = none |
| `audac_set_mute` | `{ zone: number, mute: boolean }` | `void` | |

`AudacState = { status: "off" | "connecting" | "connected" | "retrying", host: string, port: number, message: string | null,
known: boolean, zones: { volume: number, input: number, mute: boolean }[] }` (8 zones; `known` = the MTX has reported
them once). Event `audac://state` carries the same object on every change.

Try it without the box: `python scripts/fake-mtx.py`, then connect to `127.0.0.1`.

The **schedule** (Settings › Schedule, `settings.ui.audac.schedule`) runs in the UI (`src/lib/audacSchedule.ts`), checking
every 10 s while the app is open: it uses only the commands above plus `bg_open` (with `link`) and `bg_command`.
The AUDAC setup and the schedule need the admin password (`src/lib/admin.ts`).

## Updates

| Command | Args | Returns | Notes |
| --- | --- | --- | --- |
| `app_check_update` | – | `{ current: string \| null, latest: string \| null, url: string \| null, newer: boolean }` | asks GitHub for the repo's releases (tags `v<version>-build.<N>`) and compares with this build's own tag. `current` null = dev build (never `newer`) |
| `open_release_page` | `{ url: string }` | `void` | opens the URL in the default browser, only if it is one of `github.com/RareGoudvis/StageGremlin/releases…` |

`app_info` also returns `build`: the tag the build was made as (from `SG_BUILD_TAG`, set by `scripts/release.ps1`), or null.
The UI checks once, ~8 s after start, and shows a banner in Build/Preflight (never Run); Settings › About has "Check for updates".
Nothing installs by itself.

## Streambox

| Command | Args | Returns | Notes |
| --- | --- | --- | --- |
| `net_discover` | – | `{ ip, name, model: string \| null, kinds: string[], dlnaUrl: string \| null }[]` | ~4 s: Google Cast / AirPlay / Spotify Connect (mDNS) and DLNA renderers (SSDP). Only looks |
| `streambox_status` | `{ target }` | `{ volume: 0-100, muted, playing: boolean \| null, title, app, canTransport }` | |
| `streambox_set_volume` | `{ target, volume: 0-100 }` | `void` | |
| `streambox_set_mute` | `{ target, mute }` | `void` | |
| `streambox_transport` | `{ target, action: "play" \| "pause" \| "stop" }` | `void` | DLNA only (Cast can't pause another sender's cast) |

| `streambox_send_start` | `{ target }` | `string` (stream URL) | records the show output (Windows loopback, by the engine's output name) and serves it on a random port as WAV, L16 (DLNA) or MP3 (`format`: "wav" | "l16" | "mp3"; MP3 via the bundled ffmpeg, 192 kbit/s); tells the box to play it (DLNA SetAVTransportURI + Play, or Cast: Default Media Receiver LOAD) |
| `streambox_send_stop` | – | `void` | ends server + recording, tells the box to stop |
| `streambox_sending` | – | `boolean` | |

`target = { via: "dlna" | "cast", ip: string, dlnaUrl: string | null }`. DLNA: SOAP to the device's RenderingControl / AVTransport
(from its description). Cast: CASTV2 on TLS port 8009 (device certificate not checked: Cast devices aren't publicly signed).
Both kept so a school can test which its box answers to; the setup lives in `settings.ui.streambox`.

// Texts for: Everything else: top bar, overlays, toasts, file actions, print sheet.
// Keys start with the area's prefix. `en` is the full list; `nl` may leave keys out (they fall back to English).

export const en = {
  // top bar: output chip, master fader, booth menu, output banner
  "m.top.playingOn": "Playing on {name}", "m.top.waitEngine": "Waiting for the engine", "m.top.clickOutput": "click to choose the output",
  "m.top.outputMissing": "OUTPUT MISSING", "m.top.noEngine": "NO ENGINE",
  "m.master.title": "Master level (double-click: 0 dB)", "m.master.aria": "Master level", "m.master.label": "Master",
  "m.booth.aria": "Booth settings", "m.booth.brightness": "Brightness · {n}%",
  "m.booth.redOn": "Red night mode on · Ctrl+Shift+R", "m.booth.redOff": "Red night mode off · Ctrl+Shift+R",
  "m.booth.bigOn": "Big mode on · Ctrl+B", "m.booth.bigOff": "Big mode off · Ctrl+B",
  "m.booth.dumbo": "Turn on Dumbo mode",
  "m.booth.hint": "Big mode shows only GO, what's playing and what's next (in Run). Ctrl+T cycles the theme.",
  "m.out.lost": "{name} not found — playing on {now}", "m.out.chosen": "The chosen output",
  // file menu, progress bar, meter, mode switch
  "m.file.nameAria": "Show name",
  "m.progress.aria": "Show progress", "m.progress.hint": "An estimate: the length of the sound. Talking and applause in between are not in it, and a loop counts once.",
  "m.crash.title": "This screen has a problem", "m.crash.body": "The sound plays on. In Run, Esc still stops everything and Esc Esc is Panic.", "m.crash.again": "Show it again", "m.crash.close": "Close",
  "m.meter.aria": "Master meter", "m.meter.lufs": "Short-term loudness (last 3 s), LUFS", "m.meter.gr": "Limiter gain reduction",
  "m.mode.aria": "Workflow", "m.mode.hold": "Hold to leave Run",
  "m.mode.pressAgain": "Press {key} again to leave Run",
  "m.mode.holdToLeave": "Hold {mode} for a second (or press {key} twice) to leave Run",
  // tools (yt-dlp, ffmpeg)
  "m.tool.missing": "{tool} is not installed.", "m.tool.install": "Install {tool}",
  "m.tool.failed": "Installing {tool} failed: {e}", "m.tool.installed": "{tool} installed",
  // full screen
  "m.full.enter": "Full screen", "m.full.on": "Full screen. Press Esc to leave it",
  "m.full.onRun": "Full screen. Esc leaves it when nothing is playing", "m.full.failed": "Full screen didn't work: {e}",
  // window title, settings file
  // a background player that died and was reopened (lib/bgRescue.ts)
  "m.rescue.reopened": "{src} stopped by itself and is open again",
  "m.rescue.playing": "{src} stopped by itself. It is open again and playing",
  "m.rescue.notPlaying": "{src} stopped by itself. It is open again, but press play yourself",
  "m.rescue.gaveUp": "{src} keeps stopping. Open it again in Background",
  "m.rescue.why": "{text} ({reason})",
  "m.untitled": "Untitled", "m.settingsFile": "StageGremlin settings",
} as const;

export const nl: Partial<Record<keyof typeof en, string>> = {
  "m.top.playingOn": "Speelt op {name}", "m.top.waitEngine": "Wachten op de engine", "m.top.clickOutput": "klik om de uitgang te kiezen",
  "m.top.outputMissing": "UITGANG WEG", "m.top.noEngine": "GEEN ENGINE",
  "m.master.title": "Hoofdniveau (dubbelklik: 0 dB)", "m.master.aria": "Hoofdniveau", "m.master.label": "Master",
  "m.booth.aria": "Regie-instellingen", "m.booth.brightness": "Helderheid · {n}%",
  "m.booth.redOn": "Rode nachtmodus aan · Ctrl+Shift+R", "m.booth.redOff": "Rode nachtmodus uit · Ctrl+Shift+R",
  "m.booth.bigOn": "Grote modus aan · Ctrl+B", "m.booth.bigOff": "Grote modus uit · Ctrl+B",
  "m.booth.dumbo": "Dumbo-modus aanzetten",
  "m.booth.hint": "Grote modus toont alleen GO, wat speelt en wat volgt (in SHOW). Ctrl+T wisselt het thema.",
  "m.out.lost": "{name} niet gevonden — speelt op {now}", "m.out.chosen": "De gekozen uitgang",
  "m.file.nameAria": "Naam van de show",
  "m.progress.aria": "Voortgang van de show", "m.progress.hint": "Een schatting: de duur van het geluid. Praten en applaus ertussen zitten er niet in, en een lus telt één keer.",
  "m.crash.title": "Dit scherm heeft een probleem", "m.crash.body": "Het geluid speelt verder. In Show stopt Esc nog altijd alles en is Esc Esc Paniek.", "m.crash.again": "Opnieuw tonen", "m.crash.close": "Sluiten",
  "m.meter.aria": "Hoofdmeter", "m.meter.lufs": "Luidheid op korte termijn (laatste 3 s), LUFS", "m.meter.gr": "Gainreductie van de limiter",
  "m.mode.aria": "Werkwijze", "m.mode.hold": "Ingedrukt houden om SHOW te verlaten",
  "m.mode.pressAgain": "Druk nog eens {key} om SHOW te verlaten",
  "m.mode.holdToLeave": "Hou {mode} een seconde ingedrukt (of druk twee keer {key}) om SHOW te verlaten",
  "m.tool.missing": "{tool} is niet geïnstalleerd.", "m.tool.install": "{tool} installeren",
  "m.tool.failed": "{tool} installeren mislukt: {e}", "m.tool.installed": "{tool} geïnstalleerd",
  "m.full.enter": "Volledig scherm", "m.full.on": "Volledig scherm. Druk op Esc om eruit te gaan",
  "m.full.onRun": "Volledig scherm. Esc sluit het als er niets speelt", "m.full.failed": "Volledig scherm lukte niet: {e}",
  "m.rescue.reopened": "{src} was vanzelf gestopt en staat weer open",
  "m.rescue.playing": "{src} was vanzelf gestopt. Staat weer open en speelt verder",
  "m.rescue.notPlaying": "{src} was vanzelf gestopt. Staat weer open, maar druk zelf op play",
  "m.rescue.gaveUp": "{src} blijft stoppen. Open het opnieuw in Achtergrond",
  "m.rescue.why": "{text} ({reason})",
  "m.untitled": "Naamloos", "m.settingsFile": "StageGremlin-instellingen",
};

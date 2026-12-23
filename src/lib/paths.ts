// File path helpers, for Windows and POSIX separators.

export function dirname(p: string | null): string | null {
  if (!p) return null;
  const i = Math.max(p.lastIndexOf("/"), p.lastIndexOf("\\"));
  return i > 0 ? p.slice(0, i) : null;
}

/** A cue's file as an absolute path: saved shows store "media/x.mp3" relative to the show folder. */
export function absolutePath(file: string, showPath: string | null): string {
  if (/^([a-zA-Z]:[\\/]|[\\/]|browser:)/.test(file)) return file;
  const dir = dirname(showPath);
  if (!dir) return file;
  const sep = dir.includes("\\") ? "\\" : "/";
  return dir + sep + file.replace(/[\\/]/g, sep);
}

export function basename(p: string): string {
  const i = Math.max(p.lastIndexOf("/"), p.lastIndexOf("\\"));
  return i >= 0 ? p.slice(i + 1) : p;
}

export function stripExt(name: string): string {
  const i = name.lastIndexOf(".");
  return i > 0 ? name.slice(0, i) : name;
}

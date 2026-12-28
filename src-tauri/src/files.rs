//! Small file jobs for the UI: export the show as one zip, check which files
//! exist, and show a file in Explorer.

use std::io::Write;
use std::path::Path;
use std::process::Command;

use cueplay_engine::show::{self, Show};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// Zips the show file (.sg, or an older .cueplay: whichever `show_path` is) and every sound it uses
/// into `dest`: cues, pads, and the originals of swapped cues (to undo a swap elsewhere). Other files
/// in `media/` are left out. Returns the files that belong in it but could not be included.
/// Audio is already compressed, so media is stored as is (fast); the show file
/// itself is deflated. Blocking.
pub fn export_zip(show_path: &Path, dest: &Path) -> Result<Vec<String>, String> {
    let show = show::load(show_path).map_err(|e| e.to_string())?;
    let dir = show_path.parent().ok_or("The show has no folder.")?;
    let part = dest.with_extension("zip.part");
    let file = std::fs::File::create(&part).map_err(|e| format!("Cannot write {}: {e}", dest.display()))?;
    let mut zip = ZipWriter::new(file);

    let result = (|| -> Result<Vec<String>, String> {
        let show_name = show_path.file_name().and_then(|n| n.to_str()).ok_or("Bad show file name.")?;
        let deflate = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        add_file(&mut zip, show_path, show_name, deflate)?;

        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored).large_file(true);
        let mut left_out = vec![];
        for file in used_files(&show) {
            // Only a path inside the show folder still works on another laptop.
            let path = dir.join(&file);
            if Path::new(&file).is_absolute() || !path.is_file() {
                left_out.push(file);
                continue;
            }
            // Names inside a zip always use forward slashes.
            add_file(&mut zip, &path, &file.replace('\\', "/"), stored)?;
        }
        zip.finish().map_err(|e| e.to_string())?;
        Ok(left_out)
    })();

    match result {
        Ok(left_out) => {
            std::fs::rename(&part, dest).map_err(|e| format!("Cannot write {}: {e}", dest.display()))?;
            Ok(left_out)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}

fn add_file(zip: &mut ZipWriter<std::fs::File>, path: &Path, name: &str, options: SimpleFileOptions) -> Result<(), String> {
    let mut src = std::fs::File::open(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    zip.start_file(name, options).map_err(|e| e.to_string())?;
    std::io::copy(&mut src, zip).map_err(|e| format!("Cannot add {}: {e}", path.display()))?;
    zip.flush().map_err(|e| e.to_string())
}

/// Every sound file the show refers to, each once.
fn used_files(show: &Show) -> Vec<String> {
    let cues = show.cues().chain(show.pads.iter().map(|p| &p.cue));
    let mut files: Vec<String> = vec![];
    for file in cues.flat_map(|c| std::iter::once(&c.file).chain(c.swapped_from.as_ref())) {
        // Windows doesn't tell a.MP3 and a.mp3 apart, and a zip can't hold both.
        if !file.is_empty() && !files.iter().any(|f| f.eq_ignore_ascii_case(file)) {
            files.push(file.clone());
        }
    }
    files
}

/// Opens Windows' Settings › Sound page. Other systems: does nothing.
pub fn open_sound_settings() -> Result<(), String> {
    #[cfg(windows)]
    {
        // Explorer knows how to open `ms-settings:` links; no console window involved.
        let mut child =
            Command::new("explorer").arg("ms-settings:sound").spawn().map_err(|e| format!("Cannot open Sound settings: {e}"))?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
    Ok(())
}

/// Opens the file manager with `path` selected (Windows), or its folder (elsewhere).
pub fn show_in_folder(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    let child = {
        use std::os::windows::process::CommandExt;
        // Explorer wants `/select,"C:\path"` as one raw argument.
        Command::new("explorer").raw_arg(format!("/select,\"{}\"", path.display())).spawn()
    };
    #[cfg(target_os = "macos")]
    let child = Command::new("open").arg("-R").arg(path).spawn();
    #[cfg(not(any(windows, target_os = "macos")))]
    let child = Command::new("xdg-open").arg(path.parent().unwrap_or(path)).spawn();

    let mut child = child.map_err(|e| format!("Cannot open the folder: {e}"))?;
    // Reap it in the background; Explorer's exit code means nothing useful.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_zip_has_what_the_show_uses_and_names_what_is_missing() {
        let dir = std::env::temp_dir().join(format!("cueplay-zip-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("media/sub")).unwrap();
        let show = r#"{"sections":[{"cues":[{"file":"media/a.mp3","swappedFrom":"media/original.wav"},
            {"file":"media/A.mp3"},{"file":"media/gone.wav"},{"file":"D:/elsewhere/x.wav"},{"file":""}]}],
            "pads":[{"cue":{"file":"media/sub/b.wav"}}]}"#;
        std::fs::write(dir.join("show.sg"), show).unwrap();
        for f in ["a.mp3", "original.wav", "sub/b.wav", "unused.wav"] {
            std::fs::write(dir.join("media").join(f), f).unwrap();
        }
        let dest = dir.join("out.zip");
        let left_out = export_zip(&dir.join("show.sg"), &dest).unwrap();
        assert_eq!(left_out, ["media/gone.wav", "D:/elsewhere/x.wav"]);

        let mut names: Vec<String> =
            zip::ZipArchive::new(std::fs::File::open(&dest).unwrap()).unwrap().file_names().map(str::to_string).collect();
        names.sort();
        assert_eq!(names, ["media/a.mp3", "media/original.wav", "media/sub/b.wav", "show.sg"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

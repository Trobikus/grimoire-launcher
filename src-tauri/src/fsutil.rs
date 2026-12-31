//! Ausfallsicheres Schreiben kleiner Zustandsdateien.

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

/// Schreibt `bytes` so nach `path`, dass dort nach einem Absturz oder Stromausfall entweder der alte oder der
/// neue Inhalt vollständig steht: erst in eine Nachbardatei schreiben, auf die Platte zwingen (`sync_all`), dann umbenennen.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = sibling(path, ".tmp");
    let written = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()
    })();
    if let Err(err) = written.and_then(|_| fs::rename(&tmp, path)) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

/// Kopiert `source` ausfallsicher nach `target` (für Sicherungen der letzten guten Fassung).
pub fn copy_atomic(source: &Path, target: &Path) -> io::Result<()> {
    write_atomic(target, &fs::read(source)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_content_and_leaves_no_temp_file() {
        let dir = std::env::temp_dir().join(format!("grimoire-fsutil-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("state.json");
        write_atomic(&file, b"eins").unwrap();
        write_atomic(&file, b"zwei").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"zwei");
        copy_atomic(&file, &dir.join("state.json.bak")).unwrap();
        assert_eq!(fs::read(dir.join("state.json.bak")).unwrap(), b"zwei");
        let names: Vec<_> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names.len(), 2, "keine .tmp-Reste: {names:?}");
        // Ein Ziel in einem fehlenden Ordner schlägt fehl, ohne etwas zu hinterlassen.
        assert!(write_atomic(&dir.join("fehlt").join("x.json"), b"x").is_err());
        fs::remove_dir_all(&dir).unwrap();
    }
}

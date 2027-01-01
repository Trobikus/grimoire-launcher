//! Gehärtetes Entpacken von ZIP- und TAR(.GZ)-Archiven (GL-SEC-002).
//!
//! Grundsätze:
//! * Verdächtige Einträge werden **abgelehnt** (das ganze Archiv scheitert), nicht still übersprungen.
//! * Pfade werden komponentenweise validiert; nichts verlässt das Zielverzeichnis.
//! * Symlinks, Hardlinks und Gerätedateien werden nie angelegt.
//! * Alle Grenzen stehen zentral in [`ArchiveLimits`]; gezählt werden die **tatsächlich
//!   geschriebenen** Bytes, nicht die Angaben im Archiv-Header.

use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
};

/// Zentrale Grenzwerte. Die Standardwerte sind bewusst großzügig für Spiele,
/// aber weit unter dem, was Speicher/Platte eines Rechners gefährdet.
#[derive(Debug, Clone)]
pub struct ArchiveLimits {
    /// Maximale Größe des heruntergeladenen Archivs.
    pub max_download_bytes: u64,
    /// Maximale entpackte Gesamtgröße.
    pub max_total_bytes: u64,
    /// Maximale Anzahl Einträge (Dateien + Ordner).
    pub max_entries: usize,
    /// Maximale Größe einer einzelnen Datei.
    pub max_file_bytes: u64,
    /// Maximale Verschachtelungstiefe.
    pub max_depth: usize,
    /// Maximale Länge des relativen Pfads (Zeichen).
    pub max_path_len: usize,
    /// Maximales Kompressionsverhältnis (entpackt : gepackt) – gilt ab `ratio_min_bytes`.
    pub max_ratio: u64,
    /// Erst ab dieser entpackten Größe wird das Verhältnis geprüft (kleine, gut komprimierbare Dateien sind normal).
    pub ratio_min_bytes: u64,
}

impl Default for ArchiveLimits {
    fn default() -> Self {
        const GIB: u64 = 1024 * 1024 * 1024;
        Self {
            max_download_bytes: 4 * GIB,
            max_total_bytes: 8 * GIB,
            max_entries: 50_000,
            max_file_bytes: 4 * GIB,
            max_depth: 32,
            max_path_len: 240,
            max_ratio: 200,
            ratio_min_bytes: 64 * 1024 * 1024,
        }
    }
}

const RESERVED: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Validiert einen Archivpfad und liefert die Komponenten (ohne leere und `.`).
/// `Ok(None)` bedeutet „Eintrag ohne Pfad“ (z. B. `./`), der übersprungen werden kann.
pub fn validate_entry_name(
    raw: &str,
    limits: &ArchiveLimits,
) -> Result<Option<Vec<String>>, String> {
    let bad = |why: &str| {
        Err(format!(
            "Archiv abgelehnt: unzulässiger Pfad „{}“ ({why}).",
            raw.escape_debug()
        ))
    };
    if raw.chars().any(|c| c == '\0' || c.is_control()) {
        return bad("Steuerzeichen");
    }
    let name = raw.replace('\\', "/");
    if name.starts_with('/') {
        return bad("absoluter Pfad bzw. UNC-Pfad");
    }
    if name.contains(':') {
        return bad("Laufwerksbuchstabe oder Alternate Data Stream");
    }
    let mut parts = Vec::new();
    for part in name.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return bad("Path Traversal");
        }
        if part
            .chars()
            .any(|c| matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))
        {
            return bad("unzulässiges Zeichen");
        }
        if part.ends_with('.') || part.ends_with(' ') {
            return bad("Name endet mit Punkt oder Leerzeichen");
        }
        if part.len() > 255 {
            return bad("Name zu lang");
        }
        let stem = part.split('.').next().unwrap_or("").to_ascii_lowercase();
        if RESERVED.contains(&stem.as_str()) {
            return bad("reservierter Windows-Gerätename");
        }
        parts.push(part.to_string());
    }
    if parts.is_empty() {
        return Ok(None);
    }
    if parts.len() > limits.max_depth {
        return bad("Verschachtelung zu tief");
    }
    if parts.join("/").chars().count() > limits.max_path_len {
        return bad("Pfad zu lang");
    }
    Ok(Some(parts))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Dir,
}

/// Zählt Ressourcen und erkennt kollidierende Pfade während des Entpackens.
pub struct Extraction<'a> {
    dest: &'a Path,
    limits: &'a ArchiveLimits,
    cancel: &'a dyn Fn() -> bool,
    files: HashSet<String>,
    dirs: HashSet<String>,
    entries: usize,
    total: u64,
    packed_total: u64,
}

impl<'a> Extraction<'a> {
    pub fn new(
        dest: &'a Path,
        limits: &'a ArchiveLimits,
        cancel: &'a dyn Fn() -> bool,
        packed_total: u64,
    ) -> Self {
        Self {
            dest,
            limits,
            cancel,
            files: HashSet::new(),
            dirs: HashSet::new(),
            entries: 0,
            total: 0,
            packed_total,
        }
    }

    /// Registriert einen Eintrag und liefert den Zielpfad (garantiert unterhalb von `dest`).
    fn register(&mut self, parts: &[String], kind: EntryKind) -> Result<PathBuf, String> {
        if (self.cancel)() {
            return Err("Installation abgebrochen.".into());
        }
        self.entries += 1;
        if self.entries > self.limits.max_entries {
            return Err(format!(
                "Archiv abgelehnt: mehr als {} Einträge.",
                self.limits.max_entries
            ));
        }
        let key = parts.join("/").to_lowercase();
        // Elternordner dürfen keine Dateien sein; sie zählen als Ordner.
        for i in 1..parts.len() {
            let ancestor = parts[..i].join("/").to_lowercase();
            if self.files.contains(&ancestor) {
                return Err(format!(
                    "Archiv abgelehnt: Pfadkollision bei „{}“.",
                    parts[..i].join("/")
                ));
            }
            self.dirs.insert(ancestor);
        }
        match kind {
            EntryKind::File => {
                if self.files.contains(&key) || self.dirs.contains(&key) {
                    return Err(format!(
                        "Archiv abgelehnt: doppelter oder kollidierender Pfad „{}“.",
                        parts.join("/")
                    ));
                }
                self.files.insert(key);
            }
            EntryKind::Dir => {
                if self.files.contains(&key) {
                    return Err(format!(
                        "Archiv abgelehnt: Pfadkollision bei „{}“.",
                        parts.join("/")
                    ));
                }
                self.dirs.insert(key);
            }
        }
        let mut target = self.dest.to_path_buf();
        for p in parts {
            target.push(p);
        }
        // Letzte Sicherung: nur normale Komponenten unterhalb von dest.
        let rel = target
            .strip_prefix(self.dest)
            .map_err(|_| "Archiv abgelehnt: Pfad außerhalb des Zielordners.".to_string())?;
        if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
            return Err("Archiv abgelehnt: Pfad außerhalb des Zielordners.".into());
        }
        Ok(target)
    }

    fn make_dir(&mut self, parts: &[String]) -> Result<(), String> {
        let path = self.register(parts, EntryKind::Dir)?;
        fs::create_dir_all(&path)
            .map_err(|e| crate::install::io_message("Ordner konnte nicht angelegt werden", &e))
    }

    /// Schreibt eine Datei aus `reader` mit hartem Limit auf die tatsächlich gelesenen Bytes.
    fn write_file(
        &mut self,
        parts: &[String],
        declared_size: Option<u64>,
        reader: &mut dyn Read,
        #[cfg_attr(not(unix), allow(unused_variables))] mode: Option<u32>,
    ) -> Result<(), String> {
        if let Some(size) = declared_size
            && size > self.limits.max_file_bytes
        {
            return Err(format!(
                "Archiv abgelehnt: Datei „{}“ ist zu groß.",
                parts.join("/")
            ));
        }
        let path = self.register(parts, EntryKind::File)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                crate::install::io_message("Ordner konnte nicht angelegt werden", &e)
            })?;
        }
        let mut out = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| crate::install::io_message("Datei konnte nicht angelegt werden", &e))?;
        let mut buf = vec![0u8; 128 * 1024];
        let mut written: u64 = 0;
        loop {
            if (self.cancel)() {
                return Err("Installation abgebrochen.".into());
            }
            let n = reader
                .read(&mut buf)
                .map_err(|e| format!("Archiv ist beschädigt oder unvollständig: {e}"))?;
            if n == 0 {
                break;
            }
            written += n as u64;
            self.total += n as u64;
            if written > self.limits.max_file_bytes {
                return Err(format!(
                    "Archiv abgelehnt: Datei „{}“ überschreitet das Größenlimit.",
                    parts.join("/")
                ));
            }
            if self.total > self.limits.max_total_bytes {
                return Err(
                    "Archiv abgelehnt: entpackte Gesamtgröße überschreitet das Limit.".into(),
                );
            }
            if self.total > self.limits.ratio_min_bytes
                && self.total / self.packed_total.max(1) > self.limits.max_ratio
            {
                return Err("Archiv abgelehnt: unplausibel hohes Kompressionsverhältnis (mögliche ZIP-Bombe).".into());
            }
            out.write_all(&buf[..n])
                .map_err(|e| crate::install::io_message("Schreiben fehlgeschlagen", &e))?;
        }
        out.flush()
            .map_err(|e| crate::install::io_message("Schreiben fehlgeschlagen", &e))?;
        drop(out);
        #[cfg(unix)]
        if let Some(mode) = mode {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(mode & 0o777));
        }
        Ok(())
    }
}

/// Entpackte Gesamtgröße eines Pakets laut Inhaltsverzeichnis, für die Speicherplatzprüfung vor der Installation.
/// Nur für ZIP bekannt; bei allem anderen (oder einem unlesbaren Archiv) `None` – die Prüfung beim Entpacken bleibt.
pub fn unpacked_size(archive: &Path, asset_name: &str) -> Option<u64> {
    if !asset_name.to_lowercase().ends_with(".zip") {
        return None;
    }
    let mut zip = zip::ZipArchive::new(File::open(archive).ok()?).ok()?;
    let mut total: u64 = 0;
    for index in 0..zip.len() {
        total = total.saturating_add(zip.by_index_raw(index).ok()?.size());
    }
    Some(total)
}

/// Entpackt ein ZIP-Archiv nach `dest` (muss ein leeres, neu angelegtes Staging-Verzeichnis sein).
pub fn extract_zip(
    archive: &Path,
    dest: &Path,
    limits: &ArchiveLimits,
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    let packed = fs::metadata(archive)
        .map_err(|e| format!("Archiv nicht lesbar: {e}"))?
        .len();
    let file = File::open(archive).map_err(|e| format!("ZIP konnte nicht geöffnet werden: {e}"))?;
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|e| format!("ZIP ist beschädigt oder kein ZIP-Archiv: {e}"))?;
    if zip.len() > limits.max_entries {
        return Err(format!(
            "Archiv abgelehnt: mehr als {} Einträge.",
            limits.max_entries
        ));
    }
    let mut ex = Extraction::new(dest, limits, cancel, packed);
    for index in 0..zip.len() {
        let mut entry = zip
            .by_index(index)
            .map_err(|e| format!("ZIP-Eintrag beschädigt: {e}"))?;
        let name = entry
            .name()
            .map_err(|_| "Archiv abgelehnt: Eintragsname ist kein gültiges UTF-8.".to_string())?
            .to_string();
        let mode = entry.unix_mode();
        if let Some(mode) = mode {
            // S_IFMT: nur reguläre Dateien und Ordner (0 = unbekannt) erlaubt.
            let fmt = mode & 0o170000;
            if fmt != 0 && fmt != 0o100000 && fmt != 0o040000 {
                return Err(format!(
                    "Archiv abgelehnt: „{name}“ ist ein Link oder Spezialeintrag."
                ));
            }
        }
        let Some(parts) = validate_entry_name(&name, limits)? else {
            continue;
        };
        if entry.is_dir() {
            ex.make_dir(&parts)?;
        } else {
            let size = entry.size();
            ex.write_file(&parts, Some(size), &mut entry, mode)?;
        }
    }
    Ok(())
}

/// Entpackt TAR bzw. TAR.GZ nach `dest`. Links und Spezialdateien führen zur Ablehnung.
pub fn extract_tar(
    archive: &Path,
    dest: &Path,
    gzip: bool,
    limits: &ArchiveLimits,
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    let packed = fs::metadata(archive)
        .map_err(|e| format!("Archiv nicht lesbar: {e}"))?
        .len();
    let file =
        File::open(archive).map_err(|e| format!("Archiv konnte nicht geöffnet werden: {e}"))?;
    let reader: Box<dyn Read> = if gzip {
        Box::new(flate2::read::GzDecoder::new(file))
    } else {
        Box::new(file)
    };
    let mut tar = tar::Archive::new(reader);
    let mut ex = Extraction::new(dest, limits, cancel, packed);
    for entry in tar
        .entries()
        .map_err(|e| format!("Archiv ist beschädigt: {e}"))?
    {
        let mut entry = entry.map_err(|e| format!("Archiv-Eintrag beschädigt: {e}"))?;
        let kind = entry.header().entry_type();
        let name = entry
            .path()
            .map_err(|e| format!("Archiv-Eintrag ohne gültigen Pfad: {e}"))?
            .to_string_lossy()
            .to_string();
        let mode = entry.header().mode().ok();
        let size = entry.header().size().ok();
        if kind.is_dir() {
            if let Some(parts) = validate_entry_name(&name, limits)? {
                ex.make_dir(&parts)?;
            }
        } else if kind.is_file() {
            let Some(parts) = validate_entry_name(&name, limits)? else {
                continue;
            };
            ex.write_file(&parts, size, &mut entry, mode)?;
        } else if kind.is_pax_global_extensions()
            || kind.is_pax_local_extensions()
            || kind.is_gnu_longname()
            || kind.is_gnu_longlink()
        {
            continue; // Metadaten, keine Dateien
        } else {
            return Err(format!(
                "Archiv abgelehnt: „{name}“ ist ein Link oder Spezialeintrag."
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let d = std::env::temp_dir().join(format!(
            "grimoire-arc-{tag}-{}-{}-{}",
            std::process::id(),
            crate::timeutil::now_ms(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&d).unwrap();
        d
    }
    fn never() -> bool {
        false
    }
    fn zip_with(path: &Path, files: &[(&str, &[u8])]) {
        let mut w = zip::ZipWriter::new(File::create(path).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        for (n, c) in files {
            w.start_file(*n, o).unwrap();
            w.write_all(c).unwrap();
        }
        w.finish().unwrap();
    }
    fn run_zip(files: &[(&str, &[u8])], limits: &ArchiveLimits) -> (Result<(), String>, PathBuf) {
        let d = tmp("z");
        let a = d.join("a.zip");
        zip_with(&a, files);
        let dest = d.join("out");
        fs::create_dir_all(&dest).unwrap();
        (extract_zip(&a, &dest, limits, &never), d)
    }

    #[test]
    fn rejects_traversal_absolute_drive_unc_and_streams() {
        let l = ArchiveLimits::default();
        for bad in [
            "../evil.exe",
            "a/../../evil.exe",
            "/etc/passwd",
            "\\evil.exe",
            "C:/Windows/x.dll",
            "C:\\x.dll",
            "c:evil",
            "\\\\server\\share\\x",
            "//server/share/x",
            "\\\\?\\C:\\x",
            "game.exe:stream",
            "a/CON",
            "nul.txt",
            "dir /x",
            "x.",
            "bad|name",
            "a\0b",
        ] {
            assert!(
                validate_entry_name(bad, &l).is_err(),
                "{bad:?} muss abgelehnt werden"
            );
        }
        assert_eq!(
            validate_entry_name("./Game/./data\\x.bin", &l)
                .unwrap()
                .unwrap(),
            vec!["Game", "data", "x.bin"]
        );
        assert!(validate_entry_name("./", &l).unwrap().is_none());
    }

    #[test]
    fn zip_with_traversal_is_rejected_as_a_whole_and_writes_nothing_outside() {
        let (res, d) = run_zip(
            &[("ok.txt", b"1"), ("../escape.txt", b"x")],
            &ArchiveLimits::default(),
        );
        let e = res.unwrap_err();
        assert!(e.contains("Path Traversal"), "{e}");
        assert!(!d.join("escape.txt").exists());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn duplicate_and_case_colliding_paths_are_rejected() {
        let (res, d) = run_zip(
            &[("Game/a.exe", b"1"), ("game/A.EXE", b"2")],
            &ArchiveLimits::default(),
        );
        assert!(res.unwrap_err().contains("kollidierend"));
        let _ = fs::remove_dir_all(&d);
        let (res, d) = run_zip(&[("a", b"1"), ("a/b", b"2")], &ArchiveLimits::default());
        let e = res.unwrap_err();
        assert!(e.contains("Pfadkollision"), "{e}");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn too_many_entries_and_oversized_files_are_rejected() {
        let l = ArchiveLimits {
            max_entries: 3,
            ..Default::default()
        };
        let (res, d) = run_zip(&[("a", b"1"), ("b", b"1"), ("c", b"1"), ("d", b"1")], &l);
        let e = res.unwrap_err();
        assert!(e.contains("Einträge"), "{e}");
        let _ = fs::remove_dir_all(&d);
        let l = ArchiveLimits {
            max_file_bytes: 10,
            ..Default::default()
        };
        let (res, d) = run_zip(&[("big", &[7u8; 100])], &l);
        assert!(res.unwrap_err().contains("zu groß"));
        let _ = fs::remove_dir_all(&d);
        let l = ArchiveLimits {
            max_total_bytes: 150,
            ..Default::default()
        };
        let (res, d) = run_zip(&[("a", &[1u8; 100]), ("b", &[2u8; 100])], &l);
        assert!(res.is_err());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn highly_compressed_bomb_is_rejected() {
        let l = ArchiveLimits {
            ratio_min_bytes: 1024,
            max_ratio: 50,
            ..Default::default()
        };
        let zeros = vec![0u8; 5 * 1024 * 1024];
        let d = tmp("bomb");
        let a = d.join("b.zip");
        let mut w = zip::ZipWriter::new(File::create(&a).unwrap());
        w.start_file(
            "zeros.bin",
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated),
        )
        .unwrap();
        w.write_all(&zeros).unwrap();
        w.finish().unwrap();
        let dest = d.join("out");
        fs::create_dir_all(&dest).unwrap();
        let err = extract_zip(&a, &dest, &l, &never).unwrap_err();
        assert!(err.contains("Kompressionsverhältnis"), "{err}");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn truncated_and_garbage_archives_fail_cleanly() {
        let d = tmp("bad");
        let a = d.join("a.zip");
        zip_with(&a, &[("game.exe", &[9u8; 4096])]);
        let bytes = fs::read(&a).unwrap();
        fs::write(&a, &bytes[..bytes.len() / 2]).unwrap();
        let dest = d.join("out");
        fs::create_dir_all(&dest).unwrap();
        assert!(extract_zip(&a, &dest, &ArchiveLimits::default(), &never).is_err());
        fs::write(&a, b"das ist kein zip").unwrap();
        assert!(extract_zip(&a, &dest, &ArchiveLimits::default(), &never).is_err());
        let _ = fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn zip_symlink_entry_is_rejected() {
        let d = tmp("zsym");
        let a = d.join("a.zip");
        let mut w = zip::ZipWriter::new(File::create(&a).unwrap());
        w.add_symlink(
            "link",
            "/etc/passwd",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        w.finish().unwrap();
        let dest = d.join("out");
        fs::create_dir_all(&dest).unwrap();
        let err = extract_zip(&a, &dest, &ArchiveLimits::default(), &never).unwrap_err();
        assert!(err.contains("Link"), "{err}");
        assert!(!dest.join("link").exists());
        let _ = fs::remove_dir_all(&d);
    }

    fn tar_with(
        path: &Path,
        build: impl FnOnce(&mut tar::Builder<flate2::write::GzEncoder<File>>),
    ) {
        let enc = flate2::write::GzEncoder::new(
            File::create(path).unwrap(),
            flate2::Compression::default(),
        );
        let mut b = tar::Builder::new(enc);
        build(&mut b);
        b.into_inner().unwrap().finish().unwrap();
    }

    #[test]
    fn tar_symlink_hardlink_and_traversal_are_rejected() {
        for (kind, name) in [
            (tar::EntryType::Symlink, "link"),
            (tar::EntryType::Link, "hard"),
        ] {
            let d = tmp("tar");
            let a = d.join("a.tar.gz");
            tar_with(&a, |b| {
                let mut h = tar::Header::new_gnu();
                h.set_entry_type(kind);
                h.set_size(0);
                h.set_link_name("/etc/passwd").unwrap();
                h.set_path(name).unwrap();
                h.set_cksum();
                b.append(&h, std::io::empty()).unwrap();
            });
            let dest = d.join("out");
            fs::create_dir_all(&dest).unwrap();
            let err = extract_tar(&a, &dest, true, &ArchiveLimits::default(), &never).unwrap_err();
            assert!(err.contains("Link"), "{err}");
            let _ = fs::remove_dir_all(&d);
        }
        // Traversal: Header-Pfad manuell setzen (die API verbietet `..` normalerweise).
        let d = tmp("tar2");
        let a = d.join("a.tar.gz");
        tar_with(&a, |b| {
            let mut h = tar::Header::new_gnu();
            h.set_size(1);
            h.set_mode(0o644);
            let name = b"../evil.txt";
            h.as_old_mut().name[..name.len()].copy_from_slice(name);
            h.set_cksum();
            b.append(&h, b"x".as_slice()).unwrap();
        });
        let dest = d.join("out");
        fs::create_dir_all(&dest).unwrap();
        assert!(
            extract_tar(&a, &dest, true, &ArchiveLimits::default(), &never)
                .unwrap_err()
                .contains("Path Traversal")
        );
        assert!(!d.join("evil.txt").exists());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn cancel_aborts_extraction() {
        let d = tmp("cancel");
        let a = d.join("a.zip");
        zip_with(&a, &[("a", b"1")]);
        let dest = d.join("out");
        fs::create_dir_all(&dest).unwrap();
        let err = extract_zip(&a, &dest, &ArchiveLimits::default(), &|| true).unwrap_err();
        assert!(err.contains("abgebrochen"));
        let _ = fs::remove_dir_all(&d);
    }
}

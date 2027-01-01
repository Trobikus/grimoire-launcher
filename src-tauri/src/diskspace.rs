//! Freier Speicherplatz: Prüfung vor Download und Installation.
//!
//! Ohne zusätzliche Abhängigkeit: unter Windows `GetDiskFreeSpaceExW`, sonst `statvfs`. Kann der
//! Speicherplatz nicht ermittelt werden (exotisches Dateisystem, Netzlaufwerk), wird nicht blockiert –
//! dann greift wie bisher die Fehlermeldung beim Schreiben.

use std::path::{Path, PathBuf};

/// Reserve, die nach dem Vorgang frei bleiben soll (Journal, Library, Dateisystem-Overhead).
pub const MARGIN_BYTES: u64 = 64 * 1024 * 1024;

/// Ein Laufwerk (bzw. Dateisystem) mit seinem freien Platz.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volume {
    /// Kennung, an der zwei Pfade auf demselben Laufwerk erkannt werden.
    pub id: String,
    /// Für den Nutzer freier Platz in Bytes.
    pub free: u64,
    /// Anzeigename für Meldungen (Laufwerk bzw. Ordner).
    pub label: String,
}

/// Der nächste existierende Ordner auf dem Weg nach oben (der Zielordner existiert vor der Installation oft noch nicht).
fn existing_ancestor(path: &Path) -> Option<PathBuf> {
    path.ancestors().find(|p| p.is_dir()).map(Path::to_path_buf)
}

/// Laufwerk, auf dem `path` liegt bzw. angelegt würde. `None`, wenn es sich nicht ermitteln lässt.
pub fn volume_of(path: &Path) -> Option<Volume> {
    let dir = existing_ancestor(path)?;
    platform::volume(&dir)
}

/// Freier Platz am Ort `path` in Bytes.
pub fn free_bytes(path: &Path) -> Option<u64> {
    volume_of(path).map(|v| v.free)
}

#[cfg(unix)]
mod platform {
    use super::Volume;
    use std::{ffi::CString, os::unix::{ffi::OsStrExt, fs::MetadataExt}, path::Path};

    pub fn volume(dir: &Path) -> Option<Volume> {
        let c_path = CString::new(dir.as_os_str().as_bytes()).ok()?;
        let mut stat = std::mem::MaybeUninit::<libc::statvfs>::zeroed();
        // SAFETY: `c_path` ist ein gültiger, nullterminierter Pfad; `stat` zeigt auf ausreichend großen Speicher.
        let rc = unsafe { libc::statvfs(c_path.as_ptr(), stat.as_mut_ptr()) };
        if rc != 0 {
            return None;
        }
        // SAFETY: `statvfs` hat die Struktur bei Rückgabewert 0 vollständig gefüllt.
        let stat = unsafe { stat.assume_init() };
        #[allow(clippy::unnecessary_cast)] // Feldtypen unterscheiden sich je nach Plattform.
        let free = (stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64);
        let dev = std::fs::metadata(dir).ok()?.dev();
        Some(Volume { id: dev.to_string(), free, label: dir.display().to_string() })
    }
}

#[cfg(windows)]
mod platform {
    use super::Volume;
    use std::{os::windows::ffi::OsStrExt, path::Path};
    use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetVolumePathNameW};

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
    }

    pub fn volume(dir: &Path) -> Option<Volume> {
        let dir_w = wide(dir);
        let mut free: u64 = 0;
        // SAFETY: `dir_w` ist nullterminiert; `free` ist ein gültiges Ziel, die übrigen Ausgaben sind optional.
        let ok = unsafe { GetDiskFreeSpaceExW(dir_w.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
        if ok == 0 {
            return None;
        }
        let mut root = [0u16; 512];
        // SAFETY: `root` ist ein gültiger Puffer der angegebenen Länge.
        let ok = unsafe { GetVolumePathNameW(dir_w.as_ptr(), root.as_mut_ptr(), root.len() as u32) };
        let root_name = if ok != 0 {
            let len = root.iter().position(|&c| c == 0).unwrap_or(root.len());
            String::from_utf16_lossy(&root[..len])
        } else {
            // Ohne Laufwerkswurzel gilt der Ordner selbst als Kennung (zwei Ordner gelten dann als getrennt).
            dir.display().to_string()
        };
        Some(Volume { id: root_name.to_lowercase(), free, label: root_name.trim_end_matches('\\').to_string() })
    }
}

#[cfg(not(any(unix, windows)))]
mod platform {
    use super::Volume;
    pub fn volume(_dir: &std::path::Path) -> Option<Volume> {
        None
    }
}

/// „1,2 GB“, „345 MB“ – für Fehlermeldungen.
pub fn format_bytes(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let mb = bytes as f64 / MB;
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0).replace('.', ",")
    } else if mb >= 1.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

/// Prüft, ob für Download (`need_download` Bytes am Download-Ort) und Installation (`need_install` Bytes am
/// Installationsort) genug Platz frei ist. Liegen beide Orte auf demselben Laufwerk, muss die Summe passen.
/// Ein nicht ermittelbares Laufwerk (`None`) blockiert nicht.
pub fn ensure_space(
    download: Option<&Volume>,
    need_download: u64,
    install: Option<&Volume>,
    need_install: u64,
) -> Result<(), String> {
    let shortage = |volume: &Volume, need: u64, what: &str| -> Result<(), String> {
        let required = need.saturating_add(MARGIN_BYTES);
        if need > 0 && volume.free < required {
            return Err(format!(
                "Nicht genug Speicherplatz auf {} ({what}): benötigt werden etwa {}, frei sind {}. Gib Speicher frei oder wähle in den Einstellungen einen anderen Installationsordner.",
                volume.label,
                format_bytes(required),
                format_bytes(volume.free)
            ));
        }
        Ok(())
    };
    match (download, install) {
        (Some(d), Some(i)) if d.id == i.id => shortage(d, need_download.saturating_add(need_install), "Download und Installation"),
        _ => {
            if let Some(d) = download {
                shortage(d, need_download, "Download")?;
            }
            if let Some(i) = install {
                shortage(i, need_install, "Installation")?;
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vol(id: &str, free: u64) -> Volume {
        Volume { id: id.into(), free, label: format!("{id}:") }
    }
    const GB: u64 = 1024 * 1024 * 1024;

    #[test]
    fn enough_space_passes() {
        assert!(ensure_space(Some(&vol("c", 10 * GB)), GB, Some(&vol("d", 10 * GB)), 2 * GB).is_ok());
        assert!(ensure_space(Some(&vol("c", 10 * GB)), GB, Some(&vol("c", 10 * GB)), 2 * GB).is_ok());
    }

    #[test]
    fn same_volume_needs_the_sum() {
        // Je 2 GB passen einzeln auf 3 GB, zusammen nicht.
        let c = vol("c", 3 * GB);
        let err = ensure_space(Some(&c), 2 * GB, Some(&c), 2 * GB).unwrap_err();
        assert!(err.contains("Nicht genug Speicherplatz auf c:"), "{err}");
        assert!(err.contains("frei sind 3,0 GB"), "{err}");
        // Auf getrennten Laufwerken reicht es.
        assert!(ensure_space(Some(&c), 2 * GB, Some(&vol("d", 3 * GB)), 2 * GB).is_ok());
    }

    #[test]
    fn each_volume_is_checked_with_a_margin() {
        let err = ensure_space(Some(&vol("c", GB)), GB, Some(&vol("d", 10 * GB)), GB).unwrap_err();
        assert!(err.contains("(Download)"), "die Reserve fehlt: {err}");
        let err = ensure_space(Some(&vol("c", 10 * GB)), GB, Some(&vol("d", GB / 2)), GB).unwrap_err();
        assert!(err.contains("(Installation)"), "{err}");
    }

    #[test]
    fn unknown_volumes_and_finished_downloads_never_block() {
        assert!(ensure_space(None, 100 * GB, None, 100 * GB).is_ok());
        // Download bereits vollständig (0 Bytes offen): ein volles Download-Laufwerk stört nicht mehr.
        assert!(ensure_space(Some(&vol("c", 0)), 0, Some(&vol("d", 10 * GB)), GB).is_ok());
    }

    #[test]
    fn bytes_are_formatted_in_german() {
        assert_eq!(format_bytes(1536 * 1024 * 1024), "1,5 GB");
        assert_eq!(format_bytes(345 * 1024 * 1024), "345 MB");
        assert_eq!(format_bytes(2048), "2 KB");
    }

    #[test]
    fn free_space_of_a_real_folder_is_known_even_for_missing_subfolders() {
        let dir = std::env::temp_dir();
        let here = volume_of(&dir).expect("Temp-Ordner hat ein Laufwerk");
        let nested = volume_of(&dir.join("gibt-es-nicht").join("tiefer")).expect("nächster existierender Ordner zählt");
        assert_eq!(here.id, nested.id);
        assert!(free_bytes(&dir).is_some());
    }
}

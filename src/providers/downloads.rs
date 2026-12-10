// Vigila la carpeta de descargas: archivos más recientes por mtime.
use std::fs;
use std::path::Path;
use std::time::SystemTime;

/// (nombre, fecha de modificación) del archivo más nuevo de ~/Downloads.
pub fn newest() -> Option<(String, SystemTime)> {
    recent(1).pop()
}

/// Los `n` archivos más nuevos de ~/Downloads, el más reciente primero.
pub fn recent(n: usize) -> Vec<(String, SystemTime)> {
    dirs::download_dir()
        .map(|d| recent_in(&d, n))
        .unwrap_or_default()
}

fn recent_in(dir: &Path, n: usize) -> Vec<(String, SystemTime)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<_> = entries
        .flatten()
        .filter_map(|e| {
            let md = e.metadata().ok().filter(|m| m.is_file())?;
            Some((e.file_name().to_string_lossy().into_owned(), md.modified().ok()?))
        })
        .collect();
    files.sort_by_key(|(_, t)| std::cmp::Reverse(*t));
    files.truncate(n);
    files
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn recent_sorts_by_mtime_and_skips_dirs() {
        let dir = std::env::temp_dir().join(format!("isla-dl-{}", std::process::id()));
        fs::create_dir_all(dir.join("carpeta")).unwrap();
        for (name, secs) in [("b.txt", 200), ("a.txt", 300), ("c.txt", 100)] {
            let f = fs::File::create(dir.join(name)).unwrap();
            f.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(secs))
                .unwrap();
        }
        let names: Vec<_> = recent_in(&dir, 2).into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["a.txt", "b.txt"]);
        let _ = fs::remove_dir_all(&dir);
    }
}

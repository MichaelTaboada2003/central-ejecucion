use crate::domain::{CleanupPreview, DiskEntry, DiskReport};
use std::fs;
use std::path::{Path, PathBuf};

/// Nombres que siempre se pueden volver a generar. Se comparte con el borrado
/// seguro de proyectos: un fichero ignorado por git que NO esté en esta lista
/// (un `.env`, unas credenciales, una base de datos local) no está en GitHub y
/// no se puede recuperar.
pub const REGENERABLE_NAMES: [&str; 12] = [
    "node_modules", ".venv", "venv", "dist", "build", ".next", ".astro", "target", ".cache",
    ".pytest_cache", "__pycache__", ".turbo",
];

const CLEANABLE_DIRECTORIES: [(&str, &str); 10] = [
    ("node_modules", "Dependencias Node"),
    (".venv", "Entorno virtual Python"),
    ("venv", "Entorno virtual Python"),
    ("dist", "Salida de distribución"),
    ("build", "Salida de build"),
    (".next", "Caché y build de Next.js"),
    (".astro", "Caché de Astro"),
    ("target", "Artefactos de Rust"),
    (".cache", "Caché del proyecto"),
    (".pytest_cache", "Caché de pruebas Python"),
];

/// Informe completo en un único recorrido del árbol: los directorios limpiables
/// y el resto del proyecto se miden a la vez.
pub fn disk_report(project_id: &str, root: &Path) -> Result<DiskReport, String> {
    let mut entries = cleanable_candidates(root)?;
    let mut paths: Vec<PathBuf> = entries.iter().map(|entry| root.join(&entry.target)).collect();
    let mut loose_files = 0_u64;
    if root.exists() {
        let children = fs::read_dir(root)
            .map_err(|error| format!("No se pudo leer el directorio {}: {error}", root.display()))?;
        for child in children.filter_map(Result::ok) {
            if entries.iter().any(|entry| child.file_name() == entry.target.as_str()) {
                continue;
            }
            // Los enlaces simbólicos no se siguen: lo que hay al otro lado no
            // ocupa espacio en este proyecto.
            let Ok(kind) = child.file_type() else { continue };
            if kind.is_dir() {
                paths.push(child.path());
            } else if kind.is_file() {
                loose_files = loose_files.saturating_add(child.metadata().map(|meta| meta.len()).unwrap_or(0));
            }
        }
    }
    let sizes = walk::directory_sizes(&paths);
    for (entry, bytes) in entries.iter_mut().zip(&sizes) {
        entry.bytes = *bytes;
    }
    let total_bytes = sizes.iter().fold(loose_files, |total, bytes| total.saturating_add(*bytes));
    Ok(DiskReport { project_id: project_id.into(), total_bytes, entries })
}

pub fn cleanup_preview(project_id: &str, root: &Path) -> Result<CleanupPreview, String> {
    let entries = cleanable_entries(root)?;
    let total_bytes = entries.iter().map(|entry| entry.bytes).sum();
    Ok(CleanupPreview { project_id: project_id.into(), total_bytes, entries, dry_run: true })
}

pub fn clean_targets(root: &Path, requested_targets: &[String]) -> Result<(Vec<String>, u64), String> {
    if requested_targets.is_empty() {
        return Err("Selecciona al menos un directorio regenerable para limpiar.".into());
    }
    let entries = cleanable_entries(root)?;
    // Se comparan conjuntos, no longitudes: un destino repetido en la petición
    // hacía fallar la limpieza como si fuera un destino desconocido.
    let mut requested: Vec<&String> = requested_targets.iter().collect();
    requested.sort();
    requested.dedup();
    if let Some(unknown) = requested.iter().find(|target| !entries.iter().any(|entry| entry.target == ***target)) {
        return Err(format!(
            "La solicitud contiene un destino que no pertenece a la vista previa segura del proyecto: {unknown}"
        ));
    }
    let selected = entries
        .iter()
        .filter(|entry| requested.iter().any(|target| **target == entry.target))
        .collect::<Vec<_>>();

    let mut deleted = Vec::new();
    let mut released = 0_u64;
    for entry in selected {
        let path = root.join(&entry.target);
        validate_deletion_target(root, &path)?;
        fs::remove_dir_all(&path).map_err(|error| format!("No se pudo eliminar {}: {error}", path.display()))?;
        deleted.push(entry.path.clone());
        released += entry.bytes;
    }
    Ok((deleted, released))
}

/// Directorios regenerables presentes y validados, todavía sin medir.
fn cleanable_candidates(root: &Path) -> Result<Vec<DiskEntry>, String> {
    let mut entries = Vec::new();
    for (target, label) in CLEANABLE_DIRECTORIES {
        let candidate = root.join(target);
        if candidate.exists() {
            validate_deletion_target(root, &candidate)?;
            entries.push(DiskEntry {
                target: target.to_string(),
                label: label.to_string(),
                path: candidate.to_string_lossy().to_string(),
                bytes: 0,
                regenerable: true,
            });
        }
    }
    Ok(entries)
}

fn cleanable_entries(root: &Path) -> Result<Vec<DiskEntry>, String> {
    let mut entries = cleanable_candidates(root)?;
    let paths: Vec<PathBuf> = entries.iter().map(|entry| root.join(&entry.target)).collect();
    for (entry, bytes) in entries.iter_mut().zip(walk::directory_sizes(&paths)) {
        entry.bytes = bytes;
    }
    Ok(entries)
}

fn validate_deletion_target(root: &Path, candidate: &Path) -> Result<(), String> {
    if !candidate.starts_with(root) || candidate == root {
        return Err("Operación bloqueada: la ruta está fuera del proyecto registrado.".into());
    }
    let metadata = fs::symlink_metadata(candidate)
        .map_err(|error| format!("No se pudo inspeccionar {}: {error}", candidate.display()))?;
    if metadata.file_type().is_symlink() {
        return Err(format!("Operación bloqueada: {} es un enlace simbólico.", candidate.display()));
    }
    if !metadata.is_dir() {
        return Err(format!("Operación bloqueada: {} no es un directorio.", candidate.display()));
    }
    let canonical_root = fs::canonicalize(root).map_err(|error| format!("No se pudo validar la raíz: {error}"))?;
    let canonical_candidate = fs::canonicalize(candidate).map_err(|error| format!("No se pudo validar la ruta candidata: {error}"))?;
    if !canonical_candidate.starts_with(&canonical_root) {
        return Err("Operación bloqueada: un enlace resolvió fuera de la raíz registrada.".into());
    }
    Ok(())
}

/// Medición de árboles de directorios repartida entre varios hilos.
mod walk {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Condvar, Mutex};

    /// Más hilos que esto no aceleran: el límite pasa a ser el propio APFS.
    const MAX_WORKERS: usize = 8;

    struct Pending {
        /// Directorios por leer, con el índice de la raíz a la que pertenecen.
        directories: Vec<(usize, PathBuf)>,
        /// Hilos con un directorio entre manos, que aún puede aportar más.
        active: usize,
    }

    /// Bytes de los ficheros normales que hay bajo cada raíz. No sigue enlaces
    /// simbólicos y pasa por alto lo que no se puede leer.
    pub fn directory_sizes(roots: &[PathBuf]) -> Vec<u64> {
        if roots.is_empty() {
            return Vec::new();
        }
        let totals: Vec<AtomicU64> = roots.iter().map(|_| AtomicU64::new(0)).collect();
        let pending = Mutex::new(Pending { directories: roots.iter().cloned().enumerate().collect(), active: 0 });
        let wake = Condvar::new();
        let workers = std::thread::available_parallelism().map_or(4, usize::from).min(MAX_WORKERS);
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    let mut buffer = vec![0u64; 16 * 1024];
                    let mut found = Vec::new();
                    loop {
                        let (root, directory) = {
                            let mut queue = pending.lock().unwrap_or_else(|error| error.into_inner());
                            loop {
                                if let Some(next) = queue.directories.pop() {
                                    queue.active += 1;
                                    break next;
                                }
                                if queue.active == 0 {
                                    return;
                                }
                                queue = wake.wait(queue).unwrap_or_else(|error| error.into_inner());
                            }
                        };
                        let bytes = read_directory(&directory, &mut buffer, &mut found);
                        totals[root].fetch_add(bytes, Ordering::Relaxed);
                        let mut queue = pending.lock().unwrap_or_else(|error| error.into_inner());
                        queue.active -= 1;
                        queue.directories.extend(found.drain(..).map(|path| (root, path)));
                        // Avisar solo si hay trabajo que repartir o si se acabó.
                        if queue.directories.len() > 1 || (queue.active == 0 && queue.directories.is_empty()) {
                            wake.notify_all();
                        }
                    }
                });
            }
        });
        totals.into_iter().map(AtomicU64::into_inner).collect()
    }

    fn read_directory_portable(directory: &Path, found: &mut Vec<PathBuf>) -> u64 {
        let Ok(children) = std::fs::read_dir(directory) else { return 0 };
        let mut bytes = 0_u64;
        for child in children.filter_map(Result::ok) {
            let Ok(kind) = child.file_type() else { continue };
            if kind.is_dir() {
                found.push(child.path());
            } else if kind.is_file() {
                bytes = bytes.saturating_add(child.metadata().map(|meta| meta.len()).unwrap_or(0));
            }
        }
        bytes
    }

    #[cfg(not(target_os = "macos"))]
    fn read_directory(directory: &Path, _buffer: &mut [u64], found: &mut Vec<PathBuf>) -> u64 {
        read_directory_portable(directory, found)
    }

    /// `getattrlistbulk` devuelve nombre, tipo y tamaño de cientos de entradas
    /// por llamada; la vía portable hace un `lstat` por cada fichero.
    #[cfg(target_os = "macos")]
    fn read_directory(directory: &Path, buffer: &mut [u64], found: &mut Vec<PathBuf>) -> u64 {
        use std::os::fd::AsRawFd;
        use std::os::unix::ffi::OsStrExt;

        const CMN_NAME: u32 = 0x0000_0001;
        const CMN_OBJTYPE: u32 = 0x0000_0008;
        const CMN_ERROR: u32 = 0x2000_0000;
        const CMN_RETURNED: u32 = 0x8000_0000;
        const FILE_DATALENGTH: u32 = 0x0000_0200;
        const TYPE_FILE: u32 = 1;
        const TYPE_DIRECTORY: u32 = 2;

        let Ok(handle) = std::fs::File::open(directory) else { return 0 };
        let mut request = libc::attrlist {
            bitmapcount: libc::ATTR_BIT_MAP_COUNT,
            reserved: 0,
            commonattr: CMN_RETURNED | CMN_NAME | CMN_OBJTYPE | CMN_ERROR,
            volattr: 0,
            dirattr: 0,
            fileattr: FILE_DATALENGTH,
            forkattr: 0,
        };
        let already_found = found.len();
        let mut total = 0_u64;
        loop {
            // SAFETY: `buffer` está alineado a 8 y se informa de su tamaño real;
            // el núcleo solo escribe dentro de él.
            let count = unsafe {
                libc::getattrlistbulk(
                    handle.as_raw_fd(),
                    (&mut request as *mut libc::attrlist).cast(),
                    buffer.as_mut_ptr().cast(),
                    std::mem::size_of_val(buffer),
                    0,
                )
            };
            if count == 0 {
                return total;
            }
            if count < 0 {
                // Un sistema de ficheros sin soporte: se repite por la vía lenta.
                found.truncate(already_found);
                return read_directory_portable(directory, found);
            }
            // SAFETY: relectura del mismo búfer, ya inicializado, como bytes.
            let bytes = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), std::mem::size_of_val(buffer)) };
            let word = |offset: usize| -> u32 {
                bytes.get(offset..offset + 4).map_or(0, |raw| u32::from_ne_bytes([raw[0], raw[1], raw[2], raw[3]]))
            };
            let mut entry = 0;
            for _ in 0..count {
                let length = word(entry) as usize;
                if length == 0 {
                    break;
                }
                let common = word(entry + 4);
                let file = word(entry + 4 + 12);
                let mut cursor = entry + 4 + 20;
                let mut failed = false;
                if common & CMN_ERROR != 0 {
                    failed = word(cursor) != 0;
                    cursor += 4;
                }
                let mut name: &[u8] = &[];
                if common & CMN_NAME != 0 {
                    // La referencia guarda un desplazamiento desde sí misma y una
                    // longitud que incluye el cero final.
                    let start = cursor + word(cursor) as usize;
                    let size = (word(cursor + 4) as usize).saturating_sub(1);
                    name = bytes.get(start..start + size).unwrap_or(&[]);
                    cursor += 8;
                }
                let mut kind = 0;
                if common & CMN_OBJTYPE != 0 {
                    kind = word(cursor);
                    cursor += 4;
                }
                if !failed && kind == TYPE_DIRECTORY && !name.is_empty() {
                    found.push(directory.join(std::ffi::OsStr::from_bytes(name)));
                } else if !failed && kind == TYPE_FILE && file & FILE_DATALENGTH != 0 {
                    total = total.saturating_add(u64::from(word(cursor)) | (u64::from(word(cursor + 4)) << 32));
                }
                entry += length;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn only_known_regenerable_directories_can_be_cleaned() {
        let directory = tempdir().expect("tempdir");
        let node_modules = directory.path().join("node_modules");
        fs::create_dir(&node_modules).expect("node_modules");
        fs::write(node_modules.join("fixture.txt"), "content").expect("fixture");
        fs::write(directory.path().join(".env"), "SECRET=never-touch").expect("env");
        let preview = cleanup_preview("project", directory.path()).expect("preview");
        assert_eq!(preview.entries.len(), 1);
        assert!(clean_targets(directory.path(), &[".env".into()]).is_err());
        assert!(clean_targets(directory.path(), &["node_modules".into(), "dist".into()]).is_err());
        // Un destino repetido sigue siendo un único borrado válido.
        clean_targets(directory.path(), &["node_modules".into(), "node_modules".into()]).expect("clean node modules");
        assert!(directory.path().join(".env").exists());
        assert!(!directory.path().join("node_modules").exists());
    }

    /// El recorrido rápido tiene que dar la misma cifra que uno ingenuo.
    #[test]
    fn parallel_walk_matches_a_plain_walk() {
        let directory = tempdir().expect("tempdir");
        let modules = directory.path().join("node_modules");
        for package in 0..40 {
            let nested = modules.join(format!("paquete-ñ-{package}/dist/deep"));
            fs::create_dir_all(&nested).expect("dirs");
            for number in 0..30 {
                fs::write(nested.join(format!("archivo {number}.js")), vec![b'x'; package * 7 + number]).expect("file");
            }
        }
        fs::create_dir_all(directory.path().join("src/vacio")).expect("src");
        fs::write(directory.path().join("src/main.ts"), "let a = 1").expect("main");
        fs::write(directory.path().join("README.md"), "hola").expect("readme");
        #[cfg(unix)]
        std::os::unix::fs::symlink("/usr", directory.path().join("enlace")).expect("symlink");

        let plain = |path: &Path| -> u64 {
            walkdir::WalkDir::new(path)
                .into_iter()
                .filter_map(Result::ok)
                .filter(|entry| entry.file_type().is_file())
                .map(|entry| entry.metadata().expect("metadata").len())
                .sum()
        };
        let report = disk_report("p", directory.path()).expect("report");
        assert_eq!(report.total_bytes, plain(directory.path()));
        assert_eq!(report.entries.len(), 1);
        assert_eq!(report.entries[0].bytes, plain(&modules));
    }
}

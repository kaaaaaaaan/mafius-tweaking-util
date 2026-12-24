//! Universal GPU shader-cache scanner + cleaner.
//!
//! Safety model:
//! * Only the fixed allowlist below, each resolved strictly under `%LOCALAPPDATA%`, is ever touched.
//! * The parent cache folders themselves are never deleted — only the files (and emptied
//!   sub-folders) inside them.
//! * Symlinks / junctions are never followed (they are skipped and counted as skipped).
//! * Locked / in-use files (and any other I/O failure) are skipped gracefully, never an error.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// `(display label, path relative to %LOCALAPPDATA%)`.
pub const SHADER_CACHE_ALLOWLIST: &[(&str, &str)] = &[
    ("DirectX shader cache", r"D3DSCache"),
    ("NVIDIA DXCache", r"NVIDIA\DXCache"),
    ("NVIDIA GLCache", r"NVIDIA\GLCache"),
    ("NVIDIA NV_Cache", r"NVIDIA Corporation\NV_Cache"),
    ("AMD DxCache", r"AMD\DxCache"),
    ("AMD DxcCache", r"AMD\DxcCache"),
    ("AMD GLCache", r"AMD\GLCache"),
    ("Intel ShaderCache", r"Intel\ShaderCache"),
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShaderCacheDirInfo {
    pub label: String,
    pub rel_path: String,
    pub exists: bool,
    pub file_count: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShaderCacheScan {
    pub local_app_data_found: bool,
    pub dirs: Vec<ShaderCacheDirInfo>,
    pub total_files: u64,
    pub total_bytes: u64,
    pub total_mb: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShaderCacheCleanResult {
    pub deleted_files: u64,
    pub skipped_files: u64,
    pub freed_bytes: u64,
    pub freed_mb: f64,
    pub dirs: Vec<ShaderCacheDirInfo>,
    pub message: String,
}

pub fn bytes_to_mb(bytes: u64) -> f64 {
    ((bytes as f64 / 1_048_576.0) * 10.0).round() / 10.0
}

/// Abstraction over file deletion so "locked file" behaviour is deterministic in tests.
pub trait FileRemover {
    fn remove_file(&self, path: &Path) -> io::Result<()>;
}

pub struct StdFileRemover;

#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

#[cfg(windows)]
pub(crate) fn has_reparse_point_attr(file_attributes: u32) -> bool {
    (file_attributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0
}

/// Returns `true` for any symbolic link or Windows NTFS reparse point (including directory
/// junctions and volume mount points).
fn is_reparse_point(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if has_reparse_point_attr(meta.file_attributes()) {
            return true;
        }
    }
    false
}

impl FileRemover for StdFileRemover {
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        // Never follow a symlink or reparse point when deleting or altering permissions.
        let meta = fs::symlink_metadata(path)?;
        if is_reparse_point(&meta) || !meta.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Refusing to remove symlink, reparse point, or non-file",
            ));
        }
        match fs::remove_file(path) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                // Read-only attribute: clear it once and retry. A truly locked file still fails.
                let mut perms = meta.permissions();
                if perms.readonly() {
                    #[allow(clippy::permissions_set_readonly_false)]
                    perms.set_readonly(false);
                    if fs::set_permissions(path, perms).is_ok() {
                        // Re-verify before retry to narrow any TOCTOU swap window.
                        if let Ok(recheck) = fs::symlink_metadata(path) {
                            if !is_reparse_point(&recheck) && recheck.file_type().is_file() {
                                return fs::remove_file(path);
                            }
                        }
                    }
                }
                Err(e)
            }
            other => other,
        }
    }
}

/// Resolves the allowlisted cache directories strictly under `local_app_data`.
pub fn resolve_allowlisted_dirs(local_app_data: &Path) -> Vec<(&'static str, &'static str, PathBuf)> {
    SHADER_CACHE_ALLOWLIST
        .iter()
        .map(|(label, rel)| (*label, *rel, local_app_data.join(rel)))
        .collect()
}

fn local_app_data_valid(local_app_data: &Path) -> bool {
    local_app_data.is_absolute() && local_app_data.is_dir()
}

/// `true` when `path` is a real directory (not a symlink, junction, or reparse point).
fn is_real_dir(path: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Ok(m) => m.is_dir() && !is_reparse_point(&m),
        Err(_) => false,
    }
}

/// Validates that every path component from `local_app_data` down to `rel` is a real,
/// non-reparse directory AND that the canonicalized target remains strictly inside the
/// canonicalized `local_app_data` root.
fn resolve_safe_cache_root(local_app_data: &Path, rel: &str) -> Option<PathBuf> {
    let mut cur = local_app_data.to_path_buf();
    for seg in rel.split(['\\', '/']).filter(|s| !s.is_empty()) {
        if seg == "." || seg == ".." {
            return None;
        }
        cur.push(seg);
        if !is_real_dir(&cur) {
            return None;
        }
    }
    if !cur.starts_with(local_app_data) {
        return None;
    }
    let canon_base = fs::canonicalize(local_app_data).ok()?;
    let canon_root = fs::canonicalize(&cur).ok()?;
    if !canon_root.starts_with(&canon_base) {
        return None;
    }
    Some(cur)
}

struct Walk {
    /// Files discovered as `(path, size)`.
    files: Vec<(PathBuf, u64)>,
    /// Directories below the root (for pruning), in discovery order.
    subdirs: Vec<PathBuf>,
    /// Symlinks/junctions encountered (never followed).
    skipped_links: u64,
}

fn walk_dir(root: &Path) -> Walk {
    let mut walk = Walk {
        files: Vec::new(),
        subdirs: Vec::new(),
        skipped_links: 0,
    };
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            let ft = meta.file_type();
            if is_reparse_point(&meta) {
                walk.skipped_links += 1;
            } else if ft.is_dir() {
                walk.subdirs.push(path.clone());
                stack.push(path);
            } else if ft.is_file() {
                walk.files.push((path, meta.len()));
            }
        }
    }
    walk
}

/// Read-only scan of every allowlisted cache directory.
pub fn scan_shader_caches(local_app_data: &Path) -> ShaderCacheScan {
    if !local_app_data_valid(local_app_data) {
        return ShaderCacheScan {
            local_app_data_found: false,
            dirs: Vec::new(),
            total_files: 0,
            total_bytes: 0,
            total_mb: 0.0,
        };
    }
    let mut dirs = Vec::new();
    let mut total_files = 0u64;
    let mut total_bytes = 0u64;
    for (label, rel, _path) in resolve_allowlisted_dirs(local_app_data) {
        let Some(path) = resolve_safe_cache_root(local_app_data, rel) else {
            dirs.push(ShaderCacheDirInfo {
                label: label.to_string(),
                rel_path: rel.to_string(),
                exists: false,
                file_count: 0,
                total_bytes: 0,
            });
            continue;
        };
        let walk = walk_dir(&path);
        let bytes: u64 = walk.files.iter().map(|(_, s)| *s).sum();
        total_files += walk.files.len() as u64;
        total_bytes += bytes;
        dirs.push(ShaderCacheDirInfo {
            label: label.to_string(),
            rel_path: rel.to_string(),
            exists: true,
            file_count: walk.files.len() as u64,
            total_bytes: bytes,
        });
    }
    ShaderCacheScan {
        local_app_data_found: true,
        dirs,
        total_files,
        total_bytes,
        total_mb: bytes_to_mb(total_bytes),
    }
}

pub fn clean_shader_caches(local_app_data: &Path) -> Result<ShaderCacheCleanResult, String> {
    clean_shader_caches_with(local_app_data, &StdFileRemover)
}

/// Deletes the files inside the allowlisted cache folders. Parent cache folders are preserved;
/// locked/unremovable files are skipped and counted.
pub fn clean_shader_caches_with(
    local_app_data: &Path,
    remover: &dyn FileRemover,
) -> Result<ShaderCacheCleanResult, String> {
    if !local_app_data_valid(local_app_data) {
        return Err("%LOCALAPPDATA% could not be resolved to an existing absolute folder.".to_string());
    }
    let mut deleted = 0u64;
    let mut skipped = 0u64;
    let mut freed = 0u64;
    let mut dirs = Vec::new();

    for (label, rel, _root) in resolve_allowlisted_dirs(local_app_data) {
        // Hard guard: every intermediate and leaf component must be a real, non-reparse dir
        // whose canonicalized path stays strictly inside canonicalized LOCALAPPDATA.
        let Some(root) = resolve_safe_cache_root(local_app_data, rel) else {
            dirs.push(ShaderCacheDirInfo {
                label: label.to_string(),
                rel_path: rel.to_string(),
                exists: false,
                file_count: 0,
                total_bytes: 0,
            });
            continue;
        };
        let walk = walk_dir(&root);
        skipped += walk.skipped_links;
        let mut dir_deleted = 0u64;
        let mut dir_freed = 0u64;
        for (path, size) in &walk.files {
            match remover.remove_file(path) {
                Ok(()) => {
                    dir_deleted += 1;
                    dir_freed += *size;
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(_) => skipped += 1,
            }
        }
        // Prune sub-folders that became empty (deepest first). `remove_dir` refuses non-empty
        // folders, and the cache root itself is never in `subdirs`.
        let mut subdirs = walk.subdirs;
        subdirs.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
        for sub in subdirs {
            if sub != root && sub.starts_with(&root) && is_real_dir(&sub) {
                let _ = fs::remove_dir(&sub);
            }
        }
        deleted += dir_deleted;
        freed += dir_freed;
        dirs.push(ShaderCacheDirInfo {
            label: label.to_string(),
            rel_path: rel.to_string(),
            exists: true,
            file_count: dir_deleted,
            total_bytes: dir_freed,
        });
    }

    let freed_mb = bytes_to_mb(freed);
    Ok(ShaderCacheCleanResult {
        deleted_files: deleted,
        skipped_files: skipped,
        freed_bytes: freed,
        freed_mb,
        dirs,
        message: format!("Freed {freed_mb:.1} MB · skipped {skipped} locked file(s)."),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn write(path: &Path, bytes: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![0xABu8; bytes]).unwrap();
    }

    struct LockedRemover {
        locked: HashSet<PathBuf>,
    }

    impl FileRemover for LockedRemover {
        fn remove_file(&self, path: &Path) -> io::Result<()> {
            if self.locked.contains(path) {
                Err(io::Error::from(io::ErrorKind::PermissionDenied))
            } else {
                fs::remove_file(path)
            }
        }
    }

    #[test]
    fn allowlist_is_exactly_the_eight_user_local_cache_dirs() {
        let rels: Vec<&str> = SHADER_CACHE_ALLOWLIST.iter().map(|(_, r)| *r).collect();
        assert_eq!(
            rels,
            vec![
                r"D3DSCache",
                r"NVIDIA\DXCache",
                r"NVIDIA\GLCache",
                r"NVIDIA Corporation\NV_Cache",
                r"AMD\DxCache",
                r"AMD\DxcCache",
                r"AMD\GLCache",
                r"Intel\ShaderCache",
            ]
        );
        let tmp = tempfile::tempdir().unwrap();
        for (_, _, p) in resolve_allowlisted_dirs(tmp.path()) {
            assert!(p.starts_with(tmp.path()));
            assert!(!p.to_string_lossy().contains(".."));
        }
    }

    #[test]
    fn scan_counts_files_and_mb_without_modifying_anything() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        write(&root.join("D3DSCache").join("a.bin"), 1_048_576);
        write(&root.join("D3DSCache").join("sub").join("b.bin"), 1_048_576);
        write(&root.join("NVIDIA").join("DXCache").join("c.bin"), 524_288);
        write(&root.join("AMD").join("GLCache").join("d.bin"), 524_288);
        // Not allowlisted → must be ignored by the scan.
        write(&root.join("Other").join("keep.bin"), 4_000_000);

        let scan = scan_shader_caches(root);
        assert!(scan.local_app_data_found);
        assert_eq!(scan.total_files, 4);
        assert_eq!(scan.total_bytes, 3_145_728);
        assert!((scan.total_mb - 3.0).abs() < f64::EPSILON);
        assert_eq!(scan.dirs.len(), 8);
        assert!(scan.dirs.iter().find(|d| d.rel_path == r"Intel\ShaderCache").map(|d| !d.exists).unwrap());
        assert!(root.join("D3DSCache").join("a.bin").exists());
    }

    #[test]
    fn cleaning_deletes_files_but_preserves_parent_cache_folders_and_other_data() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        write(&root.join("D3DSCache").join("a.bin"), 2048);
        write(&root.join("D3DSCache").join("nested").join("deep").join("b.bin"), 2048);
        write(&root.join("NVIDIA").join("GLCache").join("x.bin"), 1024);
        write(&root.join("NVIDIA Corporation").join("NV_Cache").join("y.bin"), 1024);
        write(&root.join("NVIDIA").join("keep_config.json"), 64);
        write(&root.join("Other").join("keep.bin"), 64);

        let res = clean_shader_caches(root).expect("clean");
        assert_eq!(res.deleted_files, 4);
        assert_eq!(res.skipped_files, 0);
        assert_eq!(res.freed_bytes, 2048 + 2048 + 1024 + 1024);

        // Parent cache folders survive; emptied sub-folders are pruned.
        assert!(root.join("D3DSCache").is_dir());
        assert!(root.join("NVIDIA").join("GLCache").is_dir());
        assert!(root.join("NVIDIA Corporation").join("NV_Cache").is_dir());
        assert!(!root.join("D3DSCache").join("nested").exists());
        // Everything outside the allowlisted folders is untouched.
        assert!(root.join("NVIDIA").join("keep_config.json").exists());
        assert!(root.join("Other").join("keep.bin").exists());
        assert_eq!(scan_shader_caches(root).total_files, 0);
    }

    #[test]
    fn locked_files_are_skipped_gracefully_without_error() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let locked = root.join("AMD").join("DxCache").join("locked.bin");
        let free = root.join("AMD").join("DxCache").join("free.bin");
        write(&locked, 4096);
        write(&free, 1024);

        let remover = LockedRemover {
            locked: [locked.clone()].into_iter().collect(),
        };
        let res = clean_shader_caches_with(root, &remover).expect("must not error on locked files");
        assert_eq!(res.deleted_files, 1);
        assert_eq!(res.skipped_files, 1);
        assert_eq!(res.freed_bytes, 1024);
        assert!(locked.exists(), "locked file stays");
        assert!(!free.exists());
        assert!(root.join("AMD").join("DxCache").is_dir(), "parent preserved");
        assert!(res.message.contains("skipped 1"));
    }

    #[cfg(windows)]
    #[test]
    fn really_locked_file_on_windows_is_skipped() {
        use std::os::windows::fs::OpenOptionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let locked = root.join("Intel").join("ShaderCache").join("inuse.bin");
        write(&locked, 512);
        write(&root.join("Intel").join("ShaderCache").join("free.bin"), 512);
        // share_mode(0) = exclusive: DeleteFile must fail with a sharing violation.
        let _guard = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&locked)
            .expect("open exclusive");
        let res = clean_shader_caches(root).expect("clean");
        assert_eq!(res.deleted_files, 1);
        assert_eq!(res.skipped_files, 1);
        assert!(locked.exists());
        assert!(root.join("Intel").join("ShaderCache").is_dir());
    }

    #[test]
    fn missing_or_relative_local_app_data_is_rejected_and_never_touches_cwd() {
        assert!(clean_shader_caches(Path::new("")).is_err());
        assert!(clean_shader_caches(Path::new("relative\\path")).is_err());
        let scan = scan_shader_caches(Path::new("Z:\\definitely\\missing"));
        assert!(!scan.local_app_data_found);
        assert_eq!(scan.total_files, 0);
    }

    #[test]
    fn symlinked_cache_roots_are_not_followed() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let outside = tmp.path().join("outside_data");
        write(&outside.join("precious.bin"), 128);
        // Try to create a symlink for D3DSCache → outside (needs privilege on Windows; skip if denied).
        #[cfg(windows)]
        let made = std::os::windows::fs::symlink_dir(&outside, root.join("D3DSCache")).is_ok();
        #[cfg(not(windows))]
        let made = std::os::unix::fs::symlink(&outside, root.join("D3DSCache")).is_ok();
        if !made {
            return;
        }
        let res = clean_shader_caches(root).expect("clean");
        assert_eq!(res.deleted_files, 0);
        assert!(outside.join("precious.bin").exists());
    }

    #[test]
    fn resolve_safe_cache_root_rejects_traversal_and_detects_reparse_attr() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::create_dir_all(root.join("D3DSCache")).unwrap();
        assert!(resolve_safe_cache_root(root, "D3DSCache").is_some());
        assert!(resolve_safe_cache_root(root, r"..\outside").is_none());
        assert!(resolve_safe_cache_root(root, r"D3DSCache\..\D3DSCache").is_none());
        assert!(resolve_safe_cache_root(root, r"NVIDIA\DXCache").is_none());
        #[cfg(windows)]
        {
            assert!(has_reparse_point_attr(0x0410)); // DIRECTORY | REPARSE_POINT (NTFS junction)
            assert!(has_reparse_point_attr(0x0400));
            assert!(!has_reparse_point_attr(0x0010)); // normal DIRECTORY
            assert!(!has_reparse_point_attr(0x0020)); // normal ARCHIVE file
        }
    }

    #[cfg(windows)]
    #[test]
    fn ntfs_junctions_intermediate_and_nested_are_never_followed_or_deleted() {
        use std::process::Command;

        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("LocalAppData");
        let outside = tmp.path().join("OutsideSensitive");
        fs::create_dir_all(&root).unwrap();
        write(&outside.join("DXCache").join("precious_nv.bin"), 256);
        write(&outside.join("precious_nested.bin"), 256);

        // 1. Intermediate junction: %LOCALAPPDATA%\NVIDIA -> OutsideSensitive
        let intermediate_junc = root.join("NVIDIA");
        let Ok(st1) = Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                intermediate_junc.to_str().unwrap(),
                outside.to_str().unwrap(),
            ])
            .output()
        else {
            return;
        };
        if !st1.status.success() {
            // Restricted sandbox environments disallow reparse point creation; skip live NTFS check.
            return;
        }

        // 2. Nested junction inside real cache dir: %LOCALAPPDATA%\D3DSCache\evil_link -> OutsideSensitive
        let d3d = root.join("D3DSCache");
        write(&d3d.join("real_cache.bin"), 512);
        let nested_junc = d3d.join("evil_link");
        let Ok(st2) = Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                nested_junc.to_str().unwrap(),
                outside.to_str().unwrap(),
            ])
            .output()
        else {
            return;
        };
        if !st2.status.success() {
            return;
        }

        let scan = scan_shader_caches(&root);
        // Must count ONLY real_cache.bin (1 file), never files through either junction.
        assert_eq!(scan.total_files, 1);
        assert_eq!(scan.total_bytes, 512);

        let res = clean_shader_caches(&root).expect("clean");
        assert_eq!(res.deleted_files, 1);
        assert_eq!(res.skipped_files, 1, "nested junction must be counted as skipped");
        assert!(!d3d.join("real_cache.bin").exists());
        assert!(d3d.is_dir(), "parent cache dir must survive");
        // Files behind BOTH junctions must remain 100% untouched!
        assert!(outside.join("DXCache").join("precious_nv.bin").exists());
        assert!(outside.join("precious_nested.bin").exists());
        assert!(nested_junc.exists(), "nested junction itself must not be removed into target");
    }
}

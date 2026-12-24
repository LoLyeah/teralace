use std::path::{Component, Path, PathBuf};

/// Windows reserved device names (case-insensitive, with or without extension).
const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Sanitizes a single path segment (file or folder name) so it is safe across Windows, macOS,
/// Linux, and Android filesystems.
pub fn sanitize_path_component(input: &str) -> String {
    let mut cleaned = String::with_capacity(input.len());
    for ch in input.chars() {
        let is_illegal = matches!(
            ch,
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '\0'..='\x1f'
        );
        if is_illegal {
            cleaned.push('_');
        } else {
            cleaned.push(ch);
        }
    }

    // Trim leading/trailing whitespace and trailing dots (invalid on Windows)
    let trimmed = cleaned.trim().trim_end_matches(['.', ' ']);
    let safe = if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        "file".to_string()
    } else {
        trimmed.to_string()
    };

    // Guard against Windows reserved device names (e.g. "CON", "NUL.txt")
    let stem = safe.split('.').next().unwrap_or(&safe).to_ascii_uppercase();
    if WINDOWS_RESERVED_NAMES.contains(&stem.as_str()) {
        format!("_{}", safe)
    } else {
        safe
    }
}

/// Sanitizes a filename while preserving its extension if possible and bounding byte length.
pub fn sanitize_filename(input: &str) -> String {
    let sanitized = sanitize_path_component(input);
    // Keep well below 255 bytes to leave room for `.partN`, `.tlmeta`, and ` (N)` suffixes
    const MAX_FILENAME_BYTES: usize = 200;
    if sanitized.len() <= MAX_FILENAME_BYTES {
        return sanitized;
    }

    let path = Path::new(&sanitized);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty() && e.len() <= 16);

    if let Some(ext_str) = ext {
        let suffix = format!(".{}", ext_str);
        let max_stem = MAX_FILENAME_BYTES.saturating_sub(suffix.len());
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&sanitized);
        let truncated_stem = truncate_utf8(stem, max_stem).trim_end_matches(['.', ' ']);
        let stem_final = if truncated_stem.is_empty() {
            "file"
        } else {
            truncated_stem
        };
        format!("{}{}", stem_final, suffix)
    } else {
        truncate_utf8(&sanitized, MAX_FILENAME_BYTES)
            .trim_end_matches(['.', ' '])
            .to_string()
    }
}

fn truncate_utf8(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Splits a relative subpath string into sanitized path segments, dropping traversal components.
pub fn sanitize_subpath_components(subpath: &str) -> Vec<String> {
    subpath
        .replace('\\', "/")
        .split('/')
        .map(str::trim)
        .filter(|comp| !comp.is_empty() && *comp != "." && *comp != "..")
        .map(sanitize_path_component)
        .collect()
}

/// Returns a non-colliding file path by appending ` (1)`, ` (2)`, etc. when `path` already exists.
pub fn unique_file_path(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }

    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("file");
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty());

    for n in 1..10_000 {
        let candidate_name = match ext {
            Some(e) => format!("{} ({}).{}", stem, n, e),
            None => format!("{} ({})", stem, n),
        };
        let candidate = parent.join(candidate_name);
        if !candidate.exists() {
            return candidate;
        }
    }

    let fallback_name = match ext {
        Some(e) => format!("{} ({}).{}", stem, uuid::Uuid::new_v4().simple(), e),
        None => format!("{} ({})", stem, uuid::Uuid::new_v4().simple()),
    };
    parent.join(fallback_name)
}

/// Normalizes lexical `.` and `..` components without touching the filesystem.
fn lexical_normalize(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(p) => result.push(p.as_os_str()),
            Component::RootDir => result.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                result.pop();
            }
            Component::Normal(c) => result.push(c),
        }
    }
    result
}

/// Checks whether `target` resolves strictly inside one of the `allowed_roots` directories.
/// Uses filesystem canonicalization when possible so symlinks and `..` escapes are blocked.
pub fn is_path_within_allowed_roots(target: &Path, allowed_roots: &[PathBuf]) -> bool {
    let resolved_target = if target.exists() {
        std::fs::canonicalize(target).ok()
    } else {
        target.parent().and_then(|p| {
            std::fs::canonicalize(p)
                .ok()
                .zip(target.file_name())
                .map(|(cp, name)| cp.join(name))
        })
    };

    let Some(canon_target) = resolved_target else {
        return false;
    };
    let norm_target = lexical_normalize(&canon_target);

    for root in allowed_roots {
        if root.as_os_str().is_empty() {
            continue;
        }
        let canon_root = std::fs::canonicalize(root).unwrap_or_else(|_| lexical_normalize(root));
        let norm_root = lexical_normalize(&canon_root);
        // Never allow deleting the root directory itself, only items inside it
        if norm_target != norm_root && norm_target.starts_with(&norm_root) {
            return true;
        }
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_filename_strips_windows_illegal_chars_and_trailing_dots() {
        assert_eq!(sanitize_filename("my:video*?\"<>|file.mp4"), "my_video______file.mp4");
        assert_eq!(sanitize_filename("trailing.  "), "trailing");
        assert_eq!(sanitize_filename("   ...  "), "file");
        assert_eq!(sanitize_filename(".."), "file");
        assert_eq!(sanitize_filename("CON.txt"), "_CON.txt");
        assert_eq!(sanitize_filename("nul"), "_nul");
        assert_eq!(sanitize_filename("normal_file-1.mkv"), "normal_file-1.mkv");
    }

    #[test]
    fn sanitize_filename_truncates_long_names_preserving_extension() {
        let long = format!("{}.mp4", "a".repeat(260));
        let out = sanitize_filename(&long);
        assert!(out.len() <= 200);
        assert!(out.ends_with(".mp4"));
    }

    #[test]
    fn sanitize_filename_handles_multibyte_utf8() {
        let long = format!("{}.mkv", "日本語".repeat(90));
        let out = sanitize_filename(&long);
        assert!(out.len() <= 200);
        assert!(out.ends_with(".mkv"));
    }

    #[test]
    fn sanitize_subpath_blocks_traversal_and_illegal_chars() {
        assert_eq!(
            sanitize_subpath_components("../Root:1/./Sub*Dir\\clip"),
            vec!["Root_1", "Sub_Dir", "clip"]
        );
    }

    #[test]
    fn unique_file_path_appends_counter_when_exists() {
        let temp = std::env::temp_dir().join(format!("teralace_unique_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp).unwrap();
        let base = temp.join("video.mp4");
        assert_eq!(unique_file_path(&base), base);

        std::fs::write(&base, b"a").unwrap();
        let first = unique_file_path(&base);
        assert_eq!(first, temp.join("video (1).mp4"));

        std::fs::write(&first, b"b").unwrap();
        let second = unique_file_path(&base);
        assert_eq!(second, temp.join("video (2).mp4"));

        let _ = std::fs::remove_dir_all(&temp);
    }

    #[test]
    fn is_path_within_allowed_roots_blocks_escapes_and_root_itself() {
        let temp = std::env::temp_dir().join(format!("teralace_roots_{}", uuid::Uuid::new_v4()));
        let allowed = temp.join("downloads");
        let outside = temp.join("outside.txt");
        let inside = allowed.join("sub").join("movie.mp4");
        std::fs::create_dir_all(inside.parent().unwrap()).unwrap();
        std::fs::write(&outside, b"x").unwrap();
        std::fs::write(&inside, b"y").unwrap();

        assert!(is_path_within_allowed_roots(&inside, std::slice::from_ref(&allowed)));
        assert!(!is_path_within_allowed_roots(&outside, std::slice::from_ref(&allowed)));
        assert!(!is_path_within_allowed_roots(&allowed, std::slice::from_ref(&allowed)));
        assert!(!is_path_within_allowed_roots(
            &allowed.join("..").join("outside.txt"),
            std::slice::from_ref(&allowed)
        ));

        let _ = std::fs::remove_dir_all(&temp);
    }
}

//! Preserve the capture clock independently of a user-chosen filename on macOS.
use super::{audio_file, original_timestamp, Result};
use std::{
    ffi::CString,
    fs, io,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

const CAPTURE_TIME: &std::ffi::CStr = c"com.sedit.desktop.capture-ms";

fn native_path(path: &Path) -> Result<CString> {
    CString::new(path.as_os_str().as_bytes()).map_err(|_| "Invalid recording path.".into())
}

pub(super) fn read_attribute(path: &Path, key: &std::ffi::CStr, max: usize) -> Option<Vec<u8>> {
    let path = native_path(path).ok()?;
    let mut bytes = vec![0; max];
    // SAFETY: both C strings live through the call, which writes at most max bytes.
    let n = unsafe {
        libc::getxattr(
            path.as_ptr(),
            key.as_ptr(),
            bytes.as_mut_ptr().cast(),
            bytes.len(),
            0,
            libc::XATTR_NOFOLLOW,
        )
    };
    if n <= 0 {
        return None;
    }
    bytes.truncate(n as usize);
    Some(bytes)
}

pub(super) fn write_attribute(path: &Path, key: &std::ffi::CStr, bytes: &[u8]) -> Result<()> {
    let path = native_path(path)?;
    // SAFETY: the input slice and both C strings are valid for this call.
    if unsafe {
        libc::setxattr(
            path.as_ptr(),
            key.as_ptr(),
            bytes.as_ptr().cast(),
            bytes.len(),
            0,
            libc::XATTR_NOFOLLOW,
        )
    } != 0
    {
        return Err(io::Error::last_os_error().to_string());
    }
    Ok(())
}

pub(super) fn saved_timestamp(path: &Path) -> Option<i64> {
    if path.extension()? != "wav" {
        return None;
    }
    Some(i64::from_be_bytes(
        read_attribute(path, CAPTURE_TIME, 8)?.try_into().ok()?,
    ))
}

fn library_file(root: &Path, path: &Path) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    let dated = parent.parent() == Some(root)
        && parent
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|s| {
                s.len() == 10 && chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()
            })
        && fs::symlink_metadata(parent).is_ok_and(|m| m.is_dir());
    (parent == root || dated)
        && audio_file(path)
        && fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
}

pub fn rename_recording(root: &Path, path: &Path, name: &str) -> Result<PathBuf> {
    if !library_file(root, path) {
        return Err("Choose an existing audio file in the SEDIT library.".into());
    }
    let ext = path.extension().unwrap().to_str().unwrap();
    let name = name.trim();
    // Accept a pasted filename as well as the stem shown in the text field.
    let stem = match name.rsplit_once('.') {
        Some((stem, suffix)) if suffix.eq_ignore_ascii_case(ext) => stem.trim(),
        _ => name,
    };
    if stem.is_empty()
        || stem.starts_with('.')
        || stem.contains(['/', ':', '\\'])
        || stem.chars().any(char::is_control)
    {
        return Err(
            "Enter a name without a leading dot, slashes, colons or control characters.".into(),
        );
    }
    let filename = format!("{stem}.{ext}");
    if filename.len() > 255 {
        return Err("That name is too long. Try a shorter one.".into());
    }
    let new = path.with_file_name(filename);
    if path == new {
        return Ok(new);
    }
    if original_timestamp(&new).is_some() {
        return Err("Names like “Take 123” are reserved for new recordings.".into());
    }
    let from = native_path(path)?;
    let to = native_path(&new)?;
    // Set the attribute before the first rename. Even if the rename fails, the
    // timestamp still matches the original filename. Audio data is never rewritten.
    if let Some(stamp) = original_timestamp(path) {
        write_attribute(path, CAPTURE_TIME, &stamp.to_be_bytes())
            .map_err(|e| format!("Could not preserve the recording date. {e}"))?;
    }
    // SAFETY: both paths are live C strings. The filesystem checks for collisions
    // atomically, including case-insensitive and Unicode-equivalent names.
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } != 0 {
        let error = io::Error::last_os_error();
        return Err(if error.kind() == io::ErrorKind::AlreadyExists {
            "That name is already in use in this folder. Choose another name.".into()
        } else {
            format!("Could not rename recording. {error}")
        });
    }
    Ok(new)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recorder::{discard_saved, library_in, managed_take, recent_in};

    fn library() -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "sedit-rename-{}-{:?}-{}",
            std::process::id(),
            std::thread::current().id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("2026-12-27")).unwrap();
        root
    }

    #[test]
    fn renamed_takes_keep_their_contents_order_and_discard_neighbors() {
        let root = library();
        let day = root.join("2026-12-27");
        let oldest = root.join("Take 100.wav");
        let middle = day.join("Take 200.wav");
        let latest = day.join("Take 300.wav");
        for p in [&oldest, &middle, &latest] {
            fs::write(p, b"original audio").unwrap();
        }
        let old = rename_recording(&root, &oldest, "Early idea").unwrap();
        let first = rename_recording(&root, &middle, "Vocal").unwrap();
        let renamed = rename_recording(&root, &first, "  ज़िंदगी 🎸.WAV  ").unwrap();
        assert_eq!(renamed, day.join("ज़िंदगी 🎸.wav"));
        assert_eq!(fs::read(&renamed).unwrap(), b"original audio");
        assert!(!middle.exists() && !first.exists());
        assert!(managed_take(&root, &renamed));
        let names = [latest, renamed, old].map(|p| p.to_string_lossy().into_owned());
        assert_eq!(recent_in(&root).unwrap(), names);
        assert_eq!(library_in(&root).unwrap()[0].files, names[..2]);
        assert_eq!(
            discard_saved(&root, Path::new(&names[0])).unwrap(),
            names[1..]
        );
        assert_eq!(
            discard_saved(&root, Path::new(&names[1])).unwrap(),
            names[2..]
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rename_refuses_collisions_invalid_names_and_non_library_paths() {
        let root = library();
        let file = root.join("Take 100.wav");
        let existing = root.join("Song.wav");
        fs::write(&file, b"a").unwrap();
        fs::write(&existing, b"b").unwrap();
        for invalid in [
            "",
            "  ",
            "..",
            ".hidden",
            "a/b",
            "a:b",
            "x\0",
            "../outside",
            "Take 222",
            "Song",
            &"x".repeat(255),
        ] {
            assert!(
                rename_recording(&root, &file, invalid).is_err(),
                "{invalid}"
            );
        }
        assert_eq!(fs::read(&file).unwrap(), b"a");
        assert_eq!(fs::read(&existing).unwrap(), b"b");
        let lower = rename_recording(&root, &existing, "song").unwrap();
        assert_eq!(fs::read(lower).unwrap(), b"b");
        let link = root.join("Link.wav");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        let other = root.join("private");
        fs::create_dir(&other).unwrap();
        let outside = other.join("x.wav");
        fs::write(&outside, []).unwrap();
        std::os::unix::fs::symlink(&other, root.join("2026-12-26")).unwrap();
        let note = root.join("note.txt");
        fs::write(&note, []).unwrap();
        for invalid in [link, outside, note, root.join("2026-12-26/x.wav")] {
            assert!(rename_recording(&root, &invalid, "new").is_err());
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn library_imports_keep_extension_and_cannot_become_discardable() {
        let root = library();
        for ext in ["MP3", "flac", "wav"] {
            let file = root.join(format!("Mix.{ext}"));
            fs::write(&file, []).unwrap();
            let new = rename_recording(&root, &file, "Vocal v2.1").unwrap();
            assert_eq!(new, root.join(format!("Vocal v2.1.{ext}")));
            assert!(!managed_take(&root, &new));
        }
        assert!(recent_in(&root).unwrap().is_empty());
        fs::remove_dir_all(root).unwrap();
    }
}

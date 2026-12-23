//! Zuletzt geöffnete Projekte, das neueste zuerst.

use std::path::{Path, PathBuf};

/// Wie viele das Menü File zeigt.
pub const MAX_RECENT: usize = 8;

/// `list` mit `file` vorn, ohne Doppelte, höchstens [`MAX_RECENT`].
pub fn with_recent(list: &[PathBuf], file: &Path) -> Vec<PathBuf> {
    let mut out = vec![file.to_path_buf()];
    out.extend(list.iter().filter(|p| *p != file).cloned());
    out.truncate(MAX_RECENT);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_comes_first_without_doubles_and_capped() {
        let mut list = Vec::new();
        for i in 0..12 {
            list = with_recent(&list, Path::new(&format!("/p/{i}.rustdaw")));
        }
        assert_eq!(list.len(), MAX_RECENT);
        assert_eq!(list[0], PathBuf::from("/p/11.rustdaw"));
        list = with_recent(&list, Path::new("/p/8.rustdaw"));
        assert_eq!(list[0], PathBuf::from("/p/8.rustdaw"));
        assert_eq!(list.len(), MAX_RECENT);
        assert_eq!(list.iter().filter(|p| p.ends_with("8.rustdaw")).count(), 1);
    }
}

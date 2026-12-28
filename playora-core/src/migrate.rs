use std::path::Path;
use std::sync::Once;

static MIGRATE_ONCE: Once = Once::new();

/// Copy missing files from `legacy` (`moviebox-tui` / `MovieBox-TUI`) into
/// `target` (`playora`) once on startup, preserving existing user history,
/// favorites, addons, and settings without overwriting anything newer.
pub fn migrate_legacy_data_once() {
    if crate::config::is_test_environment() {
        return;
    }
    MIGRATE_ONCE.call_once(|| {
        if let Some(cfg_base) = dirs::config_dir() {
            copy_missing_tree(&cfg_base.join("moviebox-tui"), &cfg_base.join(crate::config::APP_NAME));
        }
        if let Some(data_base) = dirs::data_local_dir().or_else(dirs::data_dir) {
            copy_missing_tree(&data_base.join("moviebox-tui"), &data_base.join(crate::config::APP_NAME));
        }
        if let Some(cache_base) = dirs::cache_dir() {
            copy_missing_tree(&cache_base.join("moviebox-tui"), &cache_base.join(crate::config::APP_NAME));
        }
    });
}

fn copy_missing_tree(src: &Path, dst: &Path) {
    if !src.is_dir() {
        return;
    }
    let _ = std::fs::create_dir_all(dst);
    let Ok(entries) = std::fs::read_dir(src) else {
        return;
    };
    for entry in entries.flatten() {
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if src_path.is_dir() {
            copy_missing_tree(&src_path, &dst_path);
        } else if src_path.is_file() && !dst_path.exists() {
            let _ = std::fs::copy(&src_path, &dst_path);
        }
    }
}

use std::fs;
use std::io;
use std::path::Path;

use crate::db::paths::{
    DB_BACKUP_FILE_NAME, DB_FILE_NAME, DB_PARTIAL_FILE_NAME, DB_SNAPSHOT_TMP_FILE_NAME,
    SYNC_MARKER_FILE_NAME,
};

use super::snapshot;

/// 把可同步工作区 `src` 镜像到 `dest`：递归复制非受管条目，并删除 `dest` 上多余的非受管条目。
/// 受管文件（主库管道产物、云盘快照及其副档、同步标记）由各自逻辑单独处理，这里两侧都不碰。
pub fn mirror(src: &Path, dest: &Path) -> io::Result<()> {
    fs::create_dir_all(dest)?;
    copy_recursive(src, dest, true)?;
    remove_extra(src, dest, true)
}

/// 可同步工作区 / 云盘根下由同步逻辑单独管理的条目名：主库及其副档、备份、临时快照、
/// 同步标记、库快照及其副档。本机偏好（settings / sync.json / 窗口状态）已在应用数据根，不在此列。
fn is_managed_entry(name: &str) -> bool {
    if name == DB_FILE_NAME
        || name == SYNC_MARKER_FILE_NAME
        || name == DB_BACKUP_FILE_NAME
        || name == DB_PARTIAL_FILE_NAME
        || name == DB_SNAPSHOT_TMP_FILE_NAME
        || name == format!("{DB_FILE_NAME}-wal")
        || name == format!("{DB_FILE_NAME}-shm")
    {
        return true;
    }
    if snapshot::snapshot_sort_key(name).is_some() {
        return true;
    }
    // 库快照与快照的 WAL 副档：去掉副档后缀后是合法快照名
    ["-wal", "-shm"].iter().any(|suffix| {
        name.strip_suffix(*suffix)
            .is_some_and(|base| snapshot::snapshot_sort_key(base).is_some())
    })
}

/// 递归复制 `src` 到 `dest`；root 为真时跳过受管条目，进入子目录后不再排除。
fn copy_recursive(src: &Path, dest: &Path, root: bool) -> io::Result<()> {
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let name = entry.file_name();
        if root && is_managed_entry(&name.to_string_lossy()) {
            continue;
        }
        let from = entry.path();
        let to = dest.join(&name);
        if entry.file_type()?.is_dir() {
            fs::create_dir_all(&to)?;
            copy_recursive(&from, &to, false)?;
        } else {
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

/// 删除 `dest` 上存在但 `src` 没有的非受管条目；root 为真时跳过受管条目。
fn remove_extra(src: &Path, dest: &Path, root: bool) -> io::Result<()> {
    for entry in fs::read_dir(dest)? {
        let entry = entry?;
        let name = entry.file_name();
        if root && is_managed_entry(&name.to_string_lossy()) {
            continue;
        }
        let from_path = src.join(&name);
        let to_path = entry.path();
        // symlink_metadata 不 follow reparse point，避免云盘占位符触发网络访问
        let exists = fs::symlink_metadata(&from_path).is_ok();
        if !exists {
            if entry.file_type()?.is_dir() {
                fs::remove_dir_all(&to_path)?;
            } else {
                fs::remove_file(&to_path)?;
            }
        } else if entry.file_type()?.is_dir() {
            remove_extra(&from_path, &to_path, false)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn recognizes_managed_entries() {
        assert!(is_managed_entry("app.db"));
        assert!(is_managed_entry("app.db-wal"));
        assert!(is_managed_entry("app.db-shm"));
        assert!(is_managed_entry("app.db.bak"));
        assert!(is_managed_entry("app.db.partial"));
        assert!(is_managed_entry("app-20261205-193045+0800.db"));
        assert!(is_managed_entry("app-20261205-193045+0800-2.db"));
        assert!(is_managed_entry("app-20261205-193045+0800.db-wal"));
        assert!(is_managed_entry("app-20261205-193045+0800.db-shm"));
        assert!(!is_managed_entry("app-20261205-193045.db"));
        assert!(is_managed_entry("app.db.snapshot"));
        assert!(is_managed_entry(".app-sync"));

        // 本机偏好不在可同步工作区内，无需再当受管项
        assert!(!is_managed_entry("sync.json"));
        assert!(!is_managed_entry("sync.json.tmp"));
        assert!(!is_managed_entry("settings.json"));
        assert!(!is_managed_entry(".window-state.json"));

        assert!(!is_managed_entry("a.txt"));
        assert!(!is_managed_entry("app(1).db"));
        assert!(!is_managed_entry("chats"));
    }

    #[test]
    fn mirrors_tree_and_prunes_extra_while_keeping_managed() {
        let src = temp_dir("src");
        let dest = temp_dir("dest");

        fs::write(src.join("a.txt"), b"a").unwrap();
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("sub").join("b.txt"), b"b").unwrap();
        fs::write(src.join("app.db"), b"src-db").unwrap();
        fs::write(src.join("app.db.bak"), b"bak").unwrap();

        fs::write(dest.join("old.txt"), b"old").unwrap();
        fs::write(dest.join("app.db"), b"dest-db").unwrap();
        fs::write(dest.join("app-20261205-193045+0800.db"), b"snap").unwrap();

        mirror(&src, &dest).unwrap();

        assert_eq!(fs::read(dest.join("a.txt")).unwrap(), b"a");
        assert_eq!(fs::read(dest.join("sub").join("b.txt")).unwrap(), b"b");
        assert!(!dest.join("old.txt").exists());
        // 受管文件不被镜像覆盖或删除
        assert_eq!(fs::read(dest.join("app.db")).unwrap(), b"dest-db");
        assert_eq!(
            fs::read(dest.join("app-20261205-193045+0800.db")).unwrap(),
            b"snap"
        );
        assert!(!dest.join("app.db.bak").exists());

        fs::remove_dir_all(&src).unwrap();
        fs::remove_dir_all(&dest).unwrap();
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("data-sync-test-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }
}

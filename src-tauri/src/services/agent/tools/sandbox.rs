//! 工具路径沙箱：解析后的路径必须位于允许的根目录内。

use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use super::ToolContext;
use crate::services::workspace::{clean_path, is_same_or_within, normalize_for_compare};

/// 把工具参数中的路径解析到工作区内。拒绝 `..` 逃逸和符号链接逃逸。
pub fn resolve_in_workspace(ctx: &ToolContext, raw: &str) -> Result<PathBuf, String> {
    let raw = raw.trim();
    let input = if raw.is_empty() { "." } else { raw };
    let root = normalize_for_compare(&ctx.workspace_root);
    let requested = Path::new(input);
    let joined = if requested.is_absolute() {
        requested.to_path_buf()
    } else {
        root.join(requested)
    };
    let lexical = lexical_normalize(&joined);
    if !is_allowed(ctx, &root, &lexical) {
        return Err(format!("路径 {input} 位于当前工作区之外，已拒绝访问"));
    }

    let resolved = resolve_existing_prefix(&lexical);
    if !is_allowed(ctx, &root, &resolved) {
        return Err(format!(
            "路径 {input} 经符号链接指向当前工作区之外，已拒绝访问"
        ));
    }
    Ok(resolved)
}

fn is_allowed(ctx: &ToolContext, root: &Path, path: &Path) -> bool {
    if is_same_or_within(path, root) {
        return true;
    }
    ctx.extra_read_roots.iter().any(|extra| {
        let extra = normalize_for_compare(extra);
        is_same_or_within(path, &extra)
    })
}

/// 按组件消解 `.` 与 `..`，不访问文件系统
fn lexical_normalize(path: &Path) -> PathBuf {
    let cleaned = clean_path(path);
    let mut result = PathBuf::new();
    for component in cleaned.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !result.pop() {
                    result.push("..");
                }
            }
            other => result.push(other.as_os_str()),
        }
    }
    result
}

/// 解析已存在部分的符号链接，再拼回尚不存在的尾部
fn resolve_existing_prefix(path: &Path) -> PathBuf {
    resolve_existing_prefix_seen(path, &mut HashSet::new())
}

fn resolve_existing_prefix_seen(path: &Path, seen: &mut HashSet<PathBuf>) -> PathBuf {
    if let Ok(canonical) = fs::canonicalize(path) {
        return clean_path(&canonical);
    }
    let mut tail = Vec::new();
    let mut current = path.to_path_buf();
    loop {
        if let Ok(canonical) = fs::canonicalize(&current) {
            let mut resolved = clean_path(&canonical);
            for part in tail.iter().rev() {
                resolved.push(part);
            }
            return lexical_normalize(&resolved);
        }
        // 悬空符号链接：跟随其目标再检查，避免通过它逃出工作区
        if let Ok(meta) = fs::symlink_metadata(&current) {
            if meta.file_type().is_symlink() {
                if let Ok(target) = fs::read_link(&current) {
                    let key = lexical_normalize(&current);
                    // 自引用或互指时 canonicalize 会失败，必须记下已访问路径以免无限跟随
                    if !seen.insert(key) {
                        return lexical_normalize(path);
                    }
                    let target = if target.is_absolute() {
                        target
                    } else {
                        current
                            .parent()
                            .map(|parent| parent.join(&target))
                            .unwrap_or(target)
                    };
                    let mut resolved =
                        resolve_existing_prefix_seen(&lexical_normalize(&target), seen);
                    for part in tail.iter().rev() {
                        resolved.push(part);
                    }
                    return lexical_normalize(&resolved);
                }
            }
        }
        let Some(name) = current.file_name().map(|name| name.to_os_string()) else {
            return lexical_normalize(path);
        };
        tail.push(name);
        if !current.pop() {
            return lexical_normalize(path);
        }
    }
}

/// 确认路径存在
pub fn ensure_exists(path: &Path, display: &str) -> Result<(), String> {
    if path.exists() {
        Ok(())
    } else {
        Err(format!("路径 {display} 不存在"))
    }
}

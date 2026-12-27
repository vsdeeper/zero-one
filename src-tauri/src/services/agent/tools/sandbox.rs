//! 工具路径沙箱：解析后的路径必须位于允许的根目录内。

use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use super::ToolContext;
use crate::dto::agent::PlanStatus;
use crate::services::agent::plan;
use crate::services::workspace::{
    clean_path, is_same_or_within, normalize_for_compare, paths_equal,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileTarget {
    Workspace,
    Plan,
}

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

/// 只读工具可额外打开当前这一份计划文件，不接受计划目录内的其他路径。
pub async fn resolve_for_read(
    ctx: &ToolContext,
    raw: &str,
) -> Result<(PathBuf, FileTarget), String> {
    match resolve_in_workspace(ctx, raw) {
        Ok(path) => Ok((path, FileTarget::Workspace)),
        Err(workspace_error) => {
            let Some(plan) = &ctx.current_plan else {
                return Err(workspace_error);
            };
            if matches_plan(raw, &plan.path) {
                let record = plan.record.lock().await;
                if !(record.status == PlanStatus::Running && record.execution_body.is_some()) {
                    plan::validate_managed_plan_path(&record.plans_root, &plan.path, true)?;
                }
                return Ok((plan.path.clone(), FileTarget::Plan));
            }
            Err(workspace_error)
        }
    }
}

/// 写工具先识别当前计划文件，再按运行模式决定是否允许普通工作区目标。
pub async fn resolve_for_write(
    ctx: &ToolContext,
    raw: &str,
) -> Result<(PathBuf, FileTarget), String> {
    if let Some(plan) = &ctx.current_plan {
        if matches_plan(raw, &plan.path)
            && (ctx.mode == crate::dto::agent::RunMode::Plan
                || ctx.mode == crate::dto::agent::RunMode::Execute)
        {
            let record = plan.record.lock().await;
            if record.status == PlanStatus::Running {
                return Err("计划已开始执行，当前正文已锁定，不能修改".to_string());
            }
            plan::validate_managed_plan_path(&record.plans_root, &plan.path, true)?;
            return Ok((plan.path.clone(), FileTarget::Plan));
        }
    }
    if ctx.mode != crate::dto::agent::RunMode::Execute {
        return Err(if ctx.mode == crate::dto::agent::RunMode::Plan {
            "计划模式只能修改当前计划文件".to_string()
        } else {
            "询问模式不能修改文件".to_string()
        });
    }
    let path = resolve_in_workspace(ctx, raw)?;
    Ok((path, FileTarget::Workspace))
}

fn matches_plan(raw: &str, plan_path: &Path) -> bool {
    let requested = lexical_normalize(Path::new(raw));
    if !requested.is_absolute() {
        // 提示词提供计划文件绝对路径；相对路径不猜测到用户数据目录。
        return false;
    }
    paths_equal(&requested, &lexical_normalize(plan_path))
}

/// 拒绝经符号链接进入或直接指向 `.git` 的写入。读取不经过此检查。
pub fn reject_git_write(path: &Path) -> Result<(), String> {
    let insensitive = cfg!(windows) || cfg!(target_os = "macos");
    if path.components().any(|component| {
        let Some(name) = component.as_os_str().to_str() else {
            return false;
        };
        if insensitive {
            name.eq_ignore_ascii_case(".git")
        } else {
            name == ".git"
        }
    }) {
        return Err("拒绝写入 .git 文件或目录；需要修改 git 数据时请使用命令".to_string());
    }
    Ok(())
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

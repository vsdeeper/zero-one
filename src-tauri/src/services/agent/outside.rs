//! 区外访问的内存授权与拒绝记录；跨轮保留读取授权，拒绝只在当前轮有效。

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

use crate::dto::agent::ApprovalScope;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutsideOperation {
    Read,
    Modify,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutsideCheck {
    Allowed,
    Denied,
    NeedsApproval,
}

#[derive(Debug, Clone)]
struct Grant {
    path: PathBuf,
    scope: ApprovalScope,
}

#[derive(Debug, Clone)]
struct Denial {
    path: PathBuf,
    operation: OutsideOperation,
    scope: ApprovalScope,
}

#[derive(Default)]
struct WorkspaceState {
    read_grants: Vec<Grant>,
    denials: Vec<Denial>,
}

/// 一个主 agent 的区外访问记录，按工作区分开保存。
pub struct OutsideAccess {
    workspaces: Mutex<HashMap<String, WorkspaceState>>,
}

impl std::fmt::Debug for OutsideAccess {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("OutsideAccess").finish()
    }
}

impl Default for OutsideAccess {
    fn default() -> Self {
        Self::new()
    }
}

impl OutsideAccess {
    pub fn new() -> Self {
        Self {
            workspaces: Mutex::new(HashMap::new()),
        }
    }

    pub fn check_read(
        &self,
        workspace_id: &str,
        path: &Path,
        scope: ApprovalScope,
    ) -> OutsideCheck {
        let key = normalize(path);
        let workspaces = self.workspaces.lock().expect("区外记录锁 poisoned");
        let Some(state) = workspaces.get(workspace_id) else {
            return OutsideCheck::NeedsApproval;
        };
        if state.denials.iter().any(|denial| {
            denial.operation == OutsideOperation::Read && denial_matches(denial, &key, scope)
        }) {
            return OutsideCheck::Denied;
        }
        if state
            .read_grants
            .iter()
            .any(|grant| grant_matches(grant, &key))
        {
            return OutsideCheck::Allowed;
        }
        OutsideCheck::NeedsApproval
    }

    pub fn record_read_grant(&self, workspace_id: &str, path: &Path, scope: ApprovalScope) {
        let key = normalize(path);
        self.workspaces
            .lock()
            .expect("区外记录锁 poisoned")
            .entry(workspace_id.to_string())
            .or_default()
            .read_grants
            .push(Grant { path: key, scope });
    }

    pub fn is_modify_denied(&self, workspace_id: &str, path: &Path) -> bool {
        let key = normalize(path);
        let workspaces = self.workspaces.lock().expect("区外记录锁 poisoned");
        workspaces.get(workspace_id).is_some_and(|state| {
            state.denials.iter().any(|denial| {
                denial.operation == OutsideOperation::Modify
                    && denial.scope == ApprovalScope::File
                    && paths_equal(&denial.path, &key)
            })
        })
    }

    pub fn record_denial(
        &self,
        workspace_id: &str,
        path: &Path,
        operation: OutsideOperation,
        scope: ApprovalScope,
    ) {
        let key = normalize(path);
        self.workspaces
            .lock()
            .expect("区外记录锁 poisoned")
            .entry(workspace_id.to_string())
            .or_default()
            .denials
            .push(Denial {
                path: key,
                operation,
                scope,
            });
    }

    /// 拒绝只在本轮有效，回合结束时调用。
    pub fn clear_denials(&self) {
        let mut workspaces = self.workspaces.lock().expect("区外记录锁 poisoned");
        for state in workspaces.values_mut() {
            state.denials.clear();
        }
    }
}

fn grant_matches(grant: &Grant, target: &Path) -> bool {
    match grant.scope {
        ApprovalScope::File => paths_equal(&grant.path, target),
        ApprovalScope::Directory => is_same_or_within(target, &grant.path),
    }
}

fn denial_matches(denial: &Denial, target: &Path, requested: ApprovalScope) -> bool {
    match denial.scope {
        ApprovalScope::Directory => is_same_or_within(target, &denial.path),
        ApprovalScope::File => {
            paths_equal(&denial.path, target) && requested == ApprovalScope::File
        }
    }
}

fn normalize(path: &Path) -> PathBuf {
    match std::fs::canonicalize(path) {
        Ok(path) => crate::services::workspace::clean_path(&path),
        Err(_) => crate::services::workspace::clean_path(path),
    }
}

fn insensitive() -> bool {
    cfg!(windows) || cfg!(target_os = "macos")
}

fn parts(path: &Path) -> Vec<String> {
    path.components()
        .map(|component| match component {
            Component::Prefix(prefix) => {
                let text = prefix.as_os_str().to_string_lossy().to_string();
                if insensitive() {
                    text.to_ascii_lowercase()
                } else {
                    text
                }
            }
            Component::RootDir => "/".to_string(),
            other => {
                let text = other.as_os_str().to_string_lossy().to_string();
                if insensitive() {
                    text.to_ascii_lowercase()
                } else {
                    text
                }
            }
        })
        .collect()
}

fn paths_equal(left: &Path, right: &Path) -> bool {
    parts(left) == parts(right)
}

fn is_same_or_within(child: &Path, parent: &Path) -> bool {
    let child = parts(child);
    let parent = parts(parent);
    child.len() >= parent.len()
        && child
            .iter()
            .zip(parent.iter())
            .all(|(left, right)| left == right)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_grants_cover_directory_descendants_and_denials_are_turn_scoped() {
        let access = OutsideAccess::new();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "x").unwrap();
        assert_eq!(
            access.check_read("w", &file, ApprovalScope::File),
            OutsideCheck::NeedsApproval
        );
        access.record_read_grant("w", dir.path(), ApprovalScope::Directory);
        assert_eq!(
            access.check_read("w", &file, ApprovalScope::File),
            OutsideCheck::Allowed
        );

        access.record_denial(
            "w",
            dir.path(),
            OutsideOperation::Read,
            ApprovalScope::Directory,
        );
        assert_eq!(
            access.check_read("w", &file, ApprovalScope::File),
            OutsideCheck::Denied
        );
        access.clear_denials();
        assert_eq!(
            access.check_read("w", &file, ApprovalScope::File),
            OutsideCheck::Allowed
        );
    }

    #[test]
    fn modify_is_never_granted_by_read_or_previous_approval() {
        let access = OutsideAccess::new();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "x").unwrap();
        access.record_read_grant("w", &file, ApprovalScope::File);
        assert!(!access.is_modify_denied("w", &file));
        assert_eq!(
            access.check_read("w", &file, ApprovalScope::File),
            OutsideCheck::Allowed
        );
        access.record_denial("w", &file, OutsideOperation::Modify, ApprovalScope::File);
        assert!(access.is_modify_denied("w", &file));
    }
}

//! 读取工作区当前 git 分支。只认本地分支名；不是仓库、分离头指针或读失败时视为没有分支。

use std::fs;
use std::path::{Path, PathBuf};

const HEAD_REF_PREFIX: &str = "ref: refs/heads/";

/// 读取工作区根目录当前所在的本地分支名
pub fn current_branch(root: &Path) -> Option<String> {
    let git_dir = resolve_git_dir(root)?;
    let head = fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let name = head.trim().strip_prefix(HEAD_REF_PREFIX)?.trim();
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

/// `.git` 可能是目录，也可能是指向 worktree / submodule gitdir 的文件
fn resolve_git_dir(root: &Path) -> Option<PathBuf> {
    let git = root.join(".git");
    if git.is_dir() {
        return Some(git);
    }
    if !git.is_file() {
        return None;
    }
    let content = fs::read_to_string(&git).ok()?;
    let line = content.lines().next()?.trim();
    let raw = line.strip_prefix("gitdir:")?.trim();
    if raw.is_empty() {
        return None;
    }
    let path = PathBuf::from(raw);
    let resolved = if path.is_absolute() {
        path
    } else {
        root.join(path)
    };
    resolved.is_dir().then_some(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn write(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    #[test]
    fn reads_branch_from_git_dir() {
        let dir = TempDir::new().unwrap();
        write(
            &dir.path().join(".git/HEAD"),
            "ref: refs/heads/feature/harness-m5\n",
        );
        assert_eq!(
            current_branch(dir.path()).as_deref(),
            Some("feature/harness-m5")
        );
    }

    #[test]
    fn reads_branch_from_gitdir_file() {
        let dir = TempDir::new().unwrap();
        let git_dir = dir.path().join("worktrees/app");
        write(&git_dir.join("HEAD"), "ref: refs/heads/main\n");
        write(
            &dir.path().join("repo/.git"),
            &format!("gitdir: {}\n", git_dir.display()),
        );
        assert_eq!(
            current_branch(&dir.path().join("repo")).as_deref(),
            Some("main")
        );
    }

    #[test]
    fn reads_relative_gitdir_file() {
        let dir = TempDir::new().unwrap();
        write(&dir.path().join("actual/HEAD"), "ref: refs/heads/dev\n");
        write(&dir.path().join("repo/.git"), "gitdir: ../actual\n");
        fs::create_dir_all(dir.path().join("repo")).unwrap();
        assert_eq!(
            current_branch(&dir.path().join("repo")).as_deref(),
            Some("dev")
        );
    }

    #[test]
    fn missing_repo_detached_head_and_empty_name_have_no_branch() {
        let dir = TempDir::new().unwrap();
        assert_eq!(current_branch(dir.path()), None);

        write(
            &dir.path().join("detached/.git/HEAD"),
            "0123456789abcdef0123456789abcdef01234567\n",
        );
        assert_eq!(current_branch(&dir.path().join("detached")), None);

        write(&dir.path().join("empty/.git/HEAD"), "ref: refs/heads/\n");
        assert_eq!(current_branch(&dir.path().join("empty")), None);

        write(&dir.path().join("broken/.git"), "not a gitdir\n");
        assert_eq!(current_branch(&dir.path().join("broken")), None);
    }
}

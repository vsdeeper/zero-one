use chrono::{DateTime, FixedOffset, Local, NaiveDateTime, TimeZone, Utc};

use crate::error::{AppError, AppResult};

/// 云盘上每类库保留的快照份数
pub const SNAPSHOT_KEEP: usize = 3;

/// 快照文件名前后缀；随 cargo test 导出给前端解析快照时间
pub const SNAPSHOT_PREFIX: &str = "app-";
pub const SNAPSHOT_SUFFIX: &str = ".db";

/// 生成精确到秒的快照文件名。
/// 用本机时间和时区偏移，文件名直观；排序时再还原成绝对时刻，跨时区也不乱
pub fn snapshot_file_name() -> String {
    let body = Local::now().format("%Y%m%d-%H%M%S%z");
    format!("{SNAPSHOT_PREFIX}{body}{SNAPSHOT_SUFFIX}")
}

/// 快照排序键；非新格式快照返回 None。先换成 UTC 再拼序号，字典序即真实时间序
pub fn snapshot_sort_key(name: &str) -> Option<String> {
    let (utc, serial) = parse_snapshot_name(name)?;
    Some(format!("{}{serial:04}", utc.format("%Y%m%d%H%M%S")))
}

/// 解析 `YYYYMMDD-HHmmss±HHMM[-序号]`，返回 UTC 时刻与序号
fn parse_snapshot_name(name: &str) -> Option<(DateTime<Utc>, u32)> {
    let rest = name
        .strip_prefix(SNAPSHOT_PREFIX)?
        .strip_suffix(SNAPSHOT_SUFFIX)?;
    if rest.len() < 20 {
        return None;
    }
    let date = rest.get(0..8)?;
    if rest.as_bytes().get(8) != Some(&b'-') {
        return None;
    }
    let time = rest.get(9..15)?;
    let sign = *rest.as_bytes().get(15)?;
    let offset = rest.get(16..20)?;
    if !date.chars().all(|c| c.is_ascii_digit())
        || !time.chars().all(|c| c.is_ascii_digit())
        || !offset.chars().all(|c| c.is_ascii_digit())
        || (sign != b'+' && sign != b'-')
    {
        return None;
    }
    let serial = match rest.get(20..) {
        Some("") => 0,
        Some(extra) => {
            let raw = extra.strip_prefix('-')?;
            if raw.is_empty() || !raw.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            raw.parse::<u32>().ok()?
        }
        None => return None,
    };

    let naive = NaiveDateTime::parse_from_str(&format!("{date}{time}"), "%Y%m%d%H%M%S").ok()?;
    let hours: i32 = offset.get(0..2)?.parse().ok()?;
    let minutes: i32 = offset.get(2..4)?.parse().ok()?;
    if hours > 23 || minutes > 59 {
        return None;
    }
    let mut offset_secs = hours * 3600 + minutes * 60;
    if sign == b'-' {
        offset_secs = -offset_secs;
    }
    let tz = FixedOffset::east_opt(offset_secs)?;
    let utc = tz.from_local_datetime(&naive).single()?.with_timezone(&Utc);
    Some((utc, serial))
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
    fn sorts_second_before_serial() {
        let second = "app-20261205-193045+0800.db";
        let serial = "app-20261205-193045+0800-2.db";
        assert!(snapshot_sort_key(second) < snapshot_sort_key(serial));
    }

    #[test]
    fn sorts_by_absolute_time_across_offsets() {
        let earlier = "app-20261226-125832+0800.db";
        let later = "app-20261226-055832+0000.db";
        assert!(snapshot_sort_key(earlier) < snapshot_sort_key(later));
    }

    #[test]
    fn ignores_non_snapshot_and_legacy_names() {
        assert!(snapshot_sort_key("app.db").is_none());
        assert!(snapshot_sort_key("app(1).db").is_none());
        assert!(snapshot_sort_key("backup-20261205-1930.db").is_none());
        assert!(snapshot_sort_key("app-20261205-1930.db").is_none());
        assert!(snapshot_sort_key("app-20261205-193045.db").is_none());
        assert!(snapshot_sort_key("app-20261205-193045Z.db").is_none());
        assert!(snapshot_sort_key("app-20261205-193045-2.db").is_none());
    }

    #[test]
    fn picks_latest_and_prunes_old() {
        let names = vec![
            "app-20261201-100000+0800.db".to_string(),
            "app-20261203-100000+0800.db".to_string(),
            "app-20261205-100000+0800.db".to_string(),
            "app-20261204-100000+0800.db".to_string(),
        ];
        assert_eq!(
            pick_latest(&names),
            Some("app-20261205-100000+0800.db".to_string())
        );
        let prunable_names = prunable(&names, 3);
        assert_eq!(
            prunable_names,
            vec!["app-20261201-100000+0800.db".to_string()]
        );
    }

    #[test]
    fn generated_name_includes_offset() {
        let name = snapshot_file_name();
        assert!(snapshot_sort_key(&name).is_some());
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

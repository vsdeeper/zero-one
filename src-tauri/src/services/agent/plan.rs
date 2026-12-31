//! 计划记录与正文文件。记录只在内存中保存，正文按工作区与计划 id 写入本机目录。

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use sha2::{Digest, Sha256};
use tokio::sync::Mutex;

use super::plan_steps::{self, StepStatus};
use super::tools::{changed_files_notice, FileTarget, ToolContext};
use crate::dto::agent::{PlanDetailDto, PlanDto, PlanProgressDto, PlanStatus, RunMode};
use crate::services::workspace::{clean_path, is_same_or_within};

pub type SharedPlan = Arc<Mutex<PlanRecord>>;

/// 一份计划的运行状态。提交正文保存最近一次 `submit_plan` 的内容，执行开始时再冻结一份快照。
#[derive(Debug)]
pub struct PlanRecord {
    pub id: String,
    pub session_id: String,
    pub workspace_id: String,
    pub title: String,
    pub summary: String,
    pub status: PlanStatus,
    pub plans_root: PathBuf,
    pub body_path: PathBuf,
    pub submitted: bool,
    pub submitted_hash: Option<String>,
    pub submitted_body: Option<Vec<u8>>,
    pub execution_body: Option<Vec<u8>>,
    pub observed_body: Option<Vec<u8>>,
    pub refresh_required: bool,
    pub refresh_read_body: Option<Vec<u8>>,
}

impl PlanRecord {
    pub fn new(
        id: String,
        session_id: String,
        workspace_id: String,
        plans_root: PathBuf,
        body_path: PathBuf,
    ) -> Self {
        Self {
            id,
            session_id,
            workspace_id,
            title: String::new(),
            summary: String::new(),
            status: PlanStatus::Pending,
            plans_root,
            body_path,
            submitted: false,
            submitted_hash: None,
            submitted_body: None,
            execution_body: None,
            observed_body: None,
            refresh_required: false,
            refresh_read_body: None,
        }
    }

    /// 记下这次提交的正文、哈希与观测值，供执行闸门和重启后恢复使用。
    pub fn mark_submitted(&mut self, body: Vec<u8>) {
        self.submitted = true;
        self.submitted_hash = Some(hash_plan_body(&body));
        self.submitted_body = Some(body.clone());
        self.observed_body = Some(body);
    }

    pub fn dto(&self) -> PlanDto {
        let available = validate_managed_plan_path(&self.plans_root, &self.body_path, false)
            .is_ok_and(|path| path.is_file());
        let progress = read_plan_text(self)
            .ok()
            .and_then(|text| plan_steps::progress(&text))
            .map(|(done, total)| PlanProgressDto {
                done: done as u32,
                total: total as u32,
            });
        PlanDto {
            id: self.id.clone(),
            title: self.title.clone(),
            summary: self.summary.clone(),
            status: self.status,
            body_available: available,
            body_path: available.then(|| self.body_path.to_string_lossy().into_owned()),
            workspace_id: self.workspace_id.clone(),
            progress,
        }
    }

    pub fn detail(&self, body: Option<String>) -> PlanDetailDto {
        PlanDetailDto {
            plan: self.dto(),
            body,
        }
    }

    /// 清掉只在一次执行尝试中有效的快照与刷新状态。
    pub fn clear_execution_state(&mut self) {
        self.execution_body = None;
        self.refresh_required = false;
        self.refresh_read_body = None;
    }
}

/// 冻结当前磁盘正文并进入执行中。计划不是待执行、正文缺失或为空时返回错误。
pub fn begin_execution(record: &mut PlanRecord) -> Result<(), String> {
    if record.status == PlanStatus::Running {
        return Err("计划已经开始执行".into());
    }
    if record.status == PlanStatus::Completed {
        return Err("当前计划已经完成，不能再次执行".into());
    }
    if record.status == PlanStatus::Discarded {
        return Err("当前计划已撤销，不能执行".into());
    }
    if !record.submitted {
        return Err("当前计划尚未提交，不能执行".into());
    }
    let current = match read_disk_plan_body(record) {
        Ok(body) => body,
        Err(message)
            if message.contains("仅保存在创建它的设备上") || !record.body_path.exists() =>
        {
            return Err("计划正文仅保存在创建它的设备上，无法执行尚未开始的计划".into());
        }
        Err(message) => return Err(message),
    };
    if current.iter().all(u8::is_ascii_whitespace) {
        return Err("计划正文为空，无法执行尚未开始的计划".into());
    }
    validate_steps(&current)?;
    record.status = PlanStatus::Running;
    record.execution_body = Some(current.clone());
    record.refresh_required = record.submitted_body.as_deref() != Some(current.as_slice());
    record.refresh_read_body = None;
    Ok(())
}

/// 校验正文最后是「待办」小节且至少有一个待办。
pub fn validate_steps(body: &[u8]) -> Result<(), String> {
    let text = std::str::from_utf8(body).map_err(|_| "计划正文不是 UTF-8 文件".to_string())?;
    plan_steps::parse_steps(text).map(|_| ())
}

/// 一次待办更新的结果；`disk_note` 为空表示已写回磁盘。
#[derive(Debug)]
pub struct StepUpdate {
    pub text: String,
    pub done: usize,
    pub total: usize,
    pub disk_note: Option<String>,
}

/// 改执行快照里第 `index` 个待办的状态，并尽量写回磁盘。
/// 磁盘内容与改前快照不一致说明用户在外部改过文件，此时不覆盖，进度只留在快照里。
pub fn update_step(
    record: &mut PlanRecord,
    index: usize,
    status: StepStatus,
) -> Result<StepUpdate, String> {
    if record.status != PlanStatus::Running {
        return Err("计划尚未开始执行，不能更新待办；请先调用 start_plan".into());
    }
    let Some(snapshot) = record.execution_body.clone() else {
        return Err("执行快照不存在，不能更新待办".into());
    };
    let text =
        String::from_utf8(snapshot.clone()).map_err(|_| "计划正文不是 UTF-8 文件".to_string())?;
    let updated = plan_steps::set_step_status(&text, index, status)?;
    let steps = plan_steps::parse_steps(&updated)?;
    let bytes = updated.into_bytes();

    let disk_note = match read_disk_plan_body(record) {
        Ok(disk) if disk == snapshot => {
            let written = validate_managed_plan_path(&record.plans_root, &record.body_path, false)
                .and_then(|path| {
                    fs::write(&path, &bytes)
                        .map_err(|err| format!("写回计划文件 {} 失败: {err}", path.display()))
                });
            match written {
                Ok(()) => {
                    // 写回后的正文就是最新提交版本，退回待执行时不应触发刷新或外部更新提示
                    record.mark_submitted(bytes.clone());
                    None
                }
                Err(message) => Some(format!("{message}；进度只记录在本次执行中")),
            }
        }
        Ok(_) => Some("计划文件已在外部修改，未写回磁盘；进度只记录在本次执行中".into()),
        Err(message) => Some(format!("{message}；进度只记录在本次执行中")),
    };
    record.execution_body = Some(bytes);

    let step = &steps[index - 1];
    Ok(StepUpdate {
        text: step.text.clone(),
        done: steps.iter().filter(|step| step.status.settled()).count(),
        total: steps.len(),
        disk_note,
    })
}

/// 本轮使用的正文里待办是否全部完成或跳过；格式不符时视为未处理完。
pub fn all_steps_settled(record: &PlanRecord) -> bool {
    read_plan_text(record)
        .ok()
        .and_then(|text| plan_steps::parse_steps(&text).ok())
        .is_some_and(|steps| steps.iter().all(|step| step.status.settled()))
}

/// 计划流程对一次写入的闸门：撤销、执行中锁定正文、先 start_plan、刷新阶段与变化文件提示。
/// 在写工具的阻塞线程里调用；运行模式能否写这类目标已由放行决策判断过。
pub fn write_gate(ctx: &ToolContext, target: FileTarget) -> Result<(), String> {
    let Some(plan) = &ctx.current_plan else {
        return Ok(());
    };
    let record = plan.record.blocking_lock();
    if record.status == PlanStatus::Discarded
        && (target == FileTarget::Plan || ctx.mode == RunMode::Plan)
    {
        return Err("当前计划已撤销，不能再修改计划文件".to_string());
    }
    if target == FileTarget::Plan && record.status == PlanStatus::Running {
        return Err("计划已开始执行，当前正文已锁定，不能修改".to_string());
    }
    if ctx.mode == RunMode::Execute && target == FileTarget::Workspace {
        match record.status {
            PlanStatus::Pending => {
                if ctx.plan_turn.requires_start_before_write() {
                    return Err("当前计划尚未开始执行；请先调用 start_plan".to_string());
                }
            }
            PlanStatus::Running => {
                ctx.plan_turn.mark_attempted();
                if record.refresh_required {
                    return Err(
                        "计划正文相对上次提交已变化；请先读取当前执行快照并调用 submit_plan 更新标题和摘要"
                            .to_string(),
                    );
                }
                if let Some(notice) = take_changed_files_notice(ctx) {
                    return Err(notice);
                }
            }
            PlanStatus::Completed | PlanStatus::Discarded => {}
        }
    }
    Ok(())
}

/// 开始执行后把计划期间读过且已变化的工作区文件交回模型，同一轮只通知一次。
pub fn take_changed_files_notice(ctx: &ToolContext) -> Option<String> {
    if ctx.plan_turn.changes_notified() {
        return None;
    }
    let changed = ctx.read_state.changed_files(&ctx.workspace_root);
    ctx.plan_turn.mark_changes_notified();
    if changed.is_empty() {
        None
    } else {
        Some(format!(
            "{}\n请先重新读取这些文件后再继续",
            changed_files_notice(&changed, &ctx.workspace_root)
        ))
    }
}

/// 确认工作区 id 只对应 plans 根下的一个普通目录名。
pub fn validate_workspace_id(workspace_id: &str) -> Result<(), String> {
    let rejected = || {
        Err(format!(
            "工作区 id {workspace_id:?} 不能作为计划目录名，已拒绝访问"
        ))
    };
    // 数据目录跨设备同步，Unix 上合法的 `\`、`:` 到 Windows 会变成路径分隔或盘符
    if workspace_id.contains(['/', '\\', ':']) {
        return rejected();
    }
    let path = Path::new(workspace_id);
    let mut components = path.components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(part)), None) if part == workspace_id => Ok(()),
        _ => rejected(),
    }
}

/// 创建并校验当前工作区的计划目录；返回清理后的计划根与工作区目录。
pub fn prepare_workspace_plans_dir(
    plans_dir: &Path,
    workspace_id: &str,
) -> Result<(PathBuf, PathBuf), String> {
    validate_workspace_id(workspace_id)?;
    fs::create_dir_all(plans_dir)
        .map_err(|err| format!("创建计划目录 {} 失败: {err}", plans_dir.display()))?;
    let root = canonical_dir(plans_dir)?;
    let candidate = root.join(workspace_id);
    match fs::symlink_metadata(&candidate) {
        Ok(meta) => {
            if is_reparse_point(&meta) {
                return Err("计划目录经符号链接指向计划根目录之外".into());
            }
            if !meta.is_dir() {
                return Err(format!("计划目录 {} 不是目录", candidate.display()));
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir(&candidate)
                .map_err(|err| format!("创建计划目录 {} 失败: {err}", candidate.display()))?;
        }
        Err(err) => return Err(format!("读取计划目录 {} 失败: {err}", candidate.display())),
    }
    let workspace_dir = canonical_dir(&candidate)?;
    if !is_strictly_within(&workspace_dir, &root) {
        return Err("计划目录经符号链接指向计划根目录之外".into());
    }
    Ok((root, workspace_dir))
}

/// 定位待删除的工作区计划目录；目标必须严格位于 plans 根内，且不能是重解析点。
pub fn workspace_plan_dir_for_removal(
    plans_dir: &Path,
    workspace_id: &str,
) -> Result<Option<PathBuf>, String> {
    validate_workspace_id(workspace_id)?;
    let root = match fs::canonicalize(plans_dir) {
        Ok(path) => clean_path(&path),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("解析计划目录 {} 失败: {err}", plans_dir.display())),
    };
    let candidate = root.join(workspace_id);
    let meta = match fs::symlink_metadata(&candidate) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("读取计划目录 {} 失败: {err}", candidate.display())),
    };
    if is_reparse_point(&meta) {
        return Err("待删除的计划目录是符号链接，已拒绝删除".into());
    }
    if !meta.is_dir() {
        return Err("待删除的计划路径不是目录，已拒绝删除".into());
    }
    let target = canonical_dir(&candidate)?;
    if !is_strictly_within(&target, &root) {
        return Err("待删除的计划目录位于计划根目录之外，已拒绝删除".into());
    }
    Ok(Some(target))
}

/// 校验登记的计划文件仍位于受管目录内，并拒绝路径中任一段重解析点。
pub fn validate_managed_plan_path(
    plans_root: &Path,
    path: &Path,
    allow_missing_final: bool,
) -> Result<PathBuf, String> {
    let root = canonical_dir(plans_root)?;
    let normalized = lexical_normalize(path);
    if !is_strictly_within(&normalized, &root) {
        return Err(format!("计划路径 {} 位于受管计划目录之外", path.display()));
    }
    let relative = normalized
        .strip_prefix(&root)
        .map_err(|_| format!("计划路径 {} 位于受管计划目录之外", path.display()))?;
    let components: Vec<_> = relative.components().collect();
    if components.is_empty()
        || components
            .iter()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(format!("计划路径 {} 不是受管计划文件", path.display()));
    }

    let mut current = root;
    for (index, component) in components.iter().enumerate() {
        current.push(component.as_os_str());
        let last = index + 1 == components.len();
        match fs::symlink_metadata(&current) {
            Ok(meta) => {
                if is_reparse_point(&meta) {
                    return Err(format!(
                        "计划路径 {} 包含符号链接，已拒绝访问",
                        path.display()
                    ));
                }
                if !last && !meta.is_dir() {
                    return Err(format!("计划路径 {} 的父路径不是目录", path.display()));
                }
            }
            Err(err)
                if last && allow_missing_final && err.kind() == std::io::ErrorKind::NotFound =>
            {
                break;
            }
            Err(err) => {
                return Err(format!("无法访问计划路径 {}: {err}", path.display()));
            }
        }
    }
    Ok(normalized)
}

/// 读取受管计划文件的原始字节。
pub fn read_disk_plan_body(record: &PlanRecord) -> Result<Vec<u8>, String> {
    let path = validate_managed_plan_path(&record.plans_root, &record.body_path, false)?;
    fs::read(&path).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            "计划正文仅保存在创建它的设备上".to_string()
        } else {
            format!("读取计划正文 {} 失败: {err}", path.display())
        }
    })
}

/// 读取本轮使用的计划正文；执行开始后返回冻结快照，忽略磁盘后续变化。
pub fn read_plan_body(record: &PlanRecord) -> Result<Vec<u8>, String> {
    if record.status == PlanStatus::Running {
        if let Some(body) = record.execution_body.as_ref() {
            return Ok(body.clone());
        }
    }
    read_disk_plan_body(record)
}

/// 计划正文作为 UTF-8 文本读取；非 UTF-8 文件按离线说明处理。
pub fn read_plan_text(record: &PlanRecord) -> Result<String, String> {
    let bytes = read_plan_body(record)?;
    String::from_utf8(bytes).map_err(|_| "计划正文不是 UTF-8 文件，无法在应用内读取".to_string())
}

/// 计划正文的稳定哈希，只用于判断磁盘是否仍是上次提交的内容。
pub fn hash_plan_body(body: &[u8]) -> String {
    Sha256::digest(body)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// 按库中的提交标记恢复本机正文快照。哈希不一致时保留已提交，但不把当前磁盘当成上次提交。
pub fn restore_submitted_state(
    record: &mut PlanRecord,
    submitted: bool,
    submitted_hash: Option<String>,
) {
    record.submitted = submitted;
    record.submitted_hash = submitted_hash;
    record.submitted_body = None;
    record.observed_body = None;
    if !submitted {
        return;
    }
    let Ok(body) = read_disk_plan_body(record) else {
        return;
    };
    record.observed_body = Some(body.clone());
    if record.submitted_hash.as_deref() == Some(hash_plan_body(&body).as_str()) {
        record.submitted_body = Some(body);
    }
}

/// 每次模型请求前比较待执行计划正文与上次观测值；执行快照不参与外部更新检测。
pub async fn take_external_update(plan: &SharedPlan) -> bool {
    let mut record = plan.lock().await;
    if record.status != PlanStatus::Pending {
        return false;
    }
    let Ok(current) = read_disk_plan_body(&record) else {
        return false;
    };
    let changed = record
        .observed_body
        .as_deref()
        .is_some_and(|seen| seen != current.as_slice());
    if changed {
        record.observed_body = Some(current);
    }
    changed
}

fn canonical_dir(path: &Path) -> Result<PathBuf, String> {
    fs::canonicalize(path)
        .map(|value| clean_path(&value))
        .map_err(|err| format!("解析计划目录 {} 失败: {err}", path.display()))
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let cleaned = clean_path(path);
    let mut result = PathBuf::new();
    for component in cleaned.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                result.pop();
            }
            other => result.push(other.as_os_str()),
        }
    }
    result
}

fn is_strictly_within(child: &Path, parent: &Path) -> bool {
    child != parent && is_same_or_within(child, parent)
}

#[cfg(windows)]
fn is_reparse_point(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;

    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    meta.file_type().is_symlink() || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
}

#[cfg(not(windows))]
fn is_reparse_point(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    fn link_dir(target: &Path, link: &Path) -> bool {
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    }

    #[cfg(not(windows))]
    fn link_dir(target: &Path, link: &Path) -> bool {
        std::os::unix::fs::symlink(target, link).is_ok()
    }

    #[cfg(windows)]
    fn link_file(target: &Path, link: &Path) -> bool {
        std::process::Command::new("cmd")
            .args(["/C", "mklink"])
            .arg(link)
            .arg(target)
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    }

    #[cfg(not(windows))]
    fn link_file(target: &Path, link: &Path) -> bool {
        std::os::unix::fs::symlink(target, link).is_ok()
    }

    #[test]
    fn workspace_ids_must_be_single_normal_components() {
        assert!(validate_workspace_id("workspace-1").is_ok());
        for invalid in [
            "",
            ".",
            "..",
            "../escape",
            "a/b",
            r"a\b",
            "C:",
            r"C:\outside",
        ] {
            assert!(validate_workspace_id(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn execution_reads_use_the_frozen_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        let path = root.join("plan.md");
        fs::write(&path, "external edit").unwrap();
        let mut record = PlanRecord::new("p1".into(), "s1".into(), "w1".into(), root, path);
        record.status = PlanStatus::Running;
        record.execution_body = Some(b"frozen".to_vec());

        assert_eq!(read_plan_body(&record).unwrap(), b"frozen");
        assert_eq!(read_disk_plan_body(&record).unwrap(), b"external edit");
    }

    const STEPS_BODY: &str = "# 目标\n\n## 待办\n\n- [ ] 改代码\n- [ ] 补测试\n";

    fn running_record(dir: &Path, body: &str) -> PlanRecord {
        let root = fs::canonicalize(dir).unwrap();
        let path = root.join("plan.md");
        fs::write(&path, body).unwrap();
        let mut record = PlanRecord::new("p1".into(), "s1".into(), "w1".into(), root, path);
        record.mark_submitted(body.as_bytes().to_vec());
        begin_execution(&mut record).unwrap();
        record
    }

    #[test]
    fn restore_submitted_state_rebuilds_or_marks_refresh() {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        let path = root.join("plan.md");
        fs::write(&path, STEPS_BODY).unwrap();
        let mut record = PlanRecord::new("p1".into(), "s1".into(), "w1".into(), root, path.clone());
        let hash = hash_plan_body(STEPS_BODY.as_bytes());
        restore_submitted_state(&mut record, true, Some(hash));
        assert!(record.submitted);
        assert_eq!(
            record.submitted_body.as_deref(),
            Some(STEPS_BODY.as_bytes())
        );

        fs::write(&path, "# 目标\n\n## 待办\n\n- [ ] 改过的步骤\n").unwrap();
        restore_submitted_state(
            &mut record,
            true,
            Some(hash_plan_body(STEPS_BODY.as_bytes())),
        );
        assert!(record.submitted);
        assert!(record.submitted_body.is_none());
        begin_execution(&mut record).unwrap();
        assert!(record.refresh_required);
    }

    #[test]
    fn execution_requires_a_trailing_steps_section() {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        let path = root.join("plan.md");
        fs::write(&path, "1. 没有待办小节\n").unwrap();
        let mut record = PlanRecord::new("p1".into(), "s1".into(), "w1".into(), root, path);
        record.mark_submitted("1. 没有待办小节\n".as_bytes().to_vec());

        let error = begin_execution(&mut record).unwrap_err();
        assert!(error.contains("缺少「待办」"), "{error}");
        assert_eq!(record.status, PlanStatus::Pending);
    }

    #[test]
    fn step_updates_write_back_and_track_submitted_body() {
        let dir = tempfile::tempdir().unwrap();
        let mut record = running_record(dir.path(), STEPS_BODY);

        let update = update_step(&mut record, 1, StepStatus::Done).unwrap();
        assert_eq!(update.text, "改代码");
        assert_eq!((update.done, update.total), (1, 2));
        assert!(update.disk_note.is_none());
        let expected = STEPS_BODY.replacen("- [ ] 改代码", "- [x] 改代码", 1);
        assert_eq!(fs::read_to_string(&record.body_path).unwrap(), expected);
        assert_eq!(record.execution_body.as_deref(), Some(expected.as_bytes()));
        assert_eq!(record.submitted_body.as_deref(), Some(expected.as_bytes()));
        assert_eq!(record.observed_body.as_deref(), Some(expected.as_bytes()));
        assert!(!all_steps_settled(&record));

        update_step(&mut record, 2, StepStatus::Skipped).unwrap();
        assert!(all_steps_settled(&record));
    }

    #[test]
    fn step_updates_keep_external_edits_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let mut record = running_record(dir.path(), STEPS_BODY);
        fs::write(&record.body_path, "external edit").unwrap();

        let update = update_step(&mut record, 1, StepStatus::InProgress).unwrap();
        assert!(update.disk_note.unwrap().contains("外部修改"));
        assert_eq!(
            fs::read_to_string(&record.body_path).unwrap(),
            "external edit"
        );
        assert!(String::from_utf8(record.execution_body.clone().unwrap())
            .unwrap()
            .contains("- [~] 改代码"));
        assert_eq!(
            record.submitted_body.as_deref(),
            Some(STEPS_BODY.as_bytes())
        );
    }

    #[test]
    fn step_updates_require_a_running_plan() {
        let dir = tempfile::tempdir().unwrap();
        let mut record = running_record(dir.path(), STEPS_BODY);
        record.status = PlanStatus::Pending;
        record.clear_execution_state();

        let error = update_step(&mut record, 1, StepStatus::Done).unwrap_err();
        assert!(error.contains("start_plan"), "{error}");
        assert_eq!(fs::read_to_string(&record.body_path).unwrap(), STEPS_BODY);
    }

    #[test]
    fn managed_plan_paths_reject_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        let plans = root.join("plans");
        let workspace = plans.join("workspace");
        fs::create_dir_all(&workspace).unwrap();
        let plans = fs::canonicalize(&plans).unwrap();
        let outside = root.join("outside.md");
        fs::write(&outside, "secret").unwrap();
        let linked = plans.join("workspace").join("plan.md");
        if link_file(&outside, &linked) {
            assert!(validate_managed_plan_path(&plans, &linked, false).is_err());
        }

        let outside_dir = root.join("outside-dir");
        fs::create_dir_all(&outside_dir).unwrap();
        fs::write(outside_dir.join("plan.md"), "secret").unwrap();
        let linked_dir = plans.join("linked-workspace");
        if link_dir(&outside_dir, &linked_dir) {
            assert!(
                validate_managed_plan_path(&plans, &linked_dir.join("plan.md"), false).is_err()
            );
        }
    }

    #[test]
    fn workspace_cleanup_stays_strictly_inside_the_plans_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        let plans = root.join("plans");
        fs::create_dir_all(&plans).unwrap();
        let plans = fs::canonicalize(&plans).unwrap();
        assert!(workspace_plan_dir_for_removal(&plans, "..").is_err());
        assert!(workspace_plan_dir_for_removal(&plans, ".").is_err());

        let outside = root.join("outside");
        fs::create_dir_all(&outside).unwrap();
        let sentinel = outside.join("keep.txt");
        fs::write(&sentinel, "keep").unwrap();
        let linked = plans.join("linked");
        if link_dir(&outside, &linked) {
            assert!(workspace_plan_dir_for_removal(&plans, "linked").is_err());
            assert!(sentinel.exists());
        }
    }
}

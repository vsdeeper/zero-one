use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::db::inspect;
use crate::db::manager::{supported_schema_version, DbManager};
use crate::db::paths::{
    ResolvedPaths, DB_BACKUP_FILE_NAME, DB_SNAPSHOT_TMP_FILE_NAME, SYNC_MARKER_FILE_NAME,
};
use crate::dto::sync::{SyncDataDto, SyncDirection};
use crate::error::{AppError, AppResult};
use crate::services::agent::AgentHub;
use crate::services::workspace::WorkspaceService;

use super::config::has_marker;
use super::data::SyncData;
use super::{blocking, mirror, preview, snapshot};

const AGENT_BUSY_PULL_MESSAGE: &str = "有对话正在运行，请等待结束后再拉取";

/// 推送：本地数据 → 云盘新快照，返回更新后的同步数据
pub async fn push(manager: &DbManager, paths: &ResolvedPaths) -> AppResult<SyncDataDto> {
    match run_push(manager, paths).await {
        Ok((snapshot_name, schema_version, local_modified)) => persist(paths, |data| {
            data.record_success(
                SyncDirection::Push,
                snapshot_name,
                schema_version,
                local_modified,
            )
        }),
        Err(err) => fail(paths, SyncDirection::Push, err),
    }
}

/// 拉取换库标记：离开作用域时清掉，避免失败路径一直挡住重连
struct SwapGuard<'a> {
    manager: &'a DbManager,
}

impl Drop for SwapGuard<'_> {
    fn drop(&mut self) {
        self.manager.end_swap();
    }
}

/// 有对话正在运行时拒绝拉取
async fn reject_if_agent_busy(agent: &AgentHub) -> AppResult<()> {
    if agent.is_busy().await {
        return Err(AppError::InvalidArgument(AGENT_BUSY_PULL_MESSAGE.into()));
    }
    Ok(())
}

/// 拉取：云盘最新快照 → 本地库，返回更新后的同步数据
pub async fn pull(
    manager: &DbManager,
    paths: &ResolvedPaths,
    workspaces: &WorkspaceService,
    agent: &AgentHub,
) -> AppResult<SyncDataDto> {
    manager.begin_swap();
    let _swap = SwapGuard { manager };
    reject_if_agent_busy(agent).await?;
    // 轮次已结束时标题请求仍可能在写库，关池前等它落定
    agent.wait_for_titles().await;
    // 等正在进行的工作区读写结束，再关池换库，避免写入落到即将被替换的旧库
    let _workspace_lock = workspaces.lock_exclusive().await;
    let result = run_pull(manager, paths, agent).await;
    let backup = paths.data_dir.join(DB_BACKUP_FILE_NAME);
    // 关池后主库可能已被替换，内存会话不能再写回
    let db_closed = !manager.is_connected().await;
    // 连接池可能已被关闭；换库窗口内只能走专用重连，普通 connect 会被拒绝
    if db_closed {
        if let Err(err) = manager.connect_during_swap().await {
            if result.is_ok() {
                // 主库已替换，就绪标记仍为 true 时后续 list 会跳过默认工作区补登记
                workspaces.invalidate_default_ready().await;
                agent.reset_after_pull().await;
                return fail(
                    paths,
                    SyncDirection::Pull,
                    pull_error(format!("拉取后数据库重连失败: {err}"), &backup),
                );
            }
            tracing::warn!("同步后数据库重连失败: {err}");
        }
    }
    if result.is_ok() || db_closed {
        agent.reset_after_pull().await;
    }
    match result {
        Ok((snapshot_name, schema_version)) => {
            match finish_pull(manager, paths, workspaces, snapshot_name, schema_version).await {
                Ok(dto) => Ok(dto),
                Err(err) => fail(
                    paths,
                    SyncDirection::Pull,
                    pull_error(format!("拉取后收尾失败: {err}"), &backup),
                ),
            }
        }
        Err(AppError::InvalidArgument(message)) if message == AGENT_BUSY_PULL_MESSAGE => {
            Err(AppError::InvalidArgument(message))
        }
        Err(err) => fail(paths, SyncDirection::Pull, err),
    }
}

/// 换库成功后补齐默认工作区、合并 WAL 并写入成功状态
async fn finish_pull(
    manager: &DbManager,
    paths: &ResolvedPaths,
    workspaces: &WorkspaceService,
    snapshot_name: String,
    schema_version: Option<u32>,
) -> AppResult<SyncDataDto> {
    // 补登记可能改写主库，基准须在默认工作区就绪之后读取
    workspaces.reset_after_pull().await?;
    manager.checkpoint().await?;
    let local_modified = paths
        .target
        .file_path()
        .and_then(preview::local_data_mtime)
        .map(preview::system_time_millis);
    persist(paths, |data| {
        data.record_success(
            SyncDirection::Pull,
            snapshot_name,
            schema_version,
            local_modified,
        )
    })
}

/// 合并 WAL 后读取本地库修改时间，作为同步基准。
/// 合并后关闭连接不会再写主库，否则基准之后的一次关库合并会被误判为本机有改动
async fn settle_local_modified(manager: &DbManager, paths: &ResolvedPaths) -> Option<i64> {
    if let Err(err) = manager.checkpoint().await {
        tracing::warn!("同步后合并 WAL 失败: {err}");
    }
    paths
        .target
        .file_path()
        .and_then(preview::local_data_mtime)
        .map(preview::system_time_millis)
}

/// 推送编排：VACUUM INTO 在本地生成一致快照，再镜像文件并上传快照；
/// 返回快照名、schema 版本与导出前的本地库修改时间
async fn run_push(
    manager: &DbManager,
    paths: &ResolvedPaths,
) -> AppResult<(String, Option<u32>, Option<i64>)> {
    local_db_path(paths)?;
    let remote_dir = {
        let paths = paths.clone();
        blocking(move || remote_dir_of(&paths)).await?
    };
    // 在导出前取基准：推送期间的写入只会让本机显示有改动，不会漏报
    let local_modified = settle_local_modified(manager, paths).await;

    // VACUUM INTO 读的是一个事务内的一致视图，含 WAL 中尚未合并的数据，推送期间的写入不会撕裂快照
    let tmp = paths.data_dir.join(DB_SNAPSHOT_TMP_FILE_NAME);
    remove_snapshot_tmp(&tmp).map_err(io_to_sync)?;
    let result = async {
        manager.export_snapshot(&tmp).await?;
        // 临时快照的副档不是受管项，留着会被镜像上云
        remove_wal_files(&tmp).map_err(io_to_sync)?;
        let schema_version = manager.schema_version().await.ok();
        let data_dir = paths.data_dir.clone();
        let tmp = tmp.clone();
        let name = blocking(move || upload(&data_dir, &remote_dir, &tmp)).await?;
        Ok((name, schema_version, local_modified))
    }
    .await;
    let _ = remove_snapshot_tmp(&tmp);
    result
}

/// 镜像数据目录并把本地快照复制为新快照，最后清理超出保留份数的旧快照。
/// 不走「临时名 + rename」：云盘客户端会把瞬间消失的临时文件记成上传失败；
/// 万一留下半截快照，拉取前的 quick_check 也会拒绝它
fn upload(data_dir: &Path, remote_dir: &Path, local_snapshot: &Path) -> AppResult<String> {
    mirror::mirror(data_dir, remote_dir).map_err(io_to_sync)?;

    let name = snapshot::allocate_name(|candidate| remote_dir.join(candidate).exists())?;
    let target = remote_dir.join(&name);
    if let Err(err) = fs::copy(local_snapshot, &target) {
        let _ = fs::remove_file(&target);
        return Err(AppError::Sync(format!("上传快照失败: {err}")));
    }

    for old in snapshot::prunable(&read_dir_names(remote_dir), snapshot::SNAPSHOT_KEEP) {
        let _ = fs::remove_file(remote_dir.join(&old));
    }
    Ok(name)
}

/// 拉取编排：失败时清理本地 `.partial`，本地库保持原样或可从备份回滚
async fn run_pull(
    manager: &DbManager,
    paths: &ResolvedPaths,
    agent: &AgentHub,
) -> AppResult<(String, Option<u32>)> {
    let local_db = local_db_path(paths)?.to_path_buf();
    let partial = partial_path(&local_db);
    let result = replace_from_remote(manager, paths, agent, &local_db, &partial).await;
    if result.is_err() {
        let _ = fs::remove_file(&partial);
    }
    result
}

/// 先把最新快照下载到本地并校验，通过后才备份、关池、镜像并替换本地库
async fn replace_from_remote(
    manager: &DbManager,
    paths: &ResolvedPaths,
    agent: &AgentHub,
    local_db: &Path,
    partial: &Path,
) -> AppResult<(String, Option<u32>)> {
    let (remote_dir, remote_name) = {
        let paths = paths.clone();
        let partial = partial.to_path_buf();
        blocking(move || download_latest(&paths, &partial)).await?
    };

    // 校验在关池之前完成，不合格的快照不会动到本地库
    let schema_version = verify_snapshot(partial).await?;

    // 下载期间可能新开了对话，关池前再拦一次，本地库保持不动
    reject_if_agent_busy(agent).await?;

    // 换库不可逆，先留一份本机备份作为回滚点
    let backup = paths.data_dir.join(DB_BACKUP_FILE_NAME);
    backup_local(manager, local_db, &backup).await?;

    // 备份期间仍可能启动对话
    reject_if_agent_busy(agent).await?;
    agent.wait_for_titles().await;

    // 释放本地库占用，后续镜像与替换才能在 Windows 上成功
    manager.close().await?;

    let data_dir = paths.data_dir.clone();
    let local_db = local_db.to_path_buf();
    let partial = partial.to_path_buf();
    blocking(move || {
        mirror::mirror(&remote_dir, &data_dir)
            .map_err(|err| pull_error(format!("镜像云盘数据失败: {err}"), &backup))?;
        // 关池通常会合并并删除 WAL；万一残留，旧 WAL 会被回放到新库上造成损坏
        remove_wal_files(&local_db)
            .map_err(|err| pull_error(format!("清理本地 WAL 副档失败: {err}"), &backup))?;
        fs::rename(&partial, &local_db)
            .map_err(|err| pull_error(format!("替换本地库失败: {err}"), &backup))
    })
    .await?;

    Ok((remote_name, Some(schema_version)))
}

/// 选出云盘最新快照并复制到本地 `.partial`，返回云盘目录与快照名
fn download_latest(paths: &ResolvedPaths, partial: &Path) -> AppResult<(PathBuf, String)> {
    let remote_dir = remote_dir_of(paths)?;
    let name = snapshot::pick_latest(&read_dir_names(&remote_dir))
        .ok_or_else(|| AppError::Sync("云盘上没有任何快照".to_string()))?;
    fs::copy(remote_dir.join(&name), partial)
        .map_err(|err| AppError::Sync(format!("复制云盘快照失败: {err}")))?;
    Ok((remote_dir, name))
}

/// 校验下载的快照：能打开、结构完好、schema 不高于本应用支持的版本；返回快照的 schema 版本
async fn verify_snapshot(path: &Path) -> AppResult<u32> {
    let info = inspect::inspect_file(path).await.map_err(|err| {
        AppError::Sync(format!("云盘快照无法读取，可能尚未下载完整或已损坏: {err}"))
    })?;
    if !info.integrity_errors.is_empty() {
        return Err(AppError::Sync(format!(
            "云盘快照已损坏: {}",
            info.integrity_errors.join("; ")
        )));
    }
    // 旧版应用拉取新版库会让迁移失败、重连循环永远失败，提前拦下
    let supported = supported_schema_version();
    if info.schema_version > supported {
        return Err(AppError::Sync(format!(
            "云盘快照由更高版本应用生成（schema {} > 本机支持 {supported}），请先升级应用",
            info.schema_version
        )));
    }
    Ok(info.schema_version)
}

/// 换库前备份本地库：连接可用时用 VACUUM INTO 得到含 WAL 数据的一致副本，不可用时退回文件复制
async fn backup_local(manager: &DbManager, local_db: &Path, backup: &Path) -> AppResult<()> {
    let backup_error =
        |err: String| AppError::Sync(format!("备份本地库到 {} 失败: {err}", backup.display()));
    remove_if_exists(backup).map_err(|err| backup_error(err.to_string()))?;
    if manager.is_connected().await {
        manager
            .vacuum_into(backup)
            .await
            .map_err(|err| backup_error(err.to_string()))
    } else if local_db.exists() {
        fs::copy(local_db, backup)
            .map(|_| ())
            .map_err(|err| backup_error(err.to_string()))
    } else {
        Ok(())
    }
}

/// 取文件库路径；内存库不支持同步
fn local_db_path(paths: &ResolvedPaths) -> AppResult<&Path> {
    paths
        .target
        .file_path()
        .ok_or_else(|| AppError::Sync("内存库不支持同步".to_string()))
}

/// pull 时快照先落到主库旁的 `.partial`，与主库同盘才能原子 rename
fn partial_path(local_db: &Path) -> PathBuf {
    PathBuf::from(format!("{}.partial", local_db.to_string_lossy()))
}

/// 解析并校验云盘目录：未配置、不存在、缺少同步标记分开提示
fn remote_dir_of(paths: &ResolvedPaths) -> AppResult<PathBuf> {
    let data = SyncData::load(&paths.sync_path);
    let raw = data.remote_data_dir.trim();
    if raw.is_empty() {
        return Err(AppError::Sync("请先选择云盘同步目录".to_string()));
    }
    let dir = PathBuf::from(raw);
    if !dir.is_dir() {
        return Err(AppError::Sync(format!("云盘目录不存在: {}", dir.display())));
    }
    if !has_marker(&dir) {
        return Err(AppError::Sync(format!(
            "云盘目录缺少同步标记 {SYNC_MARKER_FILE_NAME}，请重新选择同步目录"
        )));
    }
    Ok(dir)
}

/// 删除主库的 `-wal`/`-shm` 副档；不存在视为成功
fn remove_wal_files(local_db: &Path) -> io::Result<()> {
    for suffix in ["-wal", "-shm"] {
        remove_if_exists(&PathBuf::from(format!(
            "{}{suffix}",
            local_db.to_string_lossy()
        )))?;
    }
    Ok(())
}

fn remove_snapshot_tmp(tmp: &Path) -> io::Result<()> {
    remove_if_exists(tmp)?;
    remove_wal_files(tmp)
}

fn remove_if_exists(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

/// 应用一次状态变更并落盘，返回最新同步数据
fn persist(paths: &ResolvedPaths, mutate: impl FnOnce(&mut SyncData)) -> AppResult<SyncDataDto> {
    let mut data = SyncData::load(&paths.sync_path);
    mutate(&mut data);
    data.save(&paths.sync_path)?;
    Ok(data.to_dto())
}

/// 记录失败状态并落盘，再把原错误返回前端
fn fail(paths: &ResolvedPaths, direction: SyncDirection, err: AppError) -> AppResult<SyncDataDto> {
    let mut data = SyncData::load(&paths.sync_path);
    data.record_failure(direction, err.to_string());
    let _ = data.save(&paths.sync_path);
    Err(err)
}

/// 拉取失败时把备份位置带进错误，用户可据此手工回滚
fn pull_error(message: String, backup: &Path) -> AppError {
    AppError::Sync(format!(
        "{message}；换库前已备份本地库到 {}，可手工回滚",
        backup.display()
    ))
}

/// 列出目录下的文件名（仅文件）。用 DirEntry::file_type 而非 Path::is_file，
/// 避免 follow 云盘 reparse point 触发网络访问而阻塞
pub(crate) fn read_dir_names(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .filter(|entry| entry.file_type().map(|ft| ft.is_file()).unwrap_or(false))
                .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn io_to_sync(err: io::Error) -> AppError {
    AppError::Sync(err.to_string())
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use sqlx::sqlite::SqliteConnectOptions;
    use sqlx::{ConnectOptions, Connection};

    use super::*;
    use crate::db::paths::{resolve_paths, DB_FILE_NAME};

    fn temp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("sync-engine-test-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 构造应用数据根 + 用户数据根下的 data/ 与带标记的云盘目录，并把云盘目录写进 sync.json
    fn build_paths(root: &Path, remote: &Path) -> ResolvedPaths {
        let app_dir = root.join("app");
        let user_dir = root.join("user");
        fs::create_dir_all(&app_dir).unwrap();
        let paths = resolve_paths(&app_dir, &user_dir).unwrap();
        SyncData::new(remote.to_string_lossy().to_string())
            .save(&paths.sync_path)
            .unwrap();
        if remote.is_dir() {
            fs::write(remote.join(SYNC_MARKER_FILE_NAME), b"").unwrap();
        }
        paths
    }

    async fn connected(paths: &ResolvedPaths) -> DbManager {
        let manager = DbManager::new(paths.target.clone());
        manager.connect().await.unwrap();
        manager
    }

    async fn pull_idle(manager: &DbManager, paths: &ResolvedPaths) -> AppResult<SyncDataDto> {
        let workspaces = WorkspaceService::new(manager.clone(), paths.clone());
        let agent = AgentHub::new();
        pull(manager, paths, &workspaces, &agent).await
    }

    async fn cleanup(manager: DbManager, base: PathBuf, remote: PathBuf) {
        manager.close().await.unwrap();
        let _ = fs::remove_dir_all(base);
        let _ = fs::remove_dir_all(remote);
    }

    /// 生成一个只有迁移记录的库文件，用于模拟其他版本应用推送的快照
    async fn write_snapshot_with_version(path: &Path, version: i64) {
        let mut conn = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .connect()
            .await
            .unwrap();
        sqlx::query(
            "CREATE TABLE _sqlx_migrations (version BIGINT PRIMARY KEY, description TEXT NOT NULL, \
             installed_on TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP, success BOOLEAN NOT NULL, \
             checksum BLOB NOT NULL, execution_time BIGINT NOT NULL)",
        )
        .execute(&mut conn)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time) \
             VALUES (?, 'future', 1, x'', 0)",
        )
        .bind(version)
        .execute(&mut conn)
        .await
        .unwrap();
        conn.close().await.unwrap();
    }

    #[tokio::test]
    async fn push_creates_snapshot_and_mirrors_assets() {
        let base = temp_dir("push");
        let remote = temp_dir("push-remote");
        let paths = build_paths(&base, &remote);
        let manager = connected(&paths).await;

        fs::write(paths.data_dir.join("note.txt"), b"asset").unwrap();
        // 应用数据根的本机 UI 偏好不应进入可同步工作区镜像
        fs::write(paths.app_dir.join("settings.json"), b"{}").unwrap();

        let dto = push(&manager, &paths).await.unwrap();
        let name = dto.snapshot_name.clone().unwrap();
        assert_eq!(
            dto.last_status,
            Some(crate::dto::sync::SyncResultKind::Success)
        );
        assert_eq!(dto.schema_version, Some(supported_schema_version()));
        assert!(remote.join(&name).exists());
        assert_eq!(fs::read(remote.join("note.txt")).unwrap(), b"asset");
        assert!(!remote.join("settings.json").exists());
        assert!(!remote.join(DB_BACKUP_FILE_NAME).exists());
        // 同步标记不能被镜像删掉，本地临时快照用完即删
        assert!(remote.join(SYNC_MARKER_FILE_NAME).exists());
        assert!(!paths.data_dir.join(DB_SNAPSHOT_TMP_FILE_NAME).exists());

        let info = inspect::inspect_file(&remote.join(&name)).await.unwrap();
        assert!(info.integrity_errors.is_empty());
        assert_eq!(info.schema_version, supported_schema_version());

        cleanup(manager, base, remote).await;
    }

    /// 推送后两侧无改动；重启（关池重连）不算改动，真实写入与其他设备推送才算
    #[tokio::test]
    async fn push_records_baseline_for_preview() {
        let base = temp_dir("push-baseline");
        let remote = temp_dir("push-baseline-remote");
        let paths = build_paths(&base, &remote);
        let manager = connected(&paths).await;
        let changes = |paths: &ResolvedPaths| {
            let dto = preview::preview(paths).unwrap();
            (dto.local_changed, dto.remote_changed)
        };

        push(&manager, &paths).await.unwrap();
        assert_eq!(changes(&paths), (Some(false), Some(false)));

        manager.close().await.unwrap();
        manager.connect().await.unwrap();
        assert_eq!(changes(&paths), (Some(false), Some(false)));

        std::thread::sleep(std::time::Duration::from_millis(20));
        let pool = manager.get_pool().await.unwrap();
        sqlx::query("CREATE TABLE local_edit (x INTEGER)")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(changes(&paths), (Some(true), Some(false)));

        fs::write(remote.join("app-29991231-235959+0800.db"), b"x").unwrap();
        assert_eq!(changes(&paths), (Some(true), Some(true)));

        cleanup(manager, base, remote).await;
    }

    #[tokio::test]
    async fn push_rejects_remote_without_marker() {
        let base = temp_dir("no-marker");
        let remote = temp_dir("no-marker-remote");
        let paths = build_paths(&base, &remote);
        fs::remove_file(remote.join(SYNC_MARKER_FILE_NAME)).unwrap();
        fs::write(remote.join("user-file.txt"), b"keep").unwrap();
        let manager = connected(&paths).await;

        let err = push(&manager, &paths).await.unwrap_err();

        assert!(err.to_string().contains("同步标记"));
        assert_eq!(fs::read(remote.join("user-file.txt")).unwrap(), b"keep");

        cleanup(manager, base, remote).await;
    }

    #[tokio::test]
    async fn pull_restores_latest_snapshot_and_keeps_backup() {
        let base = temp_dir("pull");
        let remote = temp_dir("pull-remote");
        let paths = build_paths(&base, &remote);
        let manager = connected(&paths).await;

        fs::write(paths.data_dir.join("note.txt"), b"v1").unwrap();
        push(&manager, &paths).await.unwrap();

        // 本机在推送后继续改动，拉取应恢复成云盘版本
        fs::write(paths.data_dir.join("note.txt"), b"v2").unwrap();

        let dto = pull_idle(&manager, &paths).await.unwrap();

        let preview = preview::preview(&paths).unwrap();
        assert_eq!(preview.local_changed, Some(false));
        assert_eq!(preview.remote_changed, Some(false));
        let workspaces = WorkspaceService::new(manager.clone(), paths.clone());
        let list = workspaces.list().await.unwrap();
        assert_eq!(list[0].id, "chat");
        let preview = preview::preview(&paths).unwrap();
        assert_eq!(preview.local_changed, Some(false));
        let local_db = paths.data_dir.join(DB_FILE_NAME);
        assert_eq!(fs::read(paths.data_dir.join("note.txt")).unwrap(), b"v1");
        assert!(paths.data_dir.join(DB_BACKUP_FILE_NAME).exists());
        assert!(!partial_path(&local_db).exists());
        assert_eq!(dto.schema_version, Some(supported_schema_version()));
        assert!(manager.is_connected().await);

        cleanup(manager, base, remote).await;
    }

    /// 主库已替换后补登记失败：须把失败写入 sync.json，并保留换库前备份
    #[tokio::test]
    async fn pull_persists_failure_when_reset_after_replace_fails() {
        let base = temp_dir("pull-reset-fail");
        let remote = temp_dir("pull-reset-fail-remote");
        let paths = build_paths(&base, &remote);
        let manager = connected(&paths).await;
        push(&manager, &paths).await.unwrap();

        if let Some(parent) = paths.chat_workspace_dir.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let _ = fs::remove_dir_all(&paths.chat_workspace_dir);
        fs::write(&paths.chat_workspace_dir, b"blocked").unwrap();

        let err = pull_idle(&manager, &paths).await.unwrap_err();
        assert!(
            err.to_string().contains("备份") || err.to_string().contains("app.db.bak"),
            "错误应带备份路径: {err}"
        );
        assert!(paths.data_dir.join(DB_BACKUP_FILE_NAME).exists());
        let data = SyncData::load(&paths.sync_path);
        assert_eq!(
            data.last_status,
            Some(crate::dto::sync::SyncResultKind::Failed)
        );
        assert_eq!(data.last_direction, Some(SyncDirection::Pull));
        assert!(data.error_message.is_some());
        assert!(manager.is_connected().await);

        let _ = fs::remove_file(&paths.chat_workspace_dir);
        cleanup(manager, base, remote).await;
    }

    /// 主库已替换但重连失败：须清掉默认工作区就绪标记，后续列表才能补登记
    #[tokio::test]
    async fn pull_reconnect_failure_invalidates_default_ready() {
        let base = temp_dir("pull-reconnect-fail");
        let remote = temp_dir("pull-reconnect-fail-remote");
        let paths = build_paths(&base, &remote);
        let manager = connected(&paths).await;
        let workspaces = WorkspaceService::new(manager.clone(), paths.clone());
        workspaces.list().await.unwrap();

        let pool = manager.get_pool().await.unwrap();
        sqlx::query("DELETE FROM workspaces")
            .execute(&pool)
            .await
            .unwrap();
        push(&manager, &paths).await.unwrap();

        manager.fail_next_connect_during_swap();
        let agent = AgentHub::new();
        let err = pull(&manager, &paths, &workspaces, &agent)
            .await
            .unwrap_err();
        assert!(
            err.to_string().contains("重连失败"),
            "应报告换库后重连失败: {err}"
        );
        assert!(
            err.to_string().contains("备份") || err.to_string().contains("app.db.bak"),
            "错误应带备份路径: {err}"
        );
        assert!(!manager.is_connected().await);
        let data = SyncData::load(&paths.sync_path);
        assert_eq!(
            data.last_status,
            Some(crate::dto::sync::SyncResultKind::Failed)
        );

        manager.connect().await.unwrap();
        let list = workspaces.list().await.unwrap();
        assert_eq!(list[0].id, "chat");

        cleanup(manager, base, remote).await;
    }

    /// 同时触发推送与拉取：经闸门串行后两者都成功，库仍可用
    #[tokio::test]
    async fn concurrent_push_and_pull_through_gate_both_succeed() {
        let base = temp_dir("gate");
        let remote = temp_dir("gate-remote");
        let paths = build_paths(&base, &remote);
        let manager = connected(&paths).await;
        push(&manager, &paths).await.unwrap();

        let gate = crate::services::sync::SyncGate::new();
        let (pushed, pulled) = tokio::join!(
            gate.run(push(&manager, &paths)),
            gate.run(pull_idle(&manager, &paths)),
        );

        pushed.unwrap();
        pulled.unwrap();
        assert!(!gate.is_busy());
        assert!(manager.is_connected().await);
        let pool = manager.get_pool().await.unwrap();
        sqlx::query("SELECT 1").fetch_one(&pool).await.unwrap();

        cleanup(manager, base, remote).await;
    }

    #[tokio::test]
    async fn pull_rejects_snapshot_from_newer_schema() {
        let base = temp_dir("schema");
        let remote = temp_dir("schema-remote");
        let paths = build_paths(&base, &remote);
        let manager = connected(&paths).await;

        let future = i64::from(supported_schema_version()) + 1;
        write_snapshot_with_version(&remote.join("app-20990101-000000+0800.db"), future).await;

        let err = pull_idle(&manager, &paths).await.unwrap_err();
        assert!(err.to_string().contains("更高版本"));
        assert!(!paths.data_dir.join(DB_BACKUP_FILE_NAME).exists());
        assert!(!partial_path(&paths.data_dir.join(DB_FILE_NAME)).exists());
        assert!(manager.is_connected().await);

        cleanup(manager, base, remote).await;
    }

    #[tokio::test]
    async fn pull_rejects_unreadable_snapshot() {
        let base = temp_dir("corrupt");
        let remote = temp_dir("corrupt-remote");
        let paths = build_paths(&base, &remote);
        let manager = connected(&paths).await;
        fs::write(
            remote.join("app-20990101-000000+0800.db"),
            b"not a database",
        )
        .unwrap();

        let err = pull_idle(&manager, &paths).await.unwrap_err();

        assert!(err.to_string().contains("无法读取"));
        assert!(!paths.data_dir.join(DB_BACKUP_FILE_NAME).exists());
        assert!(!partial_path(&paths.data_dir.join(DB_FILE_NAME)).exists());

        cleanup(manager, base, remote).await;
    }

    #[tokio::test]
    async fn pull_rejects_without_snapshot() {
        let base = temp_dir("no-snapshot");
        let remote = temp_dir("no-snapshot-remote");
        let paths = build_paths(&base, &remote);
        let manager = connected(&paths).await;
        fs::write(remote.join(DB_FILE_NAME), b"fake").unwrap();

        let err = pull_idle(&manager, &paths).await.unwrap_err();
        assert!(err.to_string().contains("没有任何快照"));

        cleanup(manager, base, remote).await;
    }

    #[tokio::test]
    async fn rejects_empty_remote_dir() {
        let base = temp_dir("empty");
        let remote = base.join("remote");
        let paths = build_paths(&base, &remote);
        SyncData::new("").save(&paths.sync_path).unwrap();
        let manager = connected(&paths).await;

        let err = push(&manager, &paths).await.unwrap_err();
        assert!(err.to_string().contains("请先选择云盘同步目录"));

        cleanup(manager, base, remote).await;
    }

    #[test]
    fn removes_leftover_wal_files() {
        let base = temp_dir("wal");
        let local_db = base.join(DB_FILE_NAME);
        fs::write(base.join("app.db-wal"), b"stale").unwrap();
        fs::write(base.join("app.db-shm"), b"stale").unwrap();

        remove_wal_files(&local_db).unwrap();
        // 不存在时再次调用也应成功
        remove_wal_files(&local_db).unwrap();

        assert!(!base.join("app.db-wal").exists());
        assert!(!base.join("app.db-shm").exists());
        fs::remove_dir_all(&base).unwrap();
    }
}

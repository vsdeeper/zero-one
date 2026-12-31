//! agent 工具需要用到的本机路径；测试可留空以隔离真实用户目录。

use std::path::PathBuf;

use crate::db::paths::ResolvedPaths;

#[derive(Debug, Clone, Default)]
pub struct AgentPaths {
    pub app_data_root: Option<PathBuf>,
    pub user_data_root: Option<PathBuf>,
    pub default_workspace_root: Option<PathBuf>,
    pub home_dir: Option<PathBuf>,
    pub plans_dir: Option<PathBuf>,
}

impl AgentPaths {
    pub fn from_resolved(resolved: &ResolvedPaths) -> Self {
        Self {
            app_data_root: Some(resolved.app_dir.clone()),
            user_data_root: Some(resolved.user_dir.clone()),
            default_workspace_root: Some(resolved.default_workspace_dir.clone()),
            home_dir: resolved.user_dir.parent().map(|path| path.to_path_buf()),
            plans_dir: Some(resolved.plans_dir.clone()),
        }
    }

    pub fn isolated() -> Self {
        Self::default()
    }
}

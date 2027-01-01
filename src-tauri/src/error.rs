use serde::Serialize;
use thiserror::Error;
use ts_rs::TS;

/// 应用统一错误；命令返回时序列化为 `{ code, message }` 给前端
#[derive(Debug, Error)]
pub enum AppError {
    #[error("数据库错误: {0}")]
    Database(#[from] sqlx::Error),
    #[error("数据库迁移错误: {0}")]
    Migration(#[from] sqlx::migrate::MigrateError),
    #[error("HTTP 请求错误: {0}")]
    Http(#[from] reqwest::Error),
    #[error("配置错误: {0}")]
    Config(String),
    #[error("无效参数: {0}")]
    InvalidArgument(String),
    #[error("数据库当前不可用，请稍后重试")]
    DbUnavailable,
    #[error("同步错误: {0}")]
    Sync(String),
    #[error("凭据错误: {0}")]
    Secret(String),
}

/// 稳定的错误码，经 ts-rs 生成前端联合类型，前端可按码决定提示、重试或引导
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../src/lib/api/bindings/ErrorCode.ts")]
pub enum ErrorCode {
    Database,
    Migration,
    Http,
    Config,
    InvalidArgument,
    DbUnavailable,
    Sync,
    Secret,
}

impl AppError {
    pub fn code(&self) -> ErrorCode {
        match self {
            AppError::Database(_) => ErrorCode::Database,
            AppError::Migration(_) => ErrorCode::Migration,
            AppError::Http(_) => ErrorCode::Http,
            AppError::Config(_) => ErrorCode::Config,
            AppError::InvalidArgument(_) => ErrorCode::InvalidArgument,
            AppError::DbUnavailable => ErrorCode::DbUnavailable,
            AppError::Sync(_) => ErrorCode::Sync,
            AppError::Secret(_) => ErrorCode::Secret,
        }
    }

    /// 给界面看的说明。分类前缀只留给日志，避免 toast 里出现「无效参数」这类词。
    pub fn user_message(&self) -> String {
        match self {
            AppError::InvalidArgument(message)
            | AppError::Config(message)
            | AppError::Sync(message)
            | AppError::Secret(message) => message.clone(),
            other => other.to_string(),
        }
    }
}

/// 命令返回类型别名
pub type AppResult<T> = Result<T, AppError>;

/// Tauri 命令要求错误实现 Serialize，这里输出 `{ code, message }`，
/// 前端既能拿到可读文本，也能按 code 分支处理。
impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        #[derive(Serialize)]
        struct Payload {
            code: ErrorCode,
            message: String,
        }
        Payload {
            code: self.code(),
            message: self.user_message(),
        }
        .serialize(serializer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_code_and_message() {
        let value =
            serde_json::to_value(AppError::InvalidArgument("名称不能为空".to_string())).unwrap();
        assert_eq!(value["code"], "invalid_argument");
        assert_eq!(value["message"], "名称不能为空");
    }

    /// 每个变体都有稳定错误码，前端据此分支；新增变体漏映射会在编译期报错，这里锁住码值
    #[test]
    fn maps_every_variant_to_stable_code() {
        let cases = [
            (AppError::Config("x".into()), ErrorCode::Config, "config"),
            (AppError::Sync("x".into()), ErrorCode::Sync, "sync"),
            (AppError::Secret("x".into()), ErrorCode::Secret, "secret"),
            (
                AppError::Database(sqlx::Error::RowNotFound),
                ErrorCode::Database,
                "database",
            ),
            (
                AppError::Migration(sqlx::migrate::MigrateError::VersionMissing(9)),
                ErrorCode::Migration,
                "migration",
            ),
        ];
        for (error, code, text) in cases {
            assert_eq!(error.code(), code);
            let value = serde_json::to_value(&error).unwrap();
            assert_eq!(value["code"], text);
            assert!(!value["message"].as_str().unwrap().is_empty());
        }
    }

    #[test]
    fn serializes_multi_word_code_in_snake_case() {
        let value = serde_json::to_value(AppError::DbUnavailable).unwrap();
        assert_eq!(value["code"], "db_unavailable");
    }

    #[test]
    fn user_message_omits_kind_prefix() {
        assert_eq!(
            AppError::InvalidArgument("该目录已登记".into()).user_message(),
            "该目录已登记"
        );
        assert_eq!(
            AppError::Config("workspaces.json 解析失败".into()).user_message(),
            "workspaces.json 解析失败"
        );
        assert_eq!(
            AppError::Sync("云盘目录不存在".into()).user_message(),
            "云盘目录不存在"
        );
        assert_eq!(
            AppError::Secret("未配置 API 密钥".into()).user_message(),
            "未配置 API 密钥"
        );
        assert_eq!(
            AppError::DbUnavailable.user_message(),
            "数据库当前不可用，请稍后重试"
        );
    }
}

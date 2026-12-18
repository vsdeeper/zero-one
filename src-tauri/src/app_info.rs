//! 应用级常量：窗口标题、托盘提示与前端品牌区共用，随 cargo test 导出给前端。

/// 应用显示名称
pub const APP_NAME: &str = "Zero One";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codegen::{ts_string, write_generated_constants};

    #[test]
    fn export_app_constants() {
        let body = format!("\nexport const APP_NAME = {};\n", ts_string(APP_NAME));
        write_generated_constants("appConstants.ts", &body);
    }
}

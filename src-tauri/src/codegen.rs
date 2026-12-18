//! 测试期代码生成：把 Rust 常量与默认值写成前端 TS 文件，CI 校验无漂移。

use std::path::PathBuf;

const HEADER: &str = "// 由 cargo test 生成，禁止手改\n";

/// 写入 `src/constants/generated/<file_name>`；body 为文件头注释之后的内容
pub fn write_generated_constants(file_name: &str, body: &str) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../src/constants/generated");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(file_name), format!("{HEADER}{body}")).unwrap();
}

/// 把字符串常量序列化为 TS 字面量，转义交给 serde_json
pub fn ts_string(value: &str) -> String {
    serde_json::to_string(value).unwrap()
}

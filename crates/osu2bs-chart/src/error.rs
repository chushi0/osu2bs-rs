//! 转换核心的错误类型

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("解析 .osu 失败: {0}")]
    Parse(String),

    #[error("谱面无物件")]
    EmptyMap,

    #[error("未知参数 {name}；可用: {available}")]
    UnknownParam { name: String, available: String },

    #[error("参数 {name} 的值无法解析: {value}")]
    BadParamValue { name: String, value: String },
}

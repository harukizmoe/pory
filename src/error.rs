
use thiserror::Error;

#[derive(Error, Debug)]
pub enum PoryError {
    #[error("网络请求失败：{0}")]
    Network(String),

    #[error("翻译超时：整次调用超过 {0} 秒上限。可用 --timeout 调大上限")]
    TranslationTimeout(u64),

    #[error("查词超时：整次调用超过 {0} 秒上限。可用 --timeout 调大上限")]
    DictionaryTimeout(u64),

    #[error("解析后端响应失败：{0}")]
    Parse(String),

    #[error("翻译后端报错：{0}")]
    Backend(String),

    #[error("配置错误：{0}")]
    Config(String),

    #[error("输入错误：{0}")]
    Input(String),

    #[error("缓存错误：{0}")]
    Cache(String),
}

pub type Result<T> = std::result::Result<T, PoryError>;

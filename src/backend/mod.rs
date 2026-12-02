
use crate::config::{Config, TRADITIONAL_KNOWN};
use crate::error::{PoryError, Result};
use crate::lang::Lang;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

pub mod ai;
pub mod google;
pub mod msedge;
pub mod mymemory;
pub mod transmart;

pub fn build_traditional(name: &str, cfg: &Config) -> Result<Box<dyn Backend>> {
    match name {
        "msedge" => Ok(Box::new(msedge::MsEdge::new())),
        "transmart" => Ok(Box::new(transmart::Transmart::new())),
        "mymemory" => Ok(Box::new(mymemory::MyMemory::new(
            cfg.mymemory_email.clone(),
        ))),
        "google" => Ok(Box::new(google::Google::new(cfg.google_endpoint.clone()))),
        other => Err(PoryError::Config(format!(
            "未知的传统后端 `{other}`。可用：{}",
            TRADITIONAL_KNOWN.join(" / ")
        ))),
    }
}

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

pub fn http_client() -> Result<reqwest::Client> {
    static CLIENT: std::sync::LazyLock<std::result::Result<reqwest::Client, String>> =
        std::sync::LazyLock::new(|| {
            reqwest::Client::builder()
                .timeout(REQUEST_TIMEOUT)
                .build()
                .map_err(|e| e.to_string())
        });
    match &*CLIENT {
        Ok(client) => Ok(client.clone()),
        Err(error) => Err(PoryError::Network(error.clone())),
    }
}

pub fn net_err(e: reqwest::Error) -> PoryError {
    if e.is_timeout() {
        PoryError::Network(format!(
            "请求超时（超过 {} 秒），网络可能不通或被墙。若用 google 后端，国内通常需要代理",
            REQUEST_TIMEOUT.as_secs()
        ))
    } else {
        PoryError::Network(e.to_string())
    }
}

#[derive(Debug, Clone)]
pub struct Request {
    pub text: String,
    pub from: Lang,
    pub to: Lang,
    pub to_if_same: Option<Lang>,
}

pub(crate) fn looks_untranslated(translated: &str, source: &str) -> bool {
    translated.trim() == source.trim()
}

pub(crate) fn same_primary_language(a: &str, b: &str) -> bool {
    fn primary(code: &str) -> &str {
        code.split(['-', '_']).next().unwrap_or("")
    }
    let (pa, pb) = (primary(a), primary(b));
    !pa.is_empty() && pa.eq_ignore_ascii_case(pb)
}

pub(crate) fn explicit_same_language(from: &Lang, to_code: &str, text: &str) -> Option<String> {
    if from.is_auto() || !same_primary_language(from.code(), to_code) {
        return None;
    }
    eprintln!("⚠ 源语言与目标语言相同（{}），原样返回", from.code());
    Some(text.to_string())
}

pub(crate) fn same_language_hit(
    detected: Option<&str>,
    to: &str,
    translated: &str,
    source: &str,
) -> bool {
    detected.is_some_and(|d| same_primary_language(d, to)) || looks_untranslated(translated, source)
}

pub trait Backend: Send + Sync {
    fn name(&self) -> &str;

    fn cache_detail(&self) -> String {
        String::new()
    }

    fn max_chars(&self) -> usize;

    fn translate<'a>(
        &'a self,
        req: Request,
    ) -> Pin<Box<dyn Future<Output = Result<String>> + Send + 'a>>;
}

#[cfg(test)]
mod tests {
    use super::{looks_untranslated, same_primary_language};

    #[test]
    fn 主语言码比较忽略区域码与大小写() {
        assert!(same_primary_language("zh-CN", "zh-TW"));
        assert!(same_primary_language("zh", "zh-Hans"));
        assert!(same_primary_language("en", "en-GB"));
        assert!(same_primary_language("EN", "en"));
        assert!(!same_primary_language("en", "zh-CN"));
        assert!(!same_primary_language("ja", "zh"));
    }

    #[test]
    fn 空语言码不与任何语言相同() {
        assert!(!same_primary_language("", "zh-CN"));
        assert!(!same_primary_language("", ""));
        assert!(!same_primary_language("zh", ""));
    }

    #[test]
    fn 未翻译判定() {
        assert!(looks_untranslated("今天天气不错", "今天天气不错"));
        assert!(looks_untranslated("  今天天气不错\n", "今天天气不错"));
        assert!(!looks_untranslated("The weather is nice", "今天天气不错"));
        assert!(!looks_untranslated("今天天气不错啊", "今天天气不错"));
    }
}

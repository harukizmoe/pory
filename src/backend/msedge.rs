use crate::backend::{http_client, net_err, same_language_hit, Backend, Request, Translated};
use crate::error::{PoryError, Result};
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;

const ENDPOINT: &str = "https://edge.microsoft.com/translate/translatetext";

const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                          (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0";

pub struct MsEdge;

impl MsEdge {
    pub fn new() -> Self {
        Self
    }

    fn build_url(from: Option<&str>, to: &str) -> String {
        let mut url = format!("{ENDPOINT}?to={to}&isEnterpriseClient=false");
        if let Some(f) = from {
            url.push_str(&format!("&from={f}"));
        }
        url
    }
}

impl Default for MsEdge {
    fn default() -> Self {
        Self::new()
    }
}

impl Backend for MsEdge {
    fn name(&self) -> &str {
        "msedge"
    }

    fn max_chars(&self) -> usize {
        5000
    }

    fn translate<'a>(
        &'a self,
        req: Request,
    ) -> Pin<Box<dyn Future<Output = Result<Translated>> + Send + 'a>> {
        Box::pin(self.do_translate(req))
    }
}

impl MsEdge {
    async fn do_translate(&self, req: Request) -> Result<Translated> {
        let to = req.to.to_microsoft();
        let from = (!req.from.is_auto()).then(|| req.from.to_microsoft());

        let (text, detected) = self.fetch(&req.text, from.as_deref(), &to).await?;

        if req.from.is_auto() && same_language_hit(detected.as_deref(), &to, &text, &req.text) {
            if let Some(alt) = &req.to_if_same {
                let alt_code = alt.to_microsoft();
                let (swapped, _) = self.fetch(&req.text, None, &alt_code).await?;
                return Ok(Translated {
                    text: swapped,
                    detected,
                });
            }
            crate::style::eprintln_warn(&format!(
                "原文已经是目标语言（{}），原样返回",
                detected.as_deref().unwrap_or(to.as_str())
            ));
            return Ok(Translated {
                text: req.text.clone(),
                detected,
            });
        }

        Ok(Translated { text, detected })
    }

    async fn fetch(
        &self,
        text: &str,
        from: Option<&str>,
        to: &str,
    ) -> Result<(String, Option<String>)> {
        let url = Self::build_url(from, to);

        let body = serde_json::json!([text]);

        let resp = http_client()?
            .post(&url)
            .header("User-Agent", USER_AGENT)
            .header("Content-Type", "application/json")
            .json(&body)
            .send()
            .await
            .map_err(net_err)?;

        let status = resp.status();
        if !status.is_success() {
            return Err(PoryError::Backend(format!(
                "微软翻译端点返回 HTTP {status}。非官方接口，若持续失败请换用其他传统后端"
            )));
        }

        let raw = resp
            .text()
            .await
            .map_err(|e| PoryError::Parse(format!("读取微软翻译响应失败：{e}")))?;

        let trimmed = raw.trim_start();
        if trimmed.starts_with("<!DOCTYPE") || trimmed.starts_with("<html") {
            return Err(PoryError::Backend(
                "微软翻译端点返回了 HTML 页面（可能是风控拦截），请稍后重试".into(),
            ));
        }

        let json: Vec<Value> = serde_json::from_str(&raw)
            .map_err(|e| PoryError::Parse(format!("微软翻译响应不是合法 JSON：{e}")))?;

        let first = json
            .first()
            .ok_or_else(|| PoryError::Backend("微软翻译端点返回了空数组".into()))?;

        let text = first
            .get("translations")
            .and_then(|t| t.as_array())
            .and_then(|t| t.first())
            .and_then(|t| t.get("text"))
            .and_then(|t| t.as_str())
            .unwrap_or("");

        if text.is_empty() {
            return Err(PoryError::Backend("微软翻译端点返回了空译文".into()));
        }

        let detected = first
            .get("detectedLanguage")
            .and_then(|d| d.get("language"))
            .and_then(|l| l.as_str())
            .map(|s| s.to_string());

        Ok((text.to_string(), detected))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_形态含企业参数() {
        let url = MsEdge::build_url(Some("en"), "zh-Hans");
        assert_eq!(
            url,
            "https://edge.microsoft.com/translate/translatetext?to=zh-Hans&isEnterpriseClient=false&from=en"
        );
    }

    #[test]
    fn auto_时省略_from() {
        let url = MsEdge::build_url(None, "zh-Hans");
        assert_eq!(
            url,
            "https://edge.microsoft.com/translate/translatetext?to=zh-Hans&isEnterpriseClient=false"
        );
        assert!(!url.contains("from="));
    }

    #[test]
    fn 响应解析取_translations_首项() {
        let raw = r#"[{"detectedLanguage":{"language":"en","score":1.0},"translations":[{"text":"你好，世界！这是个测试。","to":"zh-Hans","sentLen":{"srcSentLen":[14,15],"transSentLen":[6,6]}}]}]"#;
        let json: Vec<Value> = serde_json::from_str(raw).unwrap();
        let text = json
            .first()
            .and_then(|item| item.get("translations"))
            .and_then(|t| t.as_array())
            .and_then(|t| t.first())
            .and_then(|t| t.get("text"))
            .and_then(|t| t.as_str())
            .unwrap_or("");
        assert_eq!(text, "你好，世界！这是个测试。");
    }

    #[test]
    fn 后端名是_msedge() {
        assert_eq!(MsEdge::new().name(), "msedge");
    }
}

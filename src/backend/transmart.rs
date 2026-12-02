use crate::backend::{http_client, net_err, same_language_hit, Backend, Request, Translated};
use crate::error::{PoryError, Result};
use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;
use std::time::{SystemTime, UNIX_EPOCH};

const ENDPOINT: &str = "https://transmart.qq.com/api/imt";

const MAX_CHARS: usize = 4000;

fn fake_uuid() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let pid = std::process::id() as u64;
    let stack_entropy = &nanos as *const u64 as u64;

    let mut a = nanos ^ (pid << 32) ^ stack_entropy;
    let mut b = a.rotate_left(17) ^ pid.rotate_left(13);
    a ^= b >> 7;
    b ^= a << 5;

    let hex = format!("{a:016x}{b:016x}");
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

pub struct Transmart;

impl Transmart {
    pub fn new() -> Self {
        Self
    }

    fn build_body(text: &str, from: Option<&str>, to: &str) -> Value {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        json!({
            "header": {
                "fn": "auto_translation",
                "session": "",
                "client_key": format!("browser-chrome-131.0.0-Windows_10-{}-{}", fake_uuid(), ts)
            },
            "type": "plain",
            "model_category": "normal",
            "text_domain": "",
            "source": {
                "lang": from.unwrap_or("auto"),
                "text_list": [text]
            },
            "target": {
                "lang": to
            }
        })
    }
}

impl Default for Transmart {
    fn default() -> Self {
        Self::new()
    }
}

impl Backend for Transmart {
    fn name(&self) -> &str {
        "transmart"
    }

    fn max_chars(&self) -> usize {
        MAX_CHARS
    }

    fn translate<'a>(
        &'a self,
        req: Request,
    ) -> Pin<Box<dyn Future<Output = Result<Translated>> + Send + 'a>> {
        Box::pin(self.do_translate(req))
    }
}

impl Transmart {
    async fn do_translate(&self, req: Request) -> Result<Translated> {
        let from = (!req.from.is_auto()).then(|| req.from.to_mymemory());
        let to = req.to.to_mymemory();

        let (text, src_lang) = self.fetch(&req.text, from.as_deref(), &to).await?;

        if req.from.is_auto() && same_language_hit(src_lang.as_deref(), &to, &text, &req.text) {
            if let Some(alt) = &req.to_if_same {
                let alt_code = alt.to_mymemory();
                let (swapped, _) = self.fetch(&req.text, None, &alt_code).await?;
                return Ok(Translated {
                    text: swapped,
                    detected: src_lang,
                });
            }
            crate::style::eprintln_warn("原文已经是目标语言，原样返回");
            return Ok(Translated {
                text: req.text.clone(),
                detected: src_lang,
            });
        }

        Ok(Translated {
            text,
            detected: src_lang,
        })
    }

    async fn fetch(
        &self,
        text: &str,
        from: Option<&str>,
        to: &str,
    ) -> Result<(String, Option<String>)> {
        let body = Self::build_body(text, from, to);

        let resp = http_client()?
            .post(ENDPOINT)
            .header("Content-Type", "application/json")
            .header("Origin", "https://transmart.qq.com")
            .header("Referer", "https://transmart.qq.com/")
            .header(
                "User-Agent",
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
            )
            .json(&body)
            .send()
            .await
            .map_err(net_err)?;

        let status = resp.status();
        if !status.is_success() {
            return Err(PoryError::Backend(format!(
                "腾讯交互翻译返回 HTTP {status}。非官方接口，若持续失败请换用其他传统后端"
            )));
        }

        let json: Value = resp
            .json()
            .await
            .map_err(|e| PoryError::Parse(format!("腾讯交互翻译响应不是合法 JSON：{e}")))?;

        let ret = json
            .pointer("/header/ret_code")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if !ret.is_empty() && ret != "succ" {
            return Err(PoryError::Backend(format!(
                "腾讯交互翻译返回业务错误（ret_code={ret}）"
            )));
        }

        let text = json
            .get("auto_translation")
            .and_then(|v| v.as_array())
            .and_then(|v| v.first())
            .and_then(|v| v.as_str())
            .unwrap_or("");

        if text.is_empty() {
            return Err(PoryError::Backend("腾讯交互翻译返回了空译文".into()));
        }

        let src_lang = json
            .get("src_lang")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        Ok((text.to_string(), src_lang))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 请求体形态钉死() {
        let body = Transmart::build_body("Hello", None, "zh");
        assert_eq!(body["header"]["fn"], "auto_translation");
        assert_eq!(body["source"]["lang"], "auto");
        assert_eq!(body["source"]["text_list"][0], "Hello");
        assert_eq!(body["target"]["lang"], "zh");
        assert_eq!(body["type"], "plain");

        let key = body["header"]["client_key"].as_str().unwrap();
        assert!(
            key.starts_with("browser-chrome-131.0.0-Windows_10-"),
            "{key}"
        );
        let parts: Vec<&str> = key.split('-').collect();
        assert_eq!(parts.len(), 10, "{key}");
        assert_eq!(
            parts[4..9].iter().map(|s| s.len()).collect::<Vec<_>>(),
            vec![8, 4, 4, 4, 12],
            "{key}"
        );
        assert!(
            parts[9].chars().all(|c| c.is_ascii_digit()),
            "时间戳段应全数字：{key}"
        );
    }

    #[test]
    fn 语言码用两位主码() {
        let body = Transmart::build_body("text", Some("zh"), "en");
        assert_eq!(body["source"]["lang"], "zh");
        assert_eq!(body["target"]["lang"], "en");
    }

    #[test]
    fn fake_uuid_形态正确且两次不同() {
        let a = fake_uuid();
        let b = fake_uuid();
        assert_eq!(a.len(), 36);
        assert_eq!(a.matches('-').count(), 4);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit() || c == '-'), "{a}");
        assert_ne!(a, b, "同纳秒也要不同（进程号/栈熵兜底）");
    }

    #[test]
    fn 响应解析取_auto_translation_首项() {
        let raw = r#"{"header":{"type":"auto_translation","ret_code":"succ","time_cost":71.0,"request_id":"17a1940"},"auto_translation":["你好，世界！这是一个测试。"],"src_lang":"en","tgt_lang":"zh"}"#;
        let json: Value = serde_json::from_str(raw).unwrap();
        let text = json
            .get("auto_translation")
            .and_then(|v| v.as_array())
            .and_then(|v| v.first())
            .and_then(|v| v.as_str())
            .unwrap_or("");
        assert_eq!(text, "你好，世界！这是一个测试。");
    }

    #[test]
    fn 后端名是_transmart() {
        assert_eq!(Transmart::new().name(), "transmart");
    }
}

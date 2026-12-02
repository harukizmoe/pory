use crate::backend::{http_client, net_err, same_language_hit, Backend, Request, Translated};
use crate::error::{PoryError, Result};
use std::future::Future;
use std::pin::Pin;

const ENDPOINT: &str = "https://translate.googleapis.com/translate_a/single";

pub struct Google {
    endpoint: String,
}

impl Google {
    pub fn new(endpoint: Option<String>) -> Self {
        Self {
            endpoint: endpoint.unwrap_or_else(|| ENDPOINT.to_string()),
        }
    }
}

impl Backend for Google {
    fn name(&self) -> &str {
        "google"
    }

    fn max_chars(&self) -> usize {
        4000
    }

    fn translate<'a>(
        &'a self,
        req: Request,
    ) -> Pin<Box<dyn Future<Output = Result<Translated>> + Send + 'a>> {
        Box::pin(self.do_translate(req))
    }
}

impl Google {
    async fn do_translate(&self, req: Request) -> Result<Translated> {
        let sl = if req.from.is_auto() {
            "auto".to_string()
        } else {
            req.from.code().to_string()
        };

        let tl = req.to.code().to_string();

        let (text, detected) = self.fetch(&req.text, &sl, &tl).await?;

        let same = same_language_hit(detected.as_deref(), &tl, &text, &req.text);
        if req.from.is_auto() && same {
            if let Some(alt) = &req.to_if_same {
                let (swapped, _) = self.fetch(&req.text, "auto", alt.code()).await?;
                return Ok(Translated {
                    text: swapped,
                    detected,
                });
            }
            crate::style::eprintln_warn("原文已经是目标语言，原样返回");
            return Ok(Translated {
                text: req.text.clone(),
                detected,
            });
        }

        Ok(Translated { text, detected })
    }

    async fn fetch(&self, text: &str, sl: &str, tl: &str) -> Result<(String, Option<String>)> {
        let url = format!(
            "{}?client=gtx&dt=t&sl={}&tl={}&q={}",
            self.endpoint,
            urlencoding::encode(sl),
            urlencoding::encode(tl),
            urlencoding::encode(text),
        );

        let resp = http_client()?.get(&url).send().await.map_err(net_err)?;

        if !resp.status().is_success() {
            return Err(PoryError::Backend(format!(
                "Google 返回 HTTP {}。若为 403，多半是被风控或需要代理。",
                resp.status()
            )));
        }

        let raw = resp
            .text()
            .await
            .map_err(|e| PoryError::Parse(format!("读取 Google 响应失败：{e}")))?;

        let trimmed = raw.trim_start();
        if trimmed.starts_with("<!DOCTYPE") || trimmed.starts_with("<html") {
            return Err(PoryError::Backend(
                "Google 返回了 HTML 页面（多半是验证码或风控拦截），请稍后重试或改用其他后端"
                    .into(),
            ));
        }

        let json: serde_json::Value = serde_json::from_str(&raw)
            .map_err(|e| PoryError::Parse(format!("Google 响应不是合法 JSON：{e}")))?;

        let segments = json[0]
            .as_array()
            .ok_or_else(|| PoryError::Parse("Google 响应结构异常：第一项不是数组".into()))?;

        let mut out = String::new();
        for seg in segments {
            if let Some(piece) = seg
                .as_array()
                .and_then(|a| a.first())
                .and_then(|v| v.as_str())
            {
                out.push_str(piece);
            }
        }

        if out.is_empty() {
            return Err(PoryError::Backend("Google 返回了空译文".into()));
        }

        let detected = json.get(2).and_then(|v| v.as_str()).map(|s| s.to_string());

        Ok((out, detected))
    }
}

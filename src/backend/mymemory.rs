use crate::backend::{http_client, net_err, same_primary_language, Backend, Request, Translated};
use crate::error::{PoryError, Result};
use std::future::Future;
use std::pin::Pin;

const ENDPOINT: &str = "https://api.mymemory.translated.net/get";

pub struct MyMemory {
    email: Option<String>,
}

struct Reply {
    text: Option<String>,
    detected: Option<String>,
}

impl MyMemory {
    pub fn new(email: Option<String>) -> Self {
        Self { email }
    }
}

impl Backend for MyMemory {
    fn name(&self) -> &str {
        "mymemory"
    }

    fn max_chars(&self) -> usize {
        400
    }

    fn translate<'a>(
        &'a self,
        req: Request,
    ) -> Pin<Box<dyn Future<Output = Result<Translated>> + Send + 'a>> {
        Box::pin(self.do_translate(req))
    }
}

impl MyMemory {
    async fn request(&self, text: &str, from: &str, to: &str) -> Result<Reply> {
        let mut url = format!(
            "{ENDPOINT}?q={}&langpair={}|{}",
            urlencoding::encode(text),
            urlencoding::encode(from),
            urlencoding::encode(to),
        );

        if let Some(email) = &self.email {
            url.push_str(&format!("&de={}", urlencoding::encode(email)));
        }

        let resp = http_client()?.get(&url).send().await.map_err(net_err)?;

        if !resp.status().is_success() {
            return Err(PoryError::Backend(format!(
                "MyMemory 返回 HTTP {}",
                resp.status()
            )));
        }

        let body: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| PoryError::Parse(format!("MyMemory 响应不是合法 JSON：{e}")))?;

        let status = body["responseStatus"].as_i64().unwrap_or(0);
        if status != 200 {
            let msg = body["responseDetails"]
                .as_str()
                .unwrap_or("未知错误")
                .to_string();
            return Err(PoryError::Backend(format!(
                "MyMemory 拒绝了请求（status={status}）：{msg}"
            )));
        }

        Ok(Reply {
            text: body["responseData"]["translatedText"]
                .as_str()
                .map(|s| s.to_string()),
            detected: body["responseData"]["detectedLanguage"]
                .as_str()
                .map(|s| s.to_string()),
        })
    }

    async fn do_translate(&self, req: Request) -> Result<Translated> {
        let to = req.to.to_mymemory();

        if !req.from.is_auto() {
            if same_primary_language(req.from.code(), req.to.code()) {
                crate::style::eprintln_warn(&format!(
                    "MyMemory 只认两位主语言码，区分不了 {} 与 {}，原样返回",
                    req.from.code(),
                    req.to.code()
                ));
                return Ok(Translated::plain(req.text.clone()));
            }

            let Reply { text, .. } = self
                .request(&req.text, &req.from.to_mymemory(), &to)
                .await?;
            return Ok(Translated::plain(required_text(text)?));
        }

        let Reply { text, detected } = self.request(&req.text, "Autodetect", &to).await?;

        if text.is_none() {
            let Some(source) = detected.as_deref() else {
                return Err(PoryError::Parse(
                    "MyMemory 既没返回译文，也没返回检测语种".into(),
                ));
            };
            if same_primary_language(source, &to) {
                if let Some(alt) = &req.to_if_same {
                    let Reply { text: swapped, .. } = self
                        .request(&req.text, "Autodetect", &alt.to_mymemory())
                        .await?;
                    return Ok(Translated {
                        text: swapped.unwrap_or_else(|| req.text.clone()),
                        detected,
                    });
                }

                crate::style::eprintln_warn(&format!("原文已经是目标语言（{source}），原样返回"));
                return Ok(Translated {
                    text: req.text.clone(),
                    detected,
                });
            }

            crate::style::eprintln_warn(&format!(
                "MyMemory 未给出译文（检测为 {source}），原样返回原文"
            ));
            return Ok(Translated {
                text: req.text.clone(),
                detected,
            });
        }

        let translated = required_text(text)?;

        if translated == req.text {
            if let Some(source) = detected.as_deref().filter(|d| !d.is_empty()) {
                if !same_primary_language(source, &to) {
                    let Reply { text, .. } = self.request(&req.text, source, &to).await?;
                    return Ok(Translated {
                        text: required_text(text)?,
                        detected,
                    });
                }
            }
        }

        Ok(Translated {
            text: translated,
            detected,
        })
    }
}

fn required_text(text: Option<String>) -> Result<String> {
    text.ok_or_else(|| PoryError::Parse("MyMemory 没返回译文（响应里没有 translatedText）".into()))
}

#[cfg(test)]
mod tests {

    #[test]
    fn 主语言码比较在共用模块里可用() {
        use crate::backend::same_primary_language;
        assert!(same_primary_language("zh-CN", "zh-Hans"));
        assert!(same_primary_language("en", "en-GB"));
        assert!(!same_primary_language("zh", "en"));
        assert!(!same_primary_language("", "zh-CN"));
    }
}

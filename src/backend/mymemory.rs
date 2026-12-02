
use crate::backend::{http_client, net_err, same_primary_language, Backend, Request};
use crate::error::{PoryError, Result};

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
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<String>> + Send + 'a>> {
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

    async fn do_translate(&self, req: Request) -> Result<String> {
        let to = req.to.to_mymemory();

        if !req.from.is_auto() {
            if same_primary_language(req.from.code(), req.to.code()) {
                if req.from.code() == req.to.code() {
                    eprintln!("⚠ 源语言与目标语言相同（{}），原样返回", req.from.code());
                } else {
                    eprintln!(
                        "⚠ MyMemory 只认两位主语言码，区分不了 {} 与 {}，原样返回",
                        req.from.code(),
                        req.to.code()
                    );
                }
                return Ok(req.text.clone());
            }

            let Reply { text, .. } = self
                .request(&req.text, &req.from.to_mymemory(), &to)
                .await?;
            return required_text(text);
        }

        let Reply { text, detected } = self.request(&req.text, "Autodetect", &to).await?;

        if text.is_none() {
            if let Some(detected) = &detected {
                if same_primary_language(detected, &to) {
                    if let Some(alt) = &req.to_if_same {
                        let Reply { text: swapped, .. } = self
                            .request(&req.text, "Autodetect", &alt.to_mymemory())
                            .await?;
                        return Ok(swapped.unwrap_or_else(|| req.text.clone()));
                    }

                    eprintln!("⚠ 原文已经是目标语言（{detected}），原样返回");
                    return Ok(req.text.clone());
                }

                eprintln!("⚠ MyMemory 未给出译文（检测为 {detected}），原样返回原文");
                return Ok(req.text.clone());
            }
            return Err(PoryError::Parse(
                "MyMemory 既没返回译文，也没返回检测语种".into(),
            ));
        }

        let translated = required_text(text)?;

        if translated == req.text {
            if let Some(detected) = detected.as_deref().filter(|d| !d.is_empty()) {
                if !same_primary_language(detected, &to) {
                    let Reply { text, .. } = self.request(&req.text, detected, &to).await?;
                    return required_text(text);
                }
            }
        }

        Ok(translated)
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

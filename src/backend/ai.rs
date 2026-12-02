use crate::backend::{http_client, net_err, Backend, Request, Translated};
use crate::config::{is_valid_provider_name, Config};
use crate::error::{PoryError, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;

pub struct Ai {
    name: String,
    base_url: String,
    api_key: String,
    model: String,
    thinking: bool,
}

impl Ai {
    pub fn new(
        name: String,
        base_url: String,
        api_key: String,
        model: String,
        thinking: bool,
    ) -> Self {
        Self {
            name,
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key,
            model,
            thinking,
        }
    }

    fn build_prompt(req: &Request) -> String {
        const REQUIREMENTS: &str = "\n要求：\n\
                 1. 只输出译文本身，不要任何解释、不要加引号、不要写「翻译如下」之类的话\n\
                 2. 严格保留原文的换行、缩进、Markdown 标记、代码块和占位符\n\
                 3. 代码、变量名、专有名词保持原样不翻译\n\
                 4. 保持原文的语气和风格";

        let to = req.to.to_name();

        let head = if req.from.is_auto() {
            if let Some(alt) = &req.to_if_same {
                let alt = alt.to_name();
                format!(
                    "你是一个翻译引擎。设 A = {to}，B = {alt}。\n\
                     把 <text> 标签里的内容翻译成 A；但如果内容已经是 A，则翻译成 B。\n\
                     译文本身不要带 <text> 标签。"
                )
            } else {
                format!(
                    "你是一个翻译引擎。请把 <text> 标签里的内容翻译成{to}。\
                     译文本身不要带 <text> 标签。"
                )
            }
        } else {
            let from = req.from.to_name();
            format!(
                "你是一个翻译引擎。请把 <text> 标签里的{from}内容翻译成{to}。\
                 译文本身不要带 <text> 标签。"
            )
        };

        format!("{head}{REQUIREMENTS}")
    }
}
#[derive(Default)]
pub(crate) struct AiCandidates {
    pub(crate) models: Vec<Ai>,
    pub(crate) no_key: Vec<String>,
    pub(crate) skipped: Vec<(String, String)>,
}

pub(crate) fn configured(cfg: &Config) -> AiCandidates {
    let mut candidates = AiCandidates::default();
    let mut seen = HashSet::new();

    for name in &cfg.ai.order {
        if !seen.insert(name) {
            continue;
        }
        if !is_valid_provider_name(name) {
            candidates.skipped.push((
                name.clone(),
                "名字不合法（只允许小写字母 / 数字 / 连字符）".into(),
            ));
            continue;
        }
        let Some(provider) = cfg.ai.providers.get(name) else {
            candidates.skipped.push((
                name.clone(),
                "order 里列了名字，但 [ai] 下没有对应的配置表".into(),
            ));
            continue;
        };
        if provider.api_key.trim().is_empty() {
            candidates.no_key.push(name.clone());
            continue;
        }
        if provider.models.is_empty() {
            candidates
                .skipped
                .push((name.clone(), "没有列出任何模型（models 为空）".into()));
            continue;
        }

        for model in &provider.models {
            candidates.models.push(Ai::new(
                format!("{name}:{model}"),
                provider.base_url.clone(),
                provider.api_key.clone(),
                model.clone(),
                provider.thinking,
            ));
        }
    }

    candidates
}

fn looks_like_prompt_echo(text: &str) -> bool {
    const MARKERS: &[&str] = &[
        "只输出译文本身",
        "严格保留原文的换行",
        "专有名词保持原样",
        "保持原文的语气和风格",
        "不要写「翻译如下」",
        "only output the translated text",
        "strictly maintain the original text",
        "strictly preserve the original text",
        "proper nouns should remain",
        "preserve the original text",
    ];
    let lower = text.to_lowercase();
    let hits = MARKERS
        .iter()
        .filter(|m| lower.contains(&m.to_lowercase()))
        .count();
    hits >= 2
}

#[derive(Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    messages: Vec<Message<'a>>,
    temperature: f32,
    enable_thinking: bool,
}

#[derive(Serialize)]
struct Message<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Deserialize)]
struct ChatResponse {
    choices: Vec<Choice>,
}

#[derive(Deserialize)]
struct Choice {
    message: ChoiceMessage,
}

#[derive(Deserialize)]
struct ChoiceMessage {
    content: String,
}

impl Backend for Ai {
    fn name(&self) -> &str {
        &self.name
    }

    fn cache_detail(&self) -> String {
        if self.thinking {
            format!("{}/think", self.model)
        } else {
            format!("{}/no-think", self.model)
        }
    }

    fn max_chars(&self) -> usize {
        8000
    }

    fn translate<'a>(
        &'a self,
        req: Request,
    ) -> Pin<Box<dyn Future<Output = Result<Translated>> + Send + 'a>> {
        Box::pin(async move { self.do_translate(req).await.map(Translated::plain) })
    }
}

impl Ai {
    pub(crate) async fn complete(&self, system: &str, user: &str) -> Result<String> {
        let url = format!("{}/chat/completions", self.base_url);
        let body = ChatRequest {
            model: &self.model,
            messages: vec![
                Message {
                    role: "system",
                    content: system,
                },
                Message {
                    role: "user",
                    content: user,
                },
            ],
            temperature: 0.3,
            enable_thinking: self.thinking,
        };

        let client = http_client()?;
        let resp = client
            .post(&url)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&body)
            .send()
            .await
            .map_err(net_err)?;

        let status = resp.status();
        if !status.is_success() {
            let detail = resp.text().await.unwrap_or_default();
            return Err(PoryError::Backend(format!(
                "AI 后端返回 HTTP {status}：{}",
                detail.chars().take(300).collect::<String>()
            )));
        }

        let parsed: ChatResponse = resp
            .json()
            .await
            .map_err(|e| PoryError::Parse(format!("AI 响应结构异常：{e}")))?;

        parsed
            .choices
            .into_iter()
            .next()
            .map(|choice| choice.message.content.trim().to_string())
            .filter(|content| !content.is_empty())
            .ok_or_else(|| PoryError::Backend("AI 后端返回了空回复".into()))
    }

    async fn do_translate(&self, req: Request) -> Result<String> {
        let prompt = Self::build_prompt(&req);
        let user_content = format!("<text>{}</text>", req.text);
        let content = self.complete(&prompt, &user_content).await?;

        if looks_like_prompt_echo(&content) {
            return Err(PoryError::Backend(format!(
                "{} 复述了翻译指令而不是翻译正文（已判为失败）。该模型的指令跟随不稳定，\
                 可考虑换一个模型，或在配置里关掉互翻（secondary = \"\"）",
                self.name
            )));
        }

        Ok(content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::Lang;
    #[test]
    fn thinking_flag_is_explicit_in_request() {
        let provider = crate::config::ProviderConfig::default();
        let request = ChatRequest {
            model: "test",
            messages: Vec::new(),
            temperature: 0.3,
            enable_thinking: provider.thinking,
        };
        let value = serde_json::to_value(request).unwrap();
        assert_eq!(value["enable_thinking"], serde_json::Value::Bool(false));

        let enabled = ChatRequest {
            model: "test",
            messages: Vec::new(),
            temperature: 0.3,
            enable_thinking: true,
        };
        let value = serde_json::to_value(enabled).unwrap();
        assert_eq!(value["enable_thinking"], serde_json::Value::Bool(true));
    }

    fn req(from: &str, to: &str, alt: Option<&str>) -> Request {
        Request {
            text: "hello".to_string(),
            from: Lang::parse(from).unwrap(),
            to: Lang::parse(to).unwrap(),
            to_if_same: alt.map(|l| Lang::parse(l).unwrap()),
        }
    }

    #[test]
    fn 互翻时_prompt_写明两个方向() {
        let p = Ai::build_prompt(&req("auto", "zh-CN", Some("en")));
        assert!(p.contains("设 A = 简体中文，B = 英语"), "{p}");
        assert!(p.contains("翻译成 A"), "{p}");
        assert!(p.contains("如果内容已经是 A，则翻译成 B"), "{p}");
    }

    #[test]
    fn 互翻指令不把语言名塞进条件句() {
        let p = Ai::build_prompt(&req("auto", "zh-CN", Some("en")));
        assert!(
            !p.contains("翻译成简体中文；"),
            "退回旧写法会让英文输入失效：{p}"
        );
        let def = p.find("设 A =").expect("缺 A/B 定义");
        let rule = p.find("翻译成 A").expect("缺规则");
        assert!(def < rule, "定义要在规则之前：{p}");
    }

    #[test]
    fn prompt_要求正文包在_text_标签里() {
        for (from, alt) in [("auto", Some("en")), ("auto", None), ("zh-CN", None)] {
            let p = Ai::build_prompt(&req(from, "en", alt));
            assert!(p.contains("<text>"), "{p}");
            assert!(p.contains("不要带 <text> 标签"), "{p}");
        }
    }

    #[test]
    fn 非互翻的_auto_不提备用语言() {
        let p = Ai::build_prompt(&req("auto", "en", None));
        assert!(!p.contains("设 A ="), "{p}");
        assert!(p.contains("翻译成英语"), "{p}");
    }

    #[test]
    fn 显式源语言的_prompt_带源语种() {
        let p = Ai::build_prompt(&req("zh-CN", "en", None));
        assert!(
            p.contains("把 <text> 标签里的简体中文内容翻译成英语"),
            "{p}"
        );
    }

    #[test]
    fn 复述指令的译文会被判失败() {
        let echo_en = "Requirement:\n\
            1. Only output the translated text itself; no explanations, no quotes, and no phrases like \"Translation as follows\".\n\
            2. Strictly maintain the original text's line breaks, indentation, Markdown formatting, code blocks, and placeholders.";
        assert!(looks_like_prompt_echo(echo_en));

        assert!(looks_like_prompt_echo(
            "要求：1. 只输出译文本身，不要任何解释 2. 严格保留原文的换行、缩进"
        ));

        assert!(!looks_like_prompt_echo(
            "一款终端翻译器：开箱即用，也可以接上你自己选的 AI。"
        ));
        assert!(!looks_like_prompt_echo("The terminal is quiet."));

        assert!(!looks_like_prompt_echo("这份提示词要求：只输出译文本身。"));
    }

    #[test]
    fn 思考开关进缓存键() {
        let mk = |thinking: bool| {
            Ai::new(
                "sf:Qwen3-8B".into(),
                "https://x/v4".into(),
                "k".into(),
                "Qwen3-8B".into(),
                thinking,
            )
        };
        assert_eq!(mk(false).cache_detail(), "Qwen3-8B/no-think");
        assert_eq!(mk(true).cache_detail(), "Qwen3-8B/think");
        assert_ne!(mk(false).cache_detail(), mk(true).cache_detail());
    }
}

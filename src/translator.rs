use crate::backend::{Backend, Request};
use crate::cache::Cache;
use crate::error::{PoryError, Result};
use crate::lang::Lang;
use std::time::Duration;

pub const DEFAULT_TRANSLATION_TIMEOUT: Duration = Duration::from_secs(300);

pub struct TranslateJob {
    pub text: String,
    pub from: Lang,
    pub to: Lang,
    pub to_if_same: Option<Lang>,
}

#[derive(Default)]
pub struct Stats {
    pub hits: usize,
    pub misses: usize,
    pub detected: Option<String>,
    pub backends: Vec<String>,
    pub warnings: Vec<String>,
    pub duration: std::time::Duration,
}

pub struct Report {
    pub outcome: Result<String>,
    pub stats: Stats,
}

pub struct Translator {
    backends: Vec<Box<dyn Backend>>,
    cache: Option<Cache>,
    refresh: bool,
    timeout: Duration,
}

impl Translator {
    pub fn new(backends: Vec<Box<dyn Backend>>) -> Self {
        Self {
            backends,
            cache: None,
            refresh: false,
            timeout: DEFAULT_TRANSLATION_TIMEOUT,
        }
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn with_cache(mut self, cache: Cache) -> Self {
        self.cache = Some(cache);
        self
    }

    pub fn with_refresh(mut self, refresh: bool) -> Self {
        self.refresh = refresh;
        self
    }

    pub async fn run(&mut self, job: &TranslateJob) -> Report {
        let text = trim_outer_blank_lines(job.text.trim_end());
        if text.is_empty() {
            return Report {
                outcome: Err(PoryError::Input("待翻译文本为空".into())),
                stats: Stats::default(),
            };
        }

        if !job.from.is_auto() && job.from.code() == job.to.code() {
            let mut stats = Stats::default();
            stats.warnings.push(format!(
                "源语言与目标语言相同（{}），原样返回",
                job.from.code()
            ));
            return Report {
                outcome: Ok(text.to_string()),
                stats,
            };
        }

        let start = std::time::Instant::now();
        let deadline = tokio::time::Instant::now() + self.timeout;
        let mut stats = Stats::default();

        let max_chars = self.backends.first().map(|b| b.max_chars()).unwrap_or(400);

        let split = split_text(text, max_chars);
        let mut unavailable = vec![false; self.backends.len()];
        let mut output = String::new();
        let mut timed_out = false;

        for piece in &split.pieces {
            let translated = tokio::time::timeout_at(
                deadline,
                self.translate_one(
                    &piece.text,
                    &job.from,
                    &job.to,
                    &job.to_if_same,
                    &mut stats,
                    &mut unavailable,
                ),
            )
            .await;
            let out = match translated {
                Ok(Ok(result)) => result,
                Ok(Err(error)) => {
                    stats.duration = start.elapsed();
                    return Report {
                        outcome: Err(error),
                        stats,
                    };
                }
                Err(_) => {
                    timed_out = true;
                    break;
                }
            };

            let translated = out.trim();
            output.push_str(&piece.before);
            if needs_separator(&output, translated) {
                output.push(' ');
            }
            output.push_str(translated);
        }
        output.push_str(&split.tail);

        if let Some(c) = self.cache.as_ref() {
            if let Err(e) = c.save() {
                stats
                    .warnings
                    .push(format!("缓存保存失败（不影响本次结果）：{e}"));
            }
        }

        stats.duration = start.elapsed();

        Report {
            outcome: if timed_out {
                Err(PoryError::TranslationTimeout(self.timeout.as_secs()))
            } else {
                Ok(output)
            },
            stats,
        }
    }

    async fn translate_one(
        &mut self,
        chunk: &str,
        from: &Lang,
        to: &Lang,
        to_if_same: &Option<Lang>,
        stats: &mut Stats,
        unavailable: &mut [bool],
    ) -> Result<String> {
        let alt = to_if_same.as_ref().map(|l| l.code()).unwrap_or("");
        let mut last_err: Option<PoryError> = None;

        for idx in 0..self.backends.len() {
            if unavailable[idx] {
                continue;
            }

            let (name, detail, max_chars) = {
                let backend = &self.backends[idx];
                (
                    backend.name().to_string(),
                    backend.cache_detail(),
                    backend.max_chars(),
                )
            };
            if !stats.backends.contains(&name) {
                stats.backends.push(name.clone());
            }

            let hits_before = stats.hits;
            let misses_before = stats.misses;
            let detected_before = stats.detected.clone();

            let split = if char_len(chunk) > max_chars {
                split_text(chunk, max_chars)
            } else {
                Split {
                    pieces: vec![Piece {
                        before: String::new(),
                        text: chunk.to_string(),
                    }],
                    tail: String::new(),
                }
            };

            let mut chunk_output = String::new();
            let mut failure: Option<PoryError> = None;

            for piece in &split.pieces {
                let key = crate::cache::cache_key(
                    &name,
                    &detail,
                    from.code(),
                    to.code(),
                    alt,
                    &piece.text,
                );

                if !self.refresh {
                    if let Some(hit) = self.cache.as_ref().and_then(|c| c.get(&key)) {
                        stats.hits += 1;
                        chunk_output.push_str(&piece.before);
                        chunk_output.push_str(&hit);
                        continue;
                    }
                }

                let req = Request {
                    text: piece.text.clone(),
                    from: from.clone(),
                    to: to.clone(),
                    to_if_same: to_if_same.clone(),
                };

                match self.backends[idx].translate(req).await {
                    Ok(translated) => {
                        stats.misses += 1;
                        if stats.detected.is_none() {
                            stats.detected = translated.detected.clone();
                        }
                        let text = translated.text;
                        if let Some(c) = self.cache.as_mut() {
                            c.insert(key, text.clone());
                        }
                        chunk_output.push_str(&piece.before);
                        chunk_output.push_str(&text);
                    }
                    Err(e) => {
                        failure = Some(e);
                        break;
                    }
                }
            }

            if let Some(e) = failure {
                stats.hits = hits_before;
                stats.misses = misses_before;
                stats.detected = detected_before;
                if matches!(e, PoryError::Network(_)) {
                    unavailable[idx] = true;
                }
                let next = self
                    .backends
                    .iter()
                    .enumerate()
                    .skip(idx + 1)
                    .find(|(index, _)| !unavailable[*index])
                    .map(|(_, backend)| backend.name().to_string());
                if let Some(next) = next {
                    stats
                        .warnings
                        .push(format!("{} 失败，回退到 {}：{e}", name, next));
                }
                last_err = Some(e);
                continue;
            }

            chunk_output.push_str(&split.tail);
            return Ok(chunk_output);
        }

        Err(last_err.unwrap_or_else(|| PoryError::Backend("没有可用的翻译后端".into())))
    }
}

fn trim_outer_blank_lines(text: &str) -> &str {
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if line.trim().is_empty() {
            offset += line.len();
        } else {
            break;
        }
    }
    &text[offset..]
}

fn needs_separator(output: &str, next: &str) -> bool {
    if output.is_empty() || next.is_empty() {
        return false;
    }
    ends_sentence(output) && starts_word(next)
}

fn ends_sentence(text: &str) -> bool {
    let mut closing = 0;
    for ch in text.chars().rev() {
        if matches!(
            ch,
            '"' | '\'' | '”' | '’' | ')' | '）' | ']' | '】' | '」' | '』'
        ) {
            closing += 1;
            if closing > 4 {
                return false;
            }
            continue;
        }
        return matches!(ch, '.' | '!' | '?' | '…');
    }
    false
}

fn starts_word(text: &str) -> bool {
    text.chars().next().is_some_and(|ch| {
        ch.is_alphanumeric()
            || matches!(ch, '"' | '“' | '‘' | '(' | '（' | '[' | '【' | '《' | '「')
    })
}

struct Piece {
    before: String,
    text: String,
}

struct Split {
    pieces: Vec<Piece>,
    tail: String,
}

fn split_text(text: &str, limit: usize) -> Split {
    const SENTENCE_ENDS: [char; 6] = ['。', '！', '？', '.', '!', '?'];

    let limit = limit.max(1);
    let mut pieces: Vec<Piece> = Vec::new();
    let mut pending = String::new();
    let mut before = String::new();
    let mut buf = String::new();

    fn flush(buf: &mut String, before: &mut String, pieces: &mut Vec<Piece>) -> String {
        let trailing = buf.split_off(buf.trim_end().len());
        pieces.push(Piece {
            before: std::mem::take(before),
            text: std::mem::take(buf),
        });
        trailing
    }

    for ch in text.chars() {
        if ch.is_whitespace() {
            if buf.is_empty() {
                pending.push(ch);
                continue;
            }
            buf.push(ch);
            if char_len(&buf) >= limit {
                pending = flush(&mut buf, &mut before, &mut pieces);
            }
            continue;
        }

        if buf.chars().last().is_some_and(char::is_whitespace) {
            let whitespace = buf.split_off(buf.trim_end().len());
            if whitespace.matches('\n').count() >= 2 {
                pieces.push(Piece {
                    before: std::mem::take(&mut before),
                    text: std::mem::take(&mut buf),
                });
                pending = whitespace;
            } else {
                buf.push_str(&whitespace);
            }
        }

        if buf.is_empty() {
            before = std::mem::take(&mut pending);
        }
        buf.push(ch);

        let len = char_len(&buf);
        if (SENTENCE_ENDS.contains(&ch) && len >= limit / 2) || len >= limit {
            pending = flush(&mut buf, &mut before, &mut pieces);
        }
    }

    let mut tail = String::new();
    if !buf.is_empty() {
        tail = flush(&mut buf, &mut before, &mut pieces);
    }
    tail.push_str(&pending);

    Split { pieces, tail }
}

fn char_len(s: &str) -> usize {
    s.chars().count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::Translated;
    use std::future::Future;
    use std::path::PathBuf;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};

    fn 拼回(split: &Split) -> String {
        let mut out = String::new();
        for piece in &split.pieces {
            out.push_str(&piece.before);
            out.push_str(&piece.text);
        }
        out.push_str(&split.tail);
        out
    }

    #[test]
    fn 短文本不切分() {
        let split = split_text("你好世界", 100);
        assert_eq!(split.pieces.len(), 1);
        assert_eq!(split.pieces[0].before, "");
        assert_eq!(split.pieces[0].text, "你好世界");
        assert_eq!(split.tail, "");
    }

    #[test]
    fn 按段落切分且空行不丢() {
        let split = split_text("第一段。\n\n第二段。\n\n第三段。", 10);
        assert_eq!(split.pieces.len(), 3);
        assert_eq!(split.pieces[1].before, "\n\n");
        assert_eq!(split.pieces[2].before, "\n\n");
    }

    #[test]
    fn 超长段落按句子切() {
        let long = "这是第一句话。这是第二句话。这是第三句话。这是第四句话。";
        let split = split_text(long, 12);
        assert!(split.pieces.len() > 1);
        for piece in &split.pieces {
            assert!(char_len(&piece.text) <= 12, "块超长了：{}", piece.text);
        }
    }

    #[test]
    fn 不带标点的长串也能切() {
        let s = "a".repeat(50);
        let split = split_text(&s, 10);
        assert!(split.pieces.len() >= 5);
        for piece in &split.pieces {
            assert!(char_len(&piece.text) <= 10);
        }
    }

    #[test]
    fn 切分可逆_空行缩进与首尾空白都保留() {
        let text = "  第一段。\n\n第二段。\n\n\n  缩进行\n尾行\n";
        let split = split_text(text, 100);

        assert_eq!(拼回(&split), text);
        assert_eq!(split.pieces[0].before, "  ");
        assert_eq!(split.pieces[2].before, "\n\n\n  ");
        assert_eq!(split.tail, "\n");
    }

    #[test]
    fn 英文句间空格保留为空格() {
        let split = split_text("One. Two. Three.", 6);
        assert!(split.pieces.len() > 1);
        assert_eq!(split.pieces[1].before, " ");
        assert_eq!(拼回(&split), "One. Two. Three.");
    }

    struct Stub {
        name: &'static str,
        max_chars: usize,
        fail: bool,
        network_fail: bool,
        fail_after: Option<usize>,
        fixed: Option<&'static str>,
        echo: bool,
        calls: Arc<Mutex<Vec<String>>>,
    }

    impl Stub {
        fn new(name: &'static str, max_chars: usize) -> Self {
            Self {
                name,
                max_chars,
                fail: false,
                network_fail: false,
                fail_after: None,
                fixed: None,
                echo: false,
                calls: Arc::new(Mutex::new(Vec::new())),
            }
        }

        fn failing(mut self) -> Self {
            self.fail = true;
            self
        }

        fn network_failing(mut self) -> Self {
            self.network_fail = true;
            self
        }

        fn failing_after(mut self, calls: usize) -> Self {
            self.fail_after = Some(calls);
            self
        }

        fn replying(mut self, text: &'static str) -> Self {
            self.fixed = Some(text);
            self
        }

        fn echoing(mut self) -> Self {
            self.echo = true;
            self
        }

        fn sharing(mut self, calls: Arc<Mutex<Vec<String>>>) -> Self {
            self.calls = calls;
            self
        }
    }

    impl Backend for Stub {
        fn name(&self) -> &str {
            self.name
        }

        fn max_chars(&self) -> usize {
            self.max_chars
        }

        fn translate<'a>(
            &'a self,
            req: Request,
        ) -> Pin<Box<dyn Future<Output = Result<Translated>> + Send + 'a>> {
            let name = self.name;
            let fail = self.fail;
            let network_fail = self.network_fail;
            let fail_after = self.fail_after;
            let fixed = self.fixed;
            let echo = self.echo;
            let calls = Arc::clone(&self.calls);
            Box::pin(async move {
                let call = {
                    let mut calls = calls.lock().unwrap();
                    calls.push(req.text.clone());
                    calls.len()
                };
                if fail || network_fail || fail_after.is_some_and(|limit| call > limit) {
                    return Err(if network_fail {
                        PoryError::Network(format!("{name} 网络故障"))
                    } else {
                        PoryError::Backend(format!("{name} 故障"))
                    });
                }
                if let Some(text) = fixed {
                    return Ok(Translated::plain(text.to_string()));
                }
                if echo {
                    Ok(Translated::plain(req.text))
                } else {
                    Ok(Translated::plain(format!("⟦{name}⟧{}", req.text)))
                }
            })
        }
    }

    fn 任务(text: &str) -> TranslateJob {
        TranslateJob {
            text: text.to_string(),
            from: Lang::parse("en").unwrap(),
            to: Lang::parse("zh").unwrap(),
            to_if_same: None,
        }
    }

    async fn 跑(backends: Vec<Box<dyn Backend>>, text: &str) -> Report {
        Translator::new(backends).run(&任务(text)).await
    }

    fn 临时缓存(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("pory-translator-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("cache.json")
    }

    #[tokio::test]
    async fn 显式同语种不发请求且给出警告() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let backend = Stub::new("primary", 100).sharing(Arc::clone(&log));
        let job = TranslateJob {
            text: "你好".to_string(),
            from: Lang::parse("zh").unwrap(),
            to: Lang::parse("zh").unwrap(),
            to_if_same: None,
        };
        let report = Translator::new(vec![Box::new(backend)]).run(&job).await;

        assert_eq!(report.outcome.unwrap(), "你好");
        assert!(log.lock().unwrap().is_empty(), "同语种不应发请求");
        assert!(report
            .stats
            .warnings
            .iter()
            .any(|warning| warning.contains("源语言与目标语言相同")));
    }

    #[tokio::test]
    async fn 主后端失败时回退并显示真实路径() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let secondary = Stub::new("secondary", 100).sharing(Arc::clone(&log));
        let report = 跑(
            vec![
                Box::new(Stub::new("primary", 100).failing()),
                Box::new(secondary),
            ],
            "hello",
        )
        .await;

        assert_eq!(report.outcome.unwrap(), "⟦secondary⟧hello");
        assert_eq!(report.stats.backends, ["primary", "secondary"]);
        assert!(report
            .stats
            .warnings
            .iter()
            .any(|w| w.contains("primary 失败，回退到 secondary")));
        assert_eq!(*log.lock().unwrap(), ["hello"]);
        assert_eq!(report.stats.misses, 1);
        assert_eq!(report.stats.hits, 0);
    }

    #[tokio::test]
    async fn 主后端上限决定切块粒度() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let backend = Stub::new("primary", 4).sharing(Arc::clone(&log));
        let report = 跑(vec![Box::new(backend)], "abcdefghij").await;

        assert_eq!(*log.lock().unwrap(), ["abcd", "efgh", "ij"]);
        assert_eq!(report.stats.misses, 3);
    }

    #[tokio::test]
    async fn 回退时按该后端上限二次切分() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let secondary = Stub::new("secondary", 4).sharing(Arc::clone(&log));
        let report = 跑(
            vec![
                Box::new(Stub::new("primary", 100).failing()),
                Box::new(secondary),
            ],
            "abcdefgh",
        )
        .await;

        assert_eq!(*log.lock().unwrap(), ["abcd", "efgh"]);
        assert_eq!(report.outcome.unwrap(), "⟦secondary⟧abcd⟦secondary⟧efgh");
        assert_eq!(report.stats.misses, 2);
    }

    #[tokio::test]
    async fn 全部后端失败时保留最后错误与回退警告() {
        let report = 跑(
            vec![
                Box::new(Stub::new("a", 10).failing()),
                Box::new(Stub::new("b", 10).failing()),
            ],
            "hi",
        )
        .await;

        assert!(report.outcome.unwrap_err().to_string().contains("b 故障"));
        assert_eq!(report.stats.backends, ["a", "b"]);
        assert_eq!(report.stats.warnings.len(), 1, "只有 a→b 那次回退要报");
    }

    #[tokio::test]
    async fn 回退结果只缓存在实际后端键下() {
        let path = 临时缓存("fallback-cache");

        let mut translator = Translator::new(vec![
            Box::new(Stub::new("primary", 100).failing()),
            Box::new(Stub::new("secondary", 100)),
        ])
        .with_cache(Cache::at(&path));
        assert_eq!(
            translator.run(&任务("hello")).await.outcome.unwrap(),
            "⟦secondary⟧hello"
        );

        let log = Arc::new(Mutex::new(Vec::new()));
        let mut translator = Translator::new(vec![
            Box::new(Stub::new("primary", 100).failing()),
            Box::new(Stub::new("secondary", 100).sharing(Arc::clone(&log))),
        ])
        .with_cache(Cache::at(&path));
        let report = translator.run(&任务("hello")).await;
        assert_eq!(report.stats.hits, 1);
        assert!(log.lock().unwrap().is_empty(), "命中缓存不应发请求");

        let mut translator =
            Translator::new(vec![Box::new(Stub::new("primary", 100))]).with_cache(Cache::at(&path));
        let report = translator.run(&任务("hello")).await;
        assert_eq!(report.outcome.unwrap(), "⟦primary⟧hello");
        assert_eq!(report.stats.hits, 0, "不能串到 secondary 的键");

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[tokio::test]
    async fn refresh_跳过读缓存但仍写回() {
        let path = 临时缓存("refresh");

        let mut translator =
            Translator::new(vec![Box::new(Stub::new("primary", 100))]).with_cache(Cache::at(&path));
        assert_eq!(translator.run(&任务("hello")).await.stats.misses, 1);

        let mut translator = Translator::new(vec![Box::new(Stub::new("primary", 100))])
            .with_cache(Cache::at(&path))
            .with_refresh(true);
        let report = translator.run(&任务("hello")).await;
        assert_eq!(report.stats.hits, 0, "--refresh 不读缓存");
        assert_eq!(report.stats.misses, 1);

        let mut translator =
            Translator::new(vec![Box::new(Stub::new("primary", 100))]).with_cache(Cache::at(&path));
        assert_eq!(translator.run(&任务("hello")).await.stats.hits, 1);

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[tokio::test]
    async fn 译文拼接保留原文结构与缩进() {
        let text = "第一段。\n\n第二段。\n\n\n  缩进行\n尾行";
        let report = 跑(vec![Box::new(Stub::new("echo", 100).echoing())], text).await;
        assert_eq!(report.outcome.unwrap(), text);
    }

    fn 任务_to(text: &str, to: &str) -> TranslateJob {
        TranslateJob {
            text: text.to_string(),
            from: Lang::parse("ja").unwrap(),
            to: Lang::parse(to).unwrap(),
            to_if_same: None,
        }
    }

    #[test]
    fn 首行缩进保留且只去空行() {
        assert_eq!(
            trim_outer_blank_lines("\n\n    code".trim_end()),
            "    code"
        );
        assert_eq!(trim_outer_blank_lines("    code".trim_end()), "    code");
        assert_eq!(trim_outer_blank_lines("\n\n".trim_end()), "");
        assert_eq!(
            trim_outer_blank_lines("第一段。\n\n第二段。"),
            "第一段。\n\n第二段。"
        );
    }

    #[test]
    fn 分隔符只在西文句末加() {
        assert!(needs_separator("Hello.", "World"));
        assert!(!needs_separator("你好。", "世界"));
        assert!(!needs_separator("Hello", "World"));
        assert!(needs_separator("He said \"Go.\"", "Then"));
    }

    #[tokio::test]
    async fn 块边界按目标语言补空格() {
        let en = 任务_to("你好。世界。", "en");
        let report = Translator::new(vec![Box::new(Stub::new("fixed", 4).replying("Hello."))])
            .run(&en)
            .await;
        assert_eq!(report.outcome.unwrap(), "Hello. Hello.");

        let zh = 任务_to("你好。世界。", "zh");
        let report = Translator::new(vec![Box::new(Stub::new("fixed", 4).replying("你好。"))])
            .run(&zh)
            .await;
        assert_eq!(report.outcome.unwrap(), "你好。你好。");
    }

    #[tokio::test]
    async fn 网络超时后端在本次运行内跳过() {
        let primary = Arc::new(Mutex::new(Vec::new()));
        let report = Translator::new(vec![
            Box::new(
                Stub::new("primary", 4)
                    .network_failing()
                    .sharing(Arc::clone(&primary)),
            ),
            Box::new(Stub::new("secondary", 4)),
        ])
        .run(&任务_to("你好。世界。", "zh"))
        .await;

        assert!(report.outcome.is_ok(), "{:?}", report.outcome);
        assert_eq!(primary.lock().unwrap().len(), 1, "网络故障后不应再重试");
        assert_eq!(report.stats.warnings.len(), 1);
    }

    #[tokio::test]
    async fn 回退后块数只算最终后端() {
        let report = Translator::new(vec![
            Box::new(Stub::new("primary", 100).failing()),
            Box::new(Stub::new("partial", 4).failing_after(1)),
            Box::new(Stub::new("final", 4)),
        ])
        .run(&任务_to("你好。世界。", "zh"))
        .await;

        assert!(report.outcome.is_ok(), "{:?}", report.outcome);
        assert_eq!(report.stats.misses, 2, "失败尝试的块不应计数");
    }
}

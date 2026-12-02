use crate::backend::same_primary_language;
use crate::style;
use crate::translator::{Stats, TranslateJob};
use crate::width::{char_width, display_width, wrap_text};
use owo_colors::OwoColorize;

pub struct View {
    pub plain: bool,
    pub refresh: bool,
    pub use_cache: bool,
    pub echo_source: bool,
    pub width: Option<usize>,
}

pub fn print_result(job: &TranslateJob, result: &str, stats: &Stats, view: View) {
    let View {
        plain,
        refresh,
        use_cache,
        echo_source,
        width,
    } = view;

    if plain {
        println!("{result}");
        return;
    }

    if echo_source {
        let line = format!("↳ {}", truncate(&job.text, echo_limit(width)));
        if style::stderr_color() {
            eprintln!("{}", line.dimmed());
        } else {
            eprintln!("{line}");
        }
    }

    let rendered = match width {
        Some(width) => wrap_translation(result, width),
        None => result.to_string(),
    };
    if style::stdout_color() {
        println!("{}", rendered.bold());
    } else {
        println!("{rendered}");
    }

    let note = footnote(job, stats, refresh, use_cache);
    if style::stderr_color() {
        if stats.backends.len() > 1 {
            eprintln!("{}", note.yellow());
        } else {
            eprintln!("{}", note.dimmed());
        }
    } else {
        eprintln!("{note}");
    }
}

const MARK: &str = "◈";

fn footnote(job: &TranslateJob, stats: &Stats, refresh: bool, use_cache: bool) -> String {
    let blocks = stats.hits + stats.misses;
    let mut parts = vec![lang_pair(job, stats)];

    if !stats.backends.is_empty() {
        parts.push(stats.backends.join(" → "));
    }

    if blocks > 0 {
        parts.push(format!("{blocks} 块"));
    }

    if !use_cache {
        parts.push("未用缓存".to_string());
    } else if refresh {
        parts.push("已刷新缓存".to_string());
    } else if blocks > 0 {
        if stats.hits == 0 {
            parts.push("新生成".to_string());
        } else {
            parts.push(format!("缓存命中 {}/{}", stats.hits, blocks));
        }
    }

    parts.push(format!("{:.1}s", stats.duration.as_secs_f64()));

    format!("{MARK} {}", parts.join(" · "))
}

fn lang_pair(job: &TranslateJob, stats: &Stats) -> String {
    if let Some(alt) = &job.to_if_same {
        if let Some(detected) = stats.detected.as_deref() {
            let to = if same_primary_language(detected, job.to.code()) {
                alt.code()
            } else {
                job.to.code()
            };
            return format!("{detected} › {to}");
        }
        return format!("{} ⇄ {}", job.to.code(), alt.code());
    }
    format!("{} › {}", job.from.code(), job.to.code())
}

fn echo_limit(width: Option<usize>) -> usize {
    width
        .map(|width| width.saturating_sub(3).min(120))
        .unwrap_or(120)
        .max(1)
}

fn truncate(s: &str, max: usize) -> String {
    let one_line: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if display_width(&one_line) <= max {
        return one_line;
    }

    let mut out = String::new();
    let mut width = 0;
    for ch in one_line.chars() {
        let w = char_width(ch);
        if width + w > max {
            break;
        }
        out.push(ch);
        width += w;
    }
    format!("{}…", out.trim_end())
}

fn wrap_translation(text: &str, width: usize) -> String {
    let mut lines = Vec::new();
    for line in text.lines() {
        lines.extend(wrap_line(line, width));
    }
    lines.join("\n")
}

fn wrap_line(line: &str, width: usize) -> Vec<String> {
    if display_width(line) <= width {
        return vec![line.to_string()];
    }

    let content = line.trim_start();
    if content.is_empty() {
        return vec![line.to_string()];
    }

    let indent_text = &line[..line.len() - content.len()];
    let indent = display_width(indent_text);
    let extra = hanging_extra(content);
    if indent + extra + 8 >= width {
        return vec![line.to_string()];
    }

    let first = width - indent;
    let rest = width - indent - extra;
    let continuation = " ".repeat(indent + extra);
    let chunks = wrap_text(content, first, rest);
    let mut out = Vec::with_capacity(chunks.len());
    for (index, chunk) in chunks.into_iter().enumerate() {
        if index == 0 {
            out.push(format!("{indent_text}{chunk}"));
        } else {
            out.push(format!("{continuation}{chunk}"));
        }
    }
    out
}

fn hanging_extra(content: &str) -> usize {
    for marker in ["- ", "* ", "+ ", "> "] {
        if content.starts_with(marker) {
            return 2;
        }
    }

    let hashes = content.chars().take_while(|ch| *ch == '#').count();
    if hashes > 0 && content[hashes..].starts_with(' ') {
        return hashes + 1;
    }

    for separator in [". ", ") "] {
        if let Some((marker, _)) = content.split_once(separator) {
            if !marker.is_empty()
                && marker.len() <= 3
                && marker.chars().all(|ch| ch.is_ascii_digit())
            {
                return marker.len() + 2;
            }
        }
    }

    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::Lang;

    fn 任务(from: &str, to: &str, 备用: Option<&str>) -> TranslateJob {
        TranslateJob {
            text: "hello".to_string(),
            from: Lang::parse(from).unwrap(),
            to: Lang::parse(to).unwrap(),
            to_if_same: 备用.map(|l| Lang::parse(l).unwrap()),
        }
    }

    fn 统计(hits: usize, misses: usize) -> Stats {
        Stats {
            hits,
            misses,
            detected: None,
            backends: vec!["mymemory".to_string()],
            warnings: Vec::new(),
            duration: std::time::Duration::ZERO,
        }
    }

    #[test]
    fn 脚注按规格拼装() {
        let note = footnote(&任务("zh", "en", None), &统计(12, 6), false, true);
        assert_eq!(
            note,
            "◈ zh-CN › en · mymemory · 18 块 · 缓存命中 12/18 · 0.0s"
        );
        assert!(
            note.starts_with(&format!("{MARK} ")),
            "行首的标记与空格是对齐基准，不能少：{note}"
        );
    }

    #[test]
    fn 脚注尾部带耗时() {
        let mut stats = 统计(0, 1);
        stats.duration = std::time::Duration::from_millis(1340);
        let note = footnote(&任务("zh", "en", None), &stats, false, true);
        assert!(note.ends_with(" · 1.3s"), "实际：{note}");
    }

    #[test]
    fn 单块用块() {
        let note = footnote(&任务("zh", "en", None), &统计(0, 1), false, true);
        assert!(note.contains(" · 1 块 · "), "实际：{note}");
    }

    #[test]
    fn 新译写新生成() {
        let note = footnote(&任务("zh", "en", None), &统计(0, 1), false, true);
        assert!(note.contains("新生成"), "实际：{note}");
        assert!(!note.contains("缓存命中"), "实际：{note}");
    }

    #[test]
    fn 全命中写命中比() {
        let note = footnote(&任务("zh", "en", None), &统计(3, 0), false, true);
        assert!(note.contains("缓存命中 3/3"), "实际：{note}");
    }

    #[test]
    fn 缓存关闭与刷新各有文案() {
        let off = footnote(&任务("zh", "en", None), &统计(0, 18), false, false);
        assert!(off.contains("未用缓存"), "实际：{off}");

        let refreshed = footnote(&任务("zh", "en", None), &统计(0, 18), true, true);
        assert!(refreshed.contains("已刷新缓存"), "实际：{refreshed}");
    }

    #[test]
    fn 互翻时用双向箭头() {
        let note = footnote(&任务("auto", "zh", Some("en")), &统计(18, 0), false, true);
        assert!(note.contains("zh-CN ⇄ en"), "实际：{note}");
        assert!(!note.contains('›'), "互翻时不该出现单向箭头：{note}");
    }

    #[test]
    fn 检测到语言时写实际方向() {
        let mut stats = 统计(0, 1);
        stats.detected = Some("zh-CN".to_string());
        let note = footnote(&任务("auto", "zh", Some("en")), &stats, false, true);
        assert!(note.contains("zh-CN › en"), "实际：{note}");

        let mut stats = 统计(0, 1);
        stats.detected = Some("en".to_string());
        let note = footnote(&任务("auto", "zh", Some("en")), &stats, false, true);
        assert!(note.contains("en › zh-CN"), "实际：{note}");
    }

    #[test]
    fn 未检测出源语言时如实写_auto() {
        let note = footnote(&任务("auto", "en", None), &统计(0, 1), false, true);
        assert!(note.contains("auto › en"), "实际：{note}");
    }

    #[test]
    fn 回退路径进脚注() {
        let mut stats = 统计(0, 1);
        stats.backends = vec!["ai".to_string(), "mymemory".to_string()];
        let note = footnote(&任务("zh", "en", None), &stats, false, true);
        assert!(note.contains("ai → mymemory"), "实际：{note}");
        assert!(
            stats.backends.len() > 1,
            "这正是 print_result 判 Amber 的依据"
        );
    }

    #[test]
    fn 回显按显示宽度截断() {
        let text = "中".repeat(100);
        let cut = truncate(&text, 20);
        assert!(
            display_width(&cut) <= 21,
            "实际宽度：{}",
            display_width(&cut)
        );
        assert!(cut.ends_with('…'));

        let short = truncate("hello", 20);
        assert_eq!(short, "hello");
    }

    #[test]
    fn 列表续行缩进到标记之后() {
        let lines = wrap_line(
            "- First item, this is a relatively long explanatory text",
            20,
        );
        assert!(lines.len() > 1, "{lines:?}");
        assert!(lines[1].starts_with("  "), "{lines:?}");
        for line in &lines {
            assert!(display_width(line) <= 20, "超宽：{line:?}");
        }
    }

    #[test]
    fn 散文续行顶格() {
        let lines = wrap_line("This is a long sentence that should wrap at spaces", 20);
        assert!(lines.len() > 1, "{lines:?}");
        assert!(!lines[1].starts_with(' '), "{lines:?}");
    }

    #[test]
    fn 短行不换行() {
        assert_eq!(wrap_line("short", 20), ["short"]);
    }

    #[test]
    fn 换行保留空行() {
        assert_eq!(wrap_translation("a\n\nb", 20), "a\n\nb");
    }
}

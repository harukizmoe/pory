
use crate::translator::{Stats, TranslateJob};
use owo_colors::OwoColorize;
use std::io::IsTerminal;

pub fn print_result(
    job: &TranslateJob,
    result: &str,
    plain: bool,
    stats: &Stats,
    refresh: bool,
    use_cache: bool,
    echo_source: bool,
) {
    if plain {
        println!("{result}");
        return;
    }

    if echo_source {
        let line = format!("↳ {}", truncate(&job.text, 120));
        if std::io::stderr().is_terminal() {
            eprintln!("{}", line.bright_black());
        } else {
            eprintln!("{line}");
        }
    }

    if std::io::stdout().is_terminal() {
        println!("{}", result.bold());
    } else {
        println!("{result}");
    }

    let note = footnote(job, stats, refresh, use_cache);
    if std::io::stderr().is_terminal() {
        if stats.backends.len() > 1 {
            eprintln!("{}", note.yellow());
        } else {
            eprintln!("{}", note.bright_black());
        }
    } else {
        eprintln!("{note}");
    }
}

const MARK: &str = "◈";

fn footnote(job: &TranslateJob, stats: &Stats, refresh: bool, use_cache: bool) -> String {
    let blocks = stats.hits + stats.misses;
    let mut parts = vec![lang_pair(job), stats.backends.join(" → ")];

    if blocks > 0 {
        parts.push(format!(
            "{blocks} block{}",
            if blocks == 1 { "" } else { "s" }
        ));
    }

    if !use_cache {
        parts.push("cache off".to_string());
    } else if refresh {
        parts.push("cache refreshed".to_string());
    } else if blocks > 0 {
        parts.push(format!("cache {}/{}", stats.hits, blocks));
    }

    parts.push(format!("{:.1}s", stats.duration.as_secs_f64()));

    format!("{MARK} {}", parts.join(" · "))
}

fn lang_pair(job: &TranslateJob) -> String {
    match &job.to_if_same {
        Some(alt) => format!("{} ⇄ {}", job.to.code(), alt.code()),
        None => format!("{} › {}", job.from.code(), job.to.code()),
    }
}

fn truncate(s: &str, max: usize) -> String {
    let one_line: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() <= max {
        one_line
    } else {
        let cut: String = one_line.chars().take(max).collect();
        format!("{cut}…")
    }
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
            "◈ zh-CN › en · mymemory · 18 blocks · cache 12/18 · 0.0s"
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
    fn 单块用单数() {
        let note = footnote(&任务("zh", "en", None), &统计(0, 1), false, true);
        assert!(note.contains(" · 1 block · "), "实际：{note}");
        assert!(!note.contains("1 blocks"), "实际：{note}");
    }

    #[test]
    fn 缓存关闭与刷新各有文案() {
        let off = footnote(&任务("zh", "en", None), &统计(0, 18), false, false);
        assert!(off.contains("cache off"), "实际：{off}");

        let refreshed = footnote(&任务("zh", "en", None), &统计(0, 18), true, true);
        assert!(refreshed.contains("cache refreshed"), "实际：{refreshed}");
    }

    #[test]
    fn 互翻时用双向箭头() {
        let note = footnote(&任务("auto", "zh", Some("en")), &统计(18, 0), false, true);
        assert!(note.contains("zh-CN ⇄ en"), "实际：{note}");
        assert!(!note.contains('›'), "互翻时不该出现单向箭头：{note}");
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
}

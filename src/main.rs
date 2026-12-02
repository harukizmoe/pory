mod backend;
mod cache;
mod config;
mod dictionary;
mod error;
mod lang;
mod progress;
mod render;
mod shell;
mod style;
mod translator;
mod uninstall;
mod width;

use clap::{Parser, Subcommand};
use std::future::Future;
use std::io::Read;

use backend::Backend;
use cache::Cache;
use config::{Config, Mode, TRADITIONAL_KNOWN};
use error::{PoryError, Result};
use lang::Lang;
use std::io::IsTerminal;
use translator::{Report, TranslateJob, Translator};

#[derive(Subcommand, Debug, Clone)]
enum Command {
    /// Look up a word or phrase; quote multiword terms
    Dict { term: String },
}

#[derive(Parser, Debug, Clone)]
#[command(
    name = "pory",
    version,
    about = "A terminal translator and dictionary",
    long_about = "pory translates text and looks up dictionary entries.\n\n\
                  Reads from stdin when no text is given, so it pipes well:\n  \
                  echo hello | pory -t ja\n\n\
                  pory dict hello"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    /// Text to translate. If omitted, read from stdin (pipes supported)
    text: Option<String>,

    /// Target language, e.g. zh / en / ja
    #[arg(short = 't', long, global = true)]
    target: Option<String>,

    /// Source language, defaults to auto detection
    #[arg(short = 'f', long, global = true)]
    from: Option<String>,

    /// Translation mode: ai / traditional
    ///
    /// On its own with no text in a terminal, it is saved to the config file
    /// as the default mode instead of translating:
    ///
    ///   pory -b traditional    -> writes mode = "traditional"
    ///
    /// With text, or with piped input, it applies to this call only:
    ///
    ///   pory -b traditional "text"
    #[arg(short = 'b', long)]
    backend: Option<String>,

    /// Print the translation only: no color, no footnote, no progress animation
    #[arg(long)]
    plain: bool,

    /// Don't read or write translation or dictionary cache entries
    #[arg(long, global = true)]
    no_cache: bool,

    /// Ignore cached results and regenerate the translation or entry
    #[arg(long, global = true)]
    refresh: bool,

    /// Maximum wall-clock time for one command (default: 300 seconds; range: 1-86400)
    #[arg(long, value_name = "SECONDS", value_parser = parse_timeout_secs, global = true)]
    timeout: Option<u64>,

    /// Clear the translation and dictionary cache, then exit
    #[arg(long)]
    clear_cache: bool,

    /// Write a sample config file and exit
    ///
    /// Refuses to overwrite an existing config file (never clobbers your settings).
    #[arg(long)]
    init: bool,

    /// Install shell integration (short name + completions) and exit
    ///
    ///   fish   writes ~/.config/fish/completions/pory.fish (fish loads it automatically)
    ///
    ///   bash   writes a completion file and appends `alias pr=pory` to ~/.bashrc
    ///
    ///   zsh    prints the completion script and appends the alias to ~/.zshrc
    ///          (zsh completions are untested; fish and bash are verified)
    ///
    /// Adds are idempotent and marked, so they can be undone (see --uninstall).
    #[arg(long, value_name = "SHELL", value_parser = ["fish", "bash", "zsh"])]
    init_shell: Option<String>,

    /// Print the shell integration to stdout instead of installing it (only with --init-shell)
    ///
    /// Handy to review it, change the short name, or place it yourself:
    ///
    ///   pory --init-shell fish --print
    #[arg(long, requires = "init_shell")]
    print: bool,

    /// Remove everything pory added to this system and exit
    ///
    /// Cleans shell integration (completion files + rc aliases) and the
    /// translation and dictionary cache without asking. The config file is kept unless you
    /// confirm its deletion at the prompt.
    #[arg(long)]
    uninstall: bool,
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let cli = Cli::parse();

    if cli.init {
        match Config::save() {
            Ok(path) => {
                style::println_ok(&format!("已生成配置文件：{}", path.display()));
                println!("  打开它填入 API Key（如果用 AI 后端）或调整默认语种。");
            }
            Err(e) => {
                style::eprintln_err(&e.to_string());
                std::process::exit(1);
            }
        }
        return;
    }

    if let Some(name) = cli.init_shell.as_deref() {
        match shell::run(name, cli.print) {
            Ok(out) => {
                if out.ends_with('\n') {
                    print!("{out}");
                } else {
                    println!("{out}");
                }
            }
            Err(e) => {
                style::eprintln_err(&e.to_string());
                std::process::exit(1);
            }
        }
        return;
    }

    if cli.uninstall {
        if let Err(e) = uninstall::run() {
            style::eprintln_err(&e.to_string());
            std::process::exit(1);
        }
        return;
    }

    if cli.clear_cache {
        match Cache::clear() {
            Ok(Some(path)) => style::println_ok(&format!("已清空缓存：{}", path.display())),
            Ok(None) => println!("缓存本来就是空的，无需清理。"),
            Err(e) => {
                style::eprintln_err(&e.to_string());
                std::process::exit(1);
            }
        }
        return;
    }

    match try_set_mode(&cli) {
        Ok(Some((mode, path))) => {
            style::println_ok(&format!(
                "已把默认翻译模式设为 {mode}（{}）",
                path.display()
            ));
            println!("  以后不带 -b 的翻译都会按它路由。");
            if mode == Mode::Ai {
                let cfg = Config::load();
                let has_ready = cfg.ai.order.iter().any(|n| {
                    cfg.ai
                        .providers
                        .get(n)
                        .map(|p| !p.api_key.trim().is_empty() && !p.models.is_empty())
                        .unwrap_or(false)
                });
                if !has_ready {
                    style::eprintln_warn("还没有任何可用的 AI 提供商（需填 api_key 且列出 models），翻译会直接用传统机翻。");
                    eprintln!("  打开配置文件，按 [ai] 段注释填一个免费档（如智谱）即可用上 AI。");
                }
            }
            return;
        }
        Ok(None) => {}
        Err(e) => {
            style::eprintln_err(&e.to_string());
            std::process::exit(1);
        }
    }

    if let Err(e) = run(cli).await {
        style::eprintln_err(&e.to_string());
        std::process::exit(1);
    }
}

async fn run(mut cli: Cli) -> Result<()> {
    let cfg = Config::load();

    if let Some(Command::Dict { term }) = cli.command.as_ref() {
        return run_dictionary(&cli, &cfg, term).await;
    }

    let echo_source = cli.text.is_none();
    let text = resolve_input(cli.text.take())?;
    run_translation(&cli, &cfg, text, echo_source, None).await
}

async fn run_translation(
    cli: &Cli,
    cfg: &Config,
    text: String,
    echo_source: bool,
    timeout_override: Option<std::time::Duration>,
) -> Result<()> {
    let from = Lang::parse(cli.from.as_deref().unwrap_or(&cfg.source))?;
    let to = match &cli.target {
        Some(target) => Lang::parse(target)?,
        None => Lang::parse(&cfg.primary)?,
    };
    let to_if_same = resolve_swap(cfg, &from, &to, cli.target.is_some());
    let mode = match cli.backend.as_deref() {
        Some(name) => parse_mode(name)?,
        None => cfg.mode,
    };
    let backends = build_mode_chain(cfg, mode)?;
    let job = TranslateJob {
        text,
        from,
        to,
        to_if_same,
    };

    let mut translator = Translator::new(backends);
    let use_cache = !cli.no_cache && cfg.cache;
    if use_cache {
        translator = translator.with_cache(Cache::load());
    }
    if cli.refresh {
        translator = translator.with_refresh(true);
    }
    if let Some(timeout) =
        timeout_override.or_else(|| cli.timeout.map(std::time::Duration::from_secs))
    {
        translator = translator.with_timeout(timeout);
    }

    let report = if !cli.plain && progress::enabled() {
        translate_with_progress(&mut translator, &job).await
    } else {
        translator.run(&job).await
    };

    let mut seen = std::collections::HashSet::new();
    for warning in &report.stats.warnings {
        if seen.insert(warning.as_str()) {
            style::eprintln_warn(warning);
        }
    }

    let result = report.outcome?;
    let tty = std::io::stdout().is_terminal();
    let width = tty.then(width::terminal_width).flatten();
    render::print_result(
        &job,
        &result,
        &report.stats,
        render::View {
            plain: cli.plain,
            refresh: cli.refresh,
            use_cache,
            echo_source,
            width,
        },
    );

    Ok(())
}

async fn run_dictionary(cli: &Cli, cfg: &Config, term: &str) -> Result<()> {
    if cli.backend.is_some() {
        return Err(PoryError::Input("`-b` 不适用于词典查词".into()));
    }
    if cli.plain {
        return Err(PoryError::Input("`--plain` 不适用于词典查词".into()));
    }
    let term = term.trim();
    if term.is_empty() {
        return Err(PoryError::Input("待查词条不能为空".into()));
    }

    let from = Lang::parse(cli.from.as_deref().unwrap_or(&cfg.source))?;
    let to = match &cli.target {
        Some(target) => Lang::parse(target)?,
        None => Lang::parse(&cfg.primary)?,
    };
    let to_if_same = resolve_swap(cfg, &from, &to, cli.target.is_some());
    if (!from.is_auto() && !dictionary::supports_language(&from))
        || !dictionary::supports_language(&to)
        || to_if_same
            .as_ref()
            .is_some_and(|lang| !dictionary::supports_language(lang))
    {
        return Err(PoryError::Input(
            "词典目前支持中文、日语和英语；请用 -f / -t 指定语种".into(),
        ));
    }

    let timeout = std::time::Duration::from_secs(
        cli.timeout
            .unwrap_or(translator::DEFAULT_TRANSLATION_TIMEOUT.as_secs()),
    );
    let started = std::time::Instant::now();
    let candidates = backend::ai::configured(cfg);
    let use_cache = !cli.no_cache && cfg.cache;
    let mut cache = use_cache.then(Cache::load);
    let lookup = dictionary::lookup(dictionary::LookupRequest {
        term,
        from: &from,
        to: &to,
        to_if_same: to_if_same.as_ref(),
        models: &candidates.models,
        cache: cache.as_mut(),
        refresh: cli.refresh,
        timeout,
    });
    let result = if progress::enabled() {
        with_progress("正在查词", lookup).await
    } else {
        lookup.await
    };

    match result {
        Ok(result) => {
            report_ai_candidates(&candidates);
            if let Some(cache) = cache.as_ref() {
                if let Err(error) = cache.save() {
                    style::eprintln_warn(&format!("词条缓存保存失败（不影响本次结果）：{error}"));
                }
            }
            let tty = std::io::stdout().is_terminal();
            let color = style::color_enabled(tty);
            let width = tty.then(width::terminal_width).flatten();
            println!("{}", dictionary::render(&result.entry, color, width));
            let cache_status = if !use_cache {
                "未用缓存"
            } else if result.cached {
                "缓存命中"
            } else {
                "新生成"
            };
            let status = format!(
                "◈ AI 生成（非权威） · {} · {cache_status} · {:.1}s",
                result.model,
                started.elapsed().as_secs_f64()
            );
            eprintln!("{}", style::dim(&status, style::stderr_color()));
            Ok(())
        }
        Err(error) => {
            let remaining = timeout.saturating_sub(started.elapsed());
            if remaining < std::time::Duration::from_secs(1) {
                return Err(PoryError::DictionaryTimeout(timeout.as_secs()));
            }
            style::eprintln_warn(&format!(
                "AI 词条不可用，降级为普通翻译（仅翻译，非词条）：{error}"
            ));
            run_translation(cli, cfg, term.to_string(), false, Some(remaining)).await
        }
    }
}

async fn with_progress<F: Future>(label: &str, future: F) -> F::Output {
    let fut = future;
    tokio::pin!(fut);
    let mut ticker = tokio::time::interval_at(
        tokio::time::Instant::now() + progress::FIRST_FRAME,
        progress::FRAME,
    );
    let start = std::time::Instant::now();
    let mut frame = 0usize;
    let mut drawn = false;

    loop {
        tokio::select! {
            output = &mut fut => {
                if drawn {
                    progress::clear();
                }
                return output;
            }
            _ = ticker.tick() => {
                progress::draw_for(label, frame, start.elapsed());
                frame += 1;
                drawn = true;
            }
        }
    }
}

async fn translate_with_progress(translator: &mut Translator, job: &TranslateJob) -> Report {
    with_progress(progress::TRANSLATION_LABEL, translator.run(job)).await
}

fn try_set_mode(cli: &Cli) -> Result<Option<(Mode, std::path::PathBuf)>> {
    if cli.command.is_some() || cli.text.is_some() || !std::io::stdin().is_terminal() {
        return Ok(None);
    }
    let Some(name) = cli.backend.as_deref() else {
        return Ok(None);
    };
    if cli.target.is_some()
        || cli.from.is_some()
        || cli.plain
        || cli.no_cache
        || cli.refresh
        || cli.timeout.is_some()
    {
        return Ok(None);
    }

    let mode = parse_mode(name)?;
    let path = Config::set_mode(mode)?;
    Ok(Some((mode, path)))
}

fn parse_mode(name: &str) -> Result<Mode> {
    match name {
        "ai" => Ok(Mode::Ai),
        "traditional" => Ok(Mode::Traditional),
        other => Err(PoryError::Config(format!(
            "未知翻译模式 `{other}`。可用：ai / traditional"
        ))),
    }
}

fn parse_timeout_secs(value: &str) -> std::result::Result<u64, String> {
    let seconds = value
        .parse::<u64>()
        .map_err(|_| "timeout must be a positive integer".to_string())?;
    if (1..=86_400).contains(&seconds) {
        Ok(seconds)
    } else {
        Err("timeout must be between 1 and 86400 seconds".to_string())
    }
}

fn report_ai_candidates(candidates: &backend::ai::AiCandidates) {
    if !candidates.no_key.is_empty() {
        style::eprintln_warn(&format!(
            "AI 提供商未填 api_key，已跳过：{}",
            candidates.no_key.join("、")
        ));
    }
    for (name, why) in &candidates.skipped {
        style::eprintln_warn(&format!("跳过后端 `{name}`：{why}"));
    }
}

fn build_mode_chain(cfg: &Config, mode: Mode) -> Result<Vec<Box<dyn Backend>>> {
    let mut chain: Vec<Box<dyn Backend>> = Vec::new();
    let mut skipped: Vec<(String, String)> = Vec::new();
    let mut ai_ready = 0usize;

    match mode {
        Mode::Ai => {
            let candidates = backend::ai::configured(cfg);
            ai_ready = candidates.models.len();
            report_ai_candidates(&candidates);
            chain.extend(
                candidates
                    .models
                    .into_iter()
                    .map(|ai| Box::new(ai) as Box<dyn Backend>),
            );

            for name in &cfg.traditional.order {
                if chain.iter().any(|backend| backend.name() == name) {
                    continue;
                }
                match backend::build_traditional(name, cfg) {
                    Ok(backend) => chain.push(backend),
                    Err(error) => skipped.push((name.clone(), error.to_string())),
                }
            }
        }
        Mode::Traditional => {
            for name in &cfg.traditional.order {
                if chain.iter().any(|backend| backend.name() == name) {
                    continue;
                }
                match backend::build_traditional(name, cfg) {
                    Ok(backend) => chain.push(backend),
                    Err(error) => skipped.push((name.clone(), error.to_string())),
                }
            }
        }
    }

    for (name, why) in &skipped {
        style::eprintln_warn(&format!("跳过后端 `{name}`：{why}"));
    }

    if chain.is_empty() {
        return Err(PoryError::Config(match mode {
            Mode::Ai => "没有可用的翻译后端（AI 提供商与传统后端都不可用）".into(),
            Mode::Traditional => format!(
                "传统后端列表没有可用项。可用：{}",
                TRADITIONAL_KNOWN.join(" / ")
            ),
        }));
    }

    if mode == Mode::Ai && ai_ready == 0 {
        style::eprintln_warn("没有可用的 AI 提供商，本次将直接使用传统机翻。");
        eprintln!("  打开配置文件，按 [ai] 段注释填一个提供商（含 api_key）即可用上 AI 翻译。");
    }

    Ok(chain)
}

fn resolve_swap(cfg: &Config, from: &Lang, to: &Lang, target_given: bool) -> Option<Lang> {
    if !from.is_auto() || target_given || cfg.secondary.trim().is_empty() {
        return None;
    }

    match Lang::parse(&cfg.secondary) {
        Ok(alt) if alt != *to => Some(alt),
        Ok(_) => None,
        Err(e) => {
            style::eprintln_warn(&format!("配置里的 secondary 无效，已关闭互翻：{e}"));
            None
        }
    }
}

const USAGE_HINT: &str = "没有可翻译的内容。用法：\n  \
     pory \"要翻译的文本\"\n  \
     echo \"文本\" | pory -t ja\n\
     查看全部用法：pory --help";

fn resolve_input(cli_text: Option<String>) -> Result<String> {
    if let Some(t) = cli_text {
        if t.trim().is_empty() {
            return Err(PoryError::Input(USAGE_HINT.into()));
        }
        return Ok(t);
    }

    if std::io::stdin().is_terminal() {
        return Err(PoryError::Input(USAGE_HINT.into()));
    }

    let mut buf = String::new();
    if std::io::stdin().read_to_string(&mut buf).is_ok() && !buf.trim().is_empty() {
        return Ok(buf);
    }

    Err(PoryError::Input(USAGE_HINT.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use config::ProviderConfig;

    #[test]
    fn dict_短语必须作为单个参数传入() {
        let cli = Cli::try_parse_from(["pory", "dict", "break the ice"]).unwrap();
        match cli.command {
            Some(Command::Dict { term }) => assert_eq!(term, "break the ice"),
            _ => panic!("应解析为词典子命令"),
        }
        assert!(Cli::try_parse_from(["pory", "dict", "break", "the", "ice"]).is_err());
    }

    #[tokio::test]
    async fn dict_拒绝翻译专用选项() {
        let cfg = Config::default();
        for args in [
            vec!["pory", "--plain", "dict", "hello"],
            vec!["pory", "-b", "traditional", "dict", "hello"],
        ] {
            let cli = Cli::try_parse_from(args).unwrap();
            let term = match cli.command.as_ref() {
                Some(Command::Dict { term }) => term,
                _ => panic!("应解析为词典子命令"),
            };
            assert!(run_dictionary(&cli, &cfg, term)
                .await
                .unwrap_err()
                .to_string()
                .contains("不适用于词典查词"));
        }
        assert!(Cli::try_parse_from(["pory", "dict", "hello", "--plain"]).is_err());
        assert!(Cli::try_parse_from(["pory", "dict", "hello", "-b", "traditional"]).is_err());
    }

    fn 配置(second: &str) -> Config {
        Config {
            secondary: second.to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn auto_且未指定目标时启用互翻() {
        let cfg = 配置("en");
        let from = Lang::parse("auto").unwrap();
        let to = Lang::parse(&cfg.primary).unwrap();
        assert_eq!(
            resolve_swap(&cfg, &from, &to, false),
            Some(Lang::parse("en").unwrap())
        );
    }

    #[test]
    fn 显式指定目标时不换方向() {
        let cfg = 配置("en");
        let from = Lang::parse("auto").unwrap();
        let to = Lang::parse("zh").unwrap();
        assert_eq!(resolve_swap(&cfg, &from, &to, true), None);
    }

    #[test]
    fn 显式指定源语言时不换方向() {
        let cfg = 配置("en");
        let from = Lang::parse("ja").unwrap();
        let to = Lang::parse("zh").unwrap();
        assert_eq!(resolve_swap(&cfg, &from, &to, false), None);
    }

    #[test]
    fn second_留空则关闭互翻() {
        let cfg = 配置("   ");
        let from = Lang::parse("auto").unwrap();
        let to = Lang::parse("zh").unwrap();
        assert_eq!(resolve_swap(&cfg, &from, &to, false), None);
    }

    #[test]
    fn second_与第一语言相同时关闭互翻() {
        let cfg = 配置("zh-CN");
        let from = Lang::parse("auto").unwrap();
        let to = Lang::parse("zh").unwrap();
        assert_eq!(resolve_swap(&cfg, &from, &to, false), None);
    }

    #[test]
    fn second_不合法时只关闭互翻不中断() {
        let cfg = 配置("klingon");
        let from = Lang::parse("auto").unwrap();
        let to = Lang::parse("zh").unwrap();
        assert_eq!(resolve_swap(&cfg, &from, &to, false), None);
    }

    fn 配置_ai(order: &[&str]) -> Config {
        let mut cfg = Config::default();
        cfg.ai.order = order.iter().map(|s| s.to_string()).collect();
        cfg
    }

    fn 加提供商(cfg: &mut Config, name: &str, models: &[&str]) {
        cfg.ai.providers.insert(
            name.to_string(),
            ProviderConfig {
                base_url: "https://example.com/v4".to_string(),
                api_key: "test-key".to_string(),
                models: models.iter().map(|s| s.to_string()).collect(),
                thinking: false,
            },
        );
    }

    #[test]
    fn ai_提供商全缺_key_时链落传统() {
        let cfg = 配置_ai(&["zhipu"]);
        assert!(cfg.ai.providers.is_empty(), "本测试的前提是没配提供商");

        let chain = build_mode_chain(&cfg, Mode::Ai).expect("传统兜底可用，不该报错");
        assert!(
            chain.iter().all(|b| !b.name().starts_with("zhipu")),
            "缺 Key 的不进链"
        );
        assert_eq!(chain[0].name(), "msedge", "传统默认序的第一位");
        assert_eq!(chain.len(), 4, "传统四家全在");
    }

    #[test]
    fn ai_可用时链首为实例_传统随后() {
        let mut cfg = 配置_ai(&["zhipu"]);
        加提供商(&mut cfg, "zhipu", &["glm-4.7-flash"]);

        let chain = build_mode_chain(&cfg, Mode::Ai).unwrap();
        assert_eq!(chain[0].name(), "zhipu:glm-4.7-flash");
        assert_eq!(
            chain.iter().map(|b| b.name()).collect::<Vec<_>>(),
            vec![
                "zhipu:glm-4.7-flash",
                "msedge",
                "transmart",
                "mymemory",
                "google"
            ]
        );
    }

    #[test]
    fn 一个提供商多个模型按序展开() {
        let mut cfg = 配置_ai(&["zhipu", "siliconflow"]);
        加提供商(&mut cfg, "zhipu", &["glm-4.7-flash", "glm-4.5-flash"]);
        加提供商(&mut cfg, "siliconflow", &["THUDM/glm-4-9b-chat"]);

        let chain = build_mode_chain(&cfg, Mode::Ai).unwrap();
        assert_eq!(
            chain.iter().map(|b| b.name()).take(3).collect::<Vec<_>>(),
            vec![
                "zhipu:glm-4.7-flash",
                "zhipu:glm-4.5-flash",
                "siliconflow:THUDM/glm-4-9b-chat",
            ],
            "同提供商的备选模型先于下一家提供商"
        );
    }

    #[test]
    fn models_为空的提供商跳过() {
        let mut cfg = 配置_ai(&["empty", "zhipu"]);
        加提供商(&mut cfg, "empty", &[]);
        加提供商(&mut cfg, "zhipu", &["m"]);

        let chain = build_mode_chain(&cfg, Mode::Ai).unwrap();
        assert_eq!(chain[0].name(), "zhipu:m");
    }

    #[test]
    fn ai_order_重复提供商只展开一次() {
        let mut cfg = 配置_ai(&["zhipu", "zhipu"]);
        加提供商(&mut cfg, "zhipu", &["m"]);

        let chain = build_mode_chain(&cfg, Mode::Ai).unwrap();
        assert_eq!(chain.iter().filter(|b| b.name() == "zhipu:m").count(), 1);
    }

    #[test]
    fn order_提到未配置的提供商时跳过() {
        let mut cfg = 配置_ai(&["ghost", "zhipu"]);
        加提供商(&mut cfg, "zhipu", &["m"]);

        let chain = build_mode_chain(&cfg, Mode::Ai).unwrap();
        assert_eq!(chain[0].name(), "zhipu:m", "ghost 被跳过，zhipu 顶上");
    }

    #[test]
    fn provider_名字非法时跳过() {
        let cfg = 配置_ai(&["ZHIPU"]);
        let chain = build_mode_chain(&cfg, Mode::Ai).unwrap();
        assert!(chain.iter().all(|b| !b.name().contains("ZHIPU")));
        assert_eq!(chain[0].name(), "msedge");
    }

    #[test]
    fn traditional_模式不碰_ai() {
        let mut cfg = 配置_ai(&["zhipu"]);
        加提供商(&mut cfg, "zhipu", &["m"]);

        let chain = build_mode_chain(&cfg, Mode::Traditional).unwrap();
        assert_eq!(
            chain.iter().map(|b| b.name()).collect::<Vec<_>>(),
            vec!["msedge", "transmart", "mymemory", "google"]
        );
    }

    #[test]
    fn traditional_链全错名时报错() {
        let mut cfg = Config::default();
        cfg.traditional.order = vec!["foo".to_string()];

        let msg = match build_mode_chain(&cfg, Mode::Traditional) {
            Ok(_) => panic!("链为空，应当报错"),
            Err(e) => e.to_string(),
        };
        assert!(
            msg.contains("传统后端"),
            "应指明是传统列表的问题，实际：{msg}"
        );
    }

    #[test]
    fn traditional_链自动去重() {
        let mut cfg = Config::default();
        cfg.traditional.order = vec![
            "msedge".to_string(),
            "msedge".to_string(),
            "transmart".to_string(),
        ];

        let chain = build_mode_chain(&cfg, Mode::Traditional).unwrap();
        assert_eq!(
            chain.iter().map(|b| b.name()).collect::<Vec<_>>(),
            vec!["msedge", "transmart"]
        );
    }

    #[test]
    fn parse_mode_只认两个值() {
        assert_eq!(parse_mode("ai").unwrap(), Mode::Ai);
        assert_eq!(parse_mode("traditional").unwrap(), Mode::Traditional);
        assert!(parse_mode("mymemory").is_err());
        assert!(parse_mode("").is_err());
    }
}

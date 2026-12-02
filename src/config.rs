use crate::error::{PoryError, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Ai,
    Traditional,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub mode: Mode,

    #[serde(alias = "target")]
    pub primary: String,

    pub secondary: String,

    pub source: String,

    pub cache: bool,

    pub mymemory_email: Option<String>,

    pub google_endpoint: Option<String>,

    pub ai: AiSection,

    pub traditional: TraditionalSection,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AiSection {
    pub order: Vec<String>,

    #[serde(flatten)]
    pub providers: HashMap<String, ProviderConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ProviderConfig {
    pub base_url: String,
    pub api_key: String,
    pub models: Vec<String>,
    pub thinking: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TraditionalSection {
    pub order: Vec<String>,
}

pub const TRADITIONAL_KNOWN: [&str; 4] = ["msedge", "transmart", "mymemory", "google"];

pub fn is_valid_provider_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

impl Default for Config {
    fn default() -> Self {
        Self {
            mode: Mode::Ai,
            primary: "zh".to_string(),
            secondary: "en".to_string(),
            source: "auto".to_string(),
            cache: true,
            mymemory_email: None,
            google_endpoint: None,
            ai: AiSection::default(),
            traditional: TraditionalSection::default(),
        }
    }
}

impl Default for ProviderConfig {
    fn default() -> Self {
        Self {
            base_url: "https://open.bigmodel.cn/api/paas/v4".to_string(),
            api_key: String::new(),
            models: vec!["glm-4.7-flash".to_string()],
            thinking: false,
        }
    }
}

impl Default for TraditionalSection {
    fn default() -> Self {
        Self {
            order: TRADITIONAL_KNOWN.iter().map(|s| s.to_string()).collect(),
        }
    }
}

impl Config {
    pub fn path() -> Result<PathBuf> {
        let dirs = directories::ProjectDirs::from("", "", "pory")
            .ok_or_else(|| PoryError::Config("无法定位用户配置目录".into()))?;
        Ok(dirs.config_dir().join("config.toml"))
    }

    pub fn load() -> Self {
        let Ok(path) = Self::path() else {
            return Self::default();
        };

        if !path.exists() {
            return Self::default();
        }

        match std::fs::read_to_string(&path) {
            Ok(content) => match toml::from_str::<Config>(&content) {
                Ok(cfg) => cfg,
                Err(e) => {
                    crate::style::eprintln_warn(&format!("配置文件解析失败，改用默认配置：{e}"));
                    Self::default()
                }
            },
            Err(e) => {
                crate::style::eprintln_warn(&format!("配置文件读取失败，改用默认配置：{e}"));
                Self::default()
            }
        }
    }

    pub fn template() -> String {
        r#"# pory 配置文件
# 位置：~/.config/pory/config.toml（Linux/macOS）
#       %APPDATA%\pory\config.toml（Windows）

# 翻译模式：ai | traditional
#   ai          —— 大模型翻译，懂上下文、质量最好；提供商需填 api_key
#   traditional —— 免 Key 机翻（微软 / 腾讯 / MyMemory / Google），永远可用
# 默认 ai：AI 提供商全部未配置或失败时，自动落回 traditional 兜底，
# 不会让工具罢工 —— 兜底发生时脚注里看得见（变琥珀色）。
mode = "ai"

# ── AI 提供商（OpenAI 兼容协议，可配多个）──
# order 决定提供商的尝试顺序；没填 api_key 的自动跳过。
# 一个提供商（URL + Key）可配多个模型（models 列表）：
# 同提供商的主力模型挂了，先试它的备选模型，再轮到下一家提供商。
# 提供商名字限小写字母 / 数字 / 连字符（会进缓存键和脚注）。
#
# thinking（默认 false）：只有设置为 true 才启用模型思考。
# 默认请求显式发送 enable_thinking=false，避免跟随服务商默认开启慢思考。
# 实测（硅基流动 2026-09-21）：Qwen3-8B 关思考后 22.9s → 1.4s；
# 翻译专用模型（Hunyuan-MT）不认识该参数但会安全忽略。
#
# 免费档速查（2026-09 核实，政策易变，以各家控制台为准）：
#   智谱 GLM    https://open.bigmodel.cn/api/paas/v4    glm-4.7-flash（永久免费，限 1 并发）
#   硅基流动    https://api.siliconflow.cn/v1           THUDM/glm-4-9b-chat（9B 以下永久免费）
#   DeepSeek   https://api.deepseek.com/v1             deepseek-chat（付费）
#   本地 Ollama http://localhost:11434/v1               模型名随意（免 Key）
[ai]
order = []

# 示例：智谱（注册 open.bigmodel.cn 即得免费 Key）
# [ai.zhipu]
# base_url = "https://open.bigmodel.cn/api/paas/v4"
# api_key = ""
# models = ["glm-4.7-flash", "glm-4.5-flash"]

# 示例：硅基流动（注册 cloud.siliconflow.cn，9B 以下模型免费）
# [ai.siliconflow]
# base_url = "https://api.siliconflow.cn/v1"
# api_key = ""
# models = ["tencent/Hunyuan-MT-7B", "Qwen/Qwen3-8B"]
# thinking = true           # 需要时按提供商开启

# ── 传统机翻（免 Key，永远可用）──
# order 同时决定 mode=traditional 时的链顺序，和 mode=ai 时的兜底顺序。
#   msedge    微软 Edge 翻译端点：质量最好、国内直连（非官方接口，无稳定性承诺）
#   transmart 腾讯交互翻译：快、国内直连（非官方接口，无稳定性承诺）
#   mymemory  老牌免费 MT：1000 次/天（填 mymemory_email 可提额）
#   google    质量好但国内需代理，有 429 风控
[traditional]
order = ["msedge", "transmart", "mymemory", "google"]

# 第一语言（你的母语）：不指定 -t 时翻译成它
primary = "zh"

# 第二语言：与第一语言互翻。
# auto 模式（既不写 -f、也不写 -t）下，若检测出原文已经是第一语言，
# 就自动改译成第二语言 —— 避免「中文翻中文」这种没有意义的请求。
# 留空 "" 表示关闭互翻：原文已是第一语言时原样返回，不做二次请求。
secondary = "en"

# 默认源语言，auto 表示自动检测
source = "auto"

# 是否使用翻译结果和 AI 词条缓存（默认 true）。
# 设为 false 等价于每次调用都带上 --no-cache：既不读也不写缓存。
# 适合不想在磁盘留结果，或需要每次真实请求的场景。
cache = true

# ── 零散设置 ──
# MyMemory：填一个邮箱能提高每日免费额度（官方推荐）
# mymemory_email = "you@example.com"
# Google：国内可填自己搭的反代地址（Cloudflare Worker 等）
# google_endpoint = "https://your-worker.workers.dev/translate_a/single"
"#
        .to_string()
    }

    pub fn save() -> Result<PathBuf> {
        let path = Self::path()?;

        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                PoryError::Config(format!("无法创建配置目录 {}：{e}", parent.display()))
            })?;
        }

        if path.exists() {
            return Err(PoryError::Config(format!(
                "配置文件已存在：{}（未覆盖）",
                path.display()
            )));
        }

        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }

        let mut file = options.open(&path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                PoryError::Config(format!("配置文件已存在：{}（未覆盖）", path.display()))
            } else {
                PoryError::Config(format!("写入配置失败 {}：{e}", path.display()))
            }
        })?;
        file.write_all(Self::template().as_bytes())
            .map_err(|e| PoryError::Config(format!("写入配置失败 {}：{e}", path.display())))?;

        Ok(path)
    }

    pub fn set_mode(mode: Mode) -> Result<PathBuf> {
        let path = Self::path()?;

        if !path.exists() {
            Self::save()?;
        }

        let content = std::fs::read_to_string(&path)
            .map_err(|e| PoryError::Config(format!("读取配置失败 {}：{e}", path.display())))?;

        let updated = replace_top_level(&content, "mode", mode_marker(mode));
        restrict_config_permissions(&path)?;

        std::fs::write(&path, updated)
            .map_err(|e| PoryError::Config(format!("写入配置失败 {}：{e}", path.display())))?;

        Ok(path)
    }
}

#[cfg(unix)]
fn restrict_config_permissions(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let mut permissions = std::fs::metadata(path)
        .map_err(|e| PoryError::Config(format!("读取配置文件权限失败 {}：{e}", path.display())))?
        .permissions();
    permissions.set_mode(0o600);
    std::fs::set_permissions(path, permissions)
        .map_err(|e| PoryError::Config(format!("收紧配置文件权限失败 {}：{e}", path.display())))
}

#[cfg(not(unix))]
fn restrict_config_permissions(_path: &Path) -> Result<()> {
    Ok(())
}

fn mode_marker(mode: Mode) -> &'static str {
    match mode {
        Mode::Ai => "ai",
        Mode::Traditional => "traditional",
    }
}

impl std::fmt::Display for Mode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(mode_marker(*self))
    }
}

fn replace_top_level(content: &str, key: &str, value: &str) -> String {
    let new_line = format!("{key} = \"{value}\"");
    let mut out = String::with_capacity(content.len() + new_line.len() + 1);
    let mut replaced = false;
    let mut in_section = false;

    for line in content.lines() {
        let trimmed = line.trim_start();

        if trimmed.starts_with('[') {
            if !replaced {
                out.push_str(&new_line);
                out.push('\n');
                replaced = true;
            }
            in_section = true;
        }

        if !in_section && !replaced && is_key_line(trimmed, key) {
            out.push_str(&new_line);
            out.push('\n');
            replaced = true;
            continue;
        }

        out.push_str(line);
        out.push('\n');
    }

    if !replaced {
        out.push_str(&new_line);
        out.push('\n');
    }

    out
}

fn is_key_line(trimmed: &str, key: &str) -> bool {
    if trimmed.starts_with('#') {
        return false;
    }
    match trimmed.split_once('=') {
        Some((k, _)) => k.trim() == key,
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 替换顶层字段且保留注释() {
        let src = "# 说明\nmode = \"ai\"\n# 另一行\nsource = \"auto\"\n";
        let out = replace_top_level(src, "mode", "traditional");
        assert!(out.contains("mode = \"traditional\""));
        assert!(out.contains("# 说明"));
        assert!(out.contains("# 另一行"));
        assert!(out.contains("source = \"auto\""));
        assert!(!out.contains("mode = \"ai\"\n# 另一行"));
    }

    #[test]
    fn 不动段内的同名字段() {
        let src = "source = \"auto\"\n\n[ai]\nmode = \"别动我\"\n";
        let out = replace_top_level(src, "mode", "traditional");

        assert!(out.contains("mode = \"别动我\""));
        assert!(out.contains("mode = \"traditional\""));
        assert!(
            out.find("mode = \"traditional\"").unwrap() < out.find("[ai]").unwrap(),
            "新行必须插在段标记之前"
        );
    }

    #[test]
    fn 注释掉的字段不算数() {
        let src = "# mode = \"注释里的\"\nsource = \"auto\"\n";
        let out = replace_top_level(src, "mode", "traditional");
        assert!(out.contains("# mode = \"注释里的\""));
        assert!(out.trim_end().ends_with("mode = \"traditional\""));
    }

    #[test]
    fn 名字相近的字段不受影响() {
        let src = "my_mode = \"x\"\nmode = \"ai\"\n";
        let out = replace_top_level(src, "mode", "traditional");
        assert!(out.contains("my_mode = \"x\""));
        assert!(!out.contains("mode = \"ai\""));
    }

    #[test]
    fn 没有段时追加到末尾() {
        let out = replace_top_level("source = \"auto\"\n", "mode", "traditional");
        assert!(out.contains("source = \"auto\""));
        assert!(out.trim_end().ends_with("mode = \"traditional\""));
    }

    #[test]
    fn 在真实模板上替换后仍是合法配置() {
        let out = replace_top_level(&Config::template(), "mode", "traditional");
        let cfg: Config = toml::from_str(&out).expect("替换后应仍能解析");
        assert_eq!(cfg.mode, Mode::Traditional);
        assert!(out.contains("免费档速查"));
        assert!(out.contains("第一语言"));
    }

    #[test]
    fn 默认值符合定稿() {
        let cfg = Config::default();
        assert_eq!(cfg.mode, Mode::Ai);
        assert!(cfg.ai.order.is_empty());
        assert_eq!(
            cfg.traditional.order,
            vec!["msedge", "transmart", "mymemory", "google"]
        );
    }

    #[test]
    fn flatten_收集_ai_提供商() {
        let src = r#"
mode = "ai"
[ai]
order = ["zhipu"]
[ai.zhipu]
base_url = "https://open.bigmodel.cn/api/paas/v4"
models = ["glm-4.7-flash", "glm-4.5-flash"]
api_key = "k"
thinking = false
"#;
        let cfg: Config = toml::from_str(src).expect("应能解析");
        assert_eq!(cfg.ai.order, vec!["zhipu"]);
        assert_eq!(cfg.ai.providers.len(), 1);
        let p = cfg.ai.providers.get("zhipu").expect("应有 zhipu");
        assert_eq!(p.models, vec!["glm-4.7-flash", "glm-4.5-flash"]);
        assert_eq!(p.base_url, "https://open.bigmodel.cn/api/paas/v4");
        assert!(!p.thinking);
    }

    #[test]
    fn thinking_缺省为关闭() {
        let src = r#"
[ai.zhipu]
base_url = "https://x/v4"
models = ["m"]
api_key = "k"
"#;
        let cfg: Config = toml::from_str(src).unwrap();
        assert!(!cfg.ai.providers.get("zhipu").unwrap().thinking);
    }

    #[test]
    fn thinking_可由配置显式开启() {
        let src = r#"
[ai.zhipu]
base_url = "https://x/v4"
models = ["m"]
api_key = "k"
thinking = true
"#;
        let cfg: Config = toml::from_str(src).unwrap();
        assert!(cfg.ai.providers.get("zhipu").unwrap().thinking);
    }

    #[test]
    fn ai_段缺_order_不炸() {
        let src = r#"
[ai.zhipu]
base_url = "https://x/v4"
models = ["m"]
api_key = "k"
"#;
        let cfg: Config = toml::from_str(src).expect("应能解析");
        assert!(cfg.ai.order.is_empty());
        assert_eq!(cfg.ai.providers.len(), 1);
    }

    #[test]
    fn mode_只认两个值() {
        let cfg: Config = toml::from_str("mode = \"ai\"").unwrap();
        assert_eq!(cfg.mode, Mode::Ai);
        let cfg: Config = toml::from_str("mode = \"traditional\"").unwrap();
        assert_eq!(cfg.mode, Mode::Traditional);
        assert!(toml::from_str::<Config>("mode = \"mymemory\"").is_err());
        assert!(toml::from_str::<Config>("mode = \"AI_MODE\"").is_err());
    }

    #[test]
    fn provider_名字白名单() {
        assert!(is_valid_provider_name("zhipu"));
        assert!(is_valid_provider_name("glm-free"));
        assert!(is_valid_provider_name("a1"));
        assert!(!is_valid_provider_name(""));
        assert!(!is_valid_provider_name("Zhipu"));
        assert!(!is_valid_provider_name("有中文"));
        assert!(!is_valid_provider_name("with space"));
        assert!(!is_valid_provider_name("col:on"));
    }

    #[test]
    fn mode_序列化形态() {
        assert_eq!(mode_marker(Mode::Ai), "ai");
        assert_eq!(mode_marker(Mode::Traditional), "traditional");
        let cfg: Config = toml::from_str("mode = \"traditional\"").unwrap();
        assert_eq!(cfg.mode, Mode::Traditional);
    }
}

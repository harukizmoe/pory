
use crate::error::{PoryError, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lang(String);

const SUPPORTED: &[(&str, &str)] = &[
    ("zh", "zh-CN"),
    ("zh-cn", "zh-CN"),
    ("zh-tw", "zh-TW"),
    ("en", "en"),
    ("ja", "ja"),
    ("ko", "ko"),
    ("fr", "fr"),
    ("de", "de"),
    ("es", "es"),
    ("ru", "ru"),
    ("it", "it"),
    ("pt", "pt"),
    ("ar", "ar"),
    ("th", "th"),
    ("vi", "vi"),
];

pub fn aliases() -> Vec<&'static str> {
    SUPPORTED.iter().map(|(a, _)| *a).collect()
}

impl Lang {
    pub fn parse(input: &str) -> Result<Self> {
        let lower = input.trim().to_lowercase();

        if lower == "auto" {
            return Ok(Lang("auto".to_string()));
        }

        for (alias, canonical) in SUPPORTED {
            if *alias == lower {
                return Ok(Lang(canonical.to_string()));
            }
        }

        Err(PoryError::Input(format!(
            "不支持的语种 `{input}`。可用的有：{}",
            SUPPORTED
                .iter()
                .map(|(a, _)| *a)
                .collect::<Vec<_>>()
                .join(", ")
        )))
    }

    pub fn is_auto(&self) -> bool {
        self.0 == "auto"
    }

    pub fn code(&self) -> &str {
        &self.0
    }

    pub fn to_mymemory(&self) -> String {
        self.0.split('-').next().unwrap_or(&self.0).to_lowercase()
    }

    pub fn to_microsoft(&self) -> String {
        match self.0.as_str() {
            "zh-CN" => "zh-Hans".to_string(),
            "zh-TW" => "zh-Hant".to_string(),
            other => other.to_string(),
        }
    }

    pub fn to_name(&self) -> &str {
        match self.0.as_str() {
            "zh-CN" => "简体中文",
            "zh-TW" => "繁体中文",
            "en" => "英语",
            "ja" => "日语",
            "ko" => "韩语",
            "fr" => "法语",
            "de" => "德语",
            "es" => "西班牙语",
            "ru" => "俄语",
            "it" => "意大利语",
            "pt" => "葡萄牙语",
            "ar" => "阿拉伯语",
            "th" => "泰语",
            "vi" => "越南语",
            "auto" => "自动检测",
            other => other,
        }
    }
}

impl std::fmt::Display for Lang {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 识别常见语种() {
        assert_eq!(Lang::parse("zh").unwrap().code(), "zh-CN");
        assert_eq!(Lang::parse("ZH-CN").unwrap().code(), "zh-CN");
        assert_eq!(Lang::parse(" ja ").unwrap().code(), "ja");
    }

    #[test]
    fn auto_是合法值() {
        let l = Lang::parse("auto").unwrap();
        assert!(l.is_auto());
    }

    #[test]
    fn 拒绝不支持的语种() {
        assert!(Lang::parse("klingon").is_err());
    }

    #[test]
    fn 转成_mymemory_格式时砍掉区域码() {
        assert_eq!(Lang::parse("zh-CN").unwrap().to_mymemory(), "zh");
        assert_eq!(Lang::parse("ja").unwrap().to_mymemory(), "ja");
    }

    #[test]
    fn 转成_microsoft_格式时换简繁写法() {
        assert_eq!(Lang::parse("zh-CN").unwrap().to_microsoft(), "zh-Hans");
        assert_eq!(Lang::parse("zh-TW").unwrap().to_microsoft(), "zh-Hant");
        assert_eq!(Lang::parse("ja").unwrap().to_microsoft(), "ja");
        assert_eq!(Lang::parse("en").unwrap().to_microsoft(), "en");
    }
}


use crate::error::{PoryError, Result};
use std::path::Path;

pub fn run() -> Result<()> {
    for line in crate::shell::remove_integration()? {
        println!("{line}");
    }

    match crate::cache::Cache::clear() {
        Ok(Some(p)) => println!("✓ 已清空缓存：{}", p.display()),
        Ok(None) => println!("· 缓存本来就是空的"),
        Err(e) => println!("⚠ 缓存清理失败（已跳过）：{e}"),
    }

    let path = crate::config::Config::path()?;
    if !path.exists() {
        println!("· 没有配置文件");
    } else if confirm_delete(&path)? {
        std::fs::remove_file(&path)
            .map_err(|e| PoryError::Config(format!("删除 {} 失败：{e}", path.display())))?;
        if let Some(dir) = path.parent() {
            let _ = std::fs::remove_dir(dir);
        }
        println!("✓ 已删除配置文件：{}", path.display());
    } else {
        println!("· 保留配置文件：{}", path.display());
    }

    println!();
    println!("完成。二进制本身没有被删除：");
    println!("  由 cargo 装的：cargo uninstall pory");
    println!("  其他方式装的：删掉你在 PATH 里放的那个 pory 文件即可");
    println!("  （用 --print 自己放到别处的补全脚本，pory 不知道位置，也需要你自己删）");

    Ok(())
}

fn confirm_delete(path: &Path) -> Result<bool> {
    use std::io::{IsTerminal, Write};

    if !std::io::stdin().is_terminal() {
        println!("（当前不是交互终端，配置文件按「保留」处理）");
        return Ok(false);
    }

    print!(
        "? 也删除配置文件 {}？填过的 api_key 与设置会一起丢失 [y/N] ",
        path.display()
    );
    let _ = std::io::stdout().flush();

    let mut line = String::new();
    if std::io::stdin().read_line(&mut line).is_err() {
        return Ok(false);
    }
    Ok(is_yes(&line))
}

fn is_yes(input: &str) -> bool {
    matches!(input.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 只有_y_算同意() {
        assert!(is_yes("y"));
        assert!(is_yes("Y"));
        assert!(is_yes(" yes \n"));
        assert!(is_yes("YES"));
        assert!(!is_yes(""));
        assert!(!is_yes("\n"));
        assert!(!is_yes("n"));
        assert!(!is_yes("no"));
        assert!(!is_yes("yeah"));
        assert!(!is_yes("1"));
    }
}

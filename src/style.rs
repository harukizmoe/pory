use owo_colors::OwoColorize;
use std::io::IsTerminal;

pub fn color_enabled(tty: bool) -> bool {
    tty && std::env::var_os("NO_COLOR").is_none()
        && !matches!(std::env::var("TERM").as_deref(), Ok("dumb"))
}

pub fn stdout_color() -> bool {
    color_enabled(std::io::stdout().is_terminal())
}

pub fn stderr_color() -> bool {
    color_enabled(std::io::stderr().is_terminal())
}

pub fn dim(text: &str, color: bool) -> String {
    if color {
        text.dimmed().to_string()
    } else {
        text.to_string()
    }
}

pub fn eprintln_err(message: &str) {
    let line = format!("✗ {message}");
    if stderr_color() {
        eprintln!("{}", line.red());
    } else {
        eprintln!("{line}");
    }
}

pub fn eprintln_warn(message: &str) {
    let line = format!("⚠ {message}");
    if stderr_color() {
        eprintln!("{}", line.yellow());
    } else {
        eprintln!("{line}");
    }
}

pub fn println_ok(message: &str) {
    let line = format!("✓ {message}");
    if stdout_color() {
        println!("{}", line.green());
    } else {
        println!("{line}");
    }
}

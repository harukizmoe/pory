use owo_colors::OwoColorize;
use std::io::IsTerminal;
use std::time::Duration;

pub const FRAME: Duration = Duration::from_millis(80);

pub const FIRST_FRAME: Duration = Duration::from_millis(150);

const SPIN: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

pub const TRANSLATION_LABEL: &str = "正在翻译";

pub fn enabled() -> bool {
    crate::style::color_enabled(std::io::stderr().is_terminal())
}

#[cfg(test)]
fn peak(frame: usize) -> isize {
    peak_for(frame, TRANSLATION_LABEL.chars().count())
}

fn peak_for(frame: usize, text_len: usize) -> isize {
    let span = text_len + 2;
    (frame / 2 % span) as isize - 1
}

#[cfg(test)]
pub fn frame_text(frame: usize, elapsed: Duration) -> String {
    frame_text_for(TRANSLATION_LABEL, frame, elapsed)
}

pub fn frame_text_for(label: &str, frame: usize, elapsed: Duration) -> String {
    let cells: Vec<char> = label.chars().collect();
    let head = peak_for(frame, cells.len());

    let mut body = String::new();
    for (i, ch) in cells.iter().enumerate() {
        let lit = ch.to_string();
        body.push_str(&match (i as isize - head).abs() {
            0 => lit.bright_cyan().to_string(),
            1 => lit.cyan().to_string(),
            _ => lit.dimmed().to_string(),
        });
    }

    format!(
        "{} {} {}",
        SPIN[frame % SPIN.len()].to_string().bright_cyan(),
        body,
        format!("{:.1}s", elapsed.as_secs_f32()).dimmed(),
    )
}

pub fn draw_for(label: &str, frame: usize, elapsed: Duration) {
    eprint!("\r\x1b[2K{}", frame_text_for(label, frame, elapsed));
}

pub fn clear() {
    eprint!("\r\x1b[2K");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip_ansi(s: &str) -> String {
        let mut out = String::new();
        let mut in_esc = false;
        for ch in s.chars() {
            if in_esc {
                if ch.is_ascii_alphabetic() {
                    in_esc = false;
                }
            } else if ch == '\x1b' {
                in_esc = true;
            } else {
                out.push(ch);
            }
        }
        out
    }

    #[test]
    fn 查词动画使用调用方文案且保持帧宽() {
        let label = "正在查词";
        let span = (label.chars().count() + 2) * 2 + SPIN.len();
        let frames: Vec<String> = (0..span)
            .map(|frame| strip_ansi(&frame_text_for(label, frame, Duration::from_millis(1234))))
            .collect();

        assert!(frames[0].starts_with("⠋ 正在查词"));
        assert!(frames[0].ends_with("1.2s"));
        assert!(frames
            .iter()
            .all(|frame| frame.chars().count() == frames[0].chars().count()));
    }

    #[test]
    fn 每帧可见宽度一致() {
        let span = (TRANSLATION_LABEL.chars().count() + 2) * 2 + SPIN.len();
        let widths: Vec<usize> = (0..span)
            .map(|f| {
                strip_ansi(&frame_text(f, Duration::from_millis(1234)))
                    .chars()
                    .count()
            })
            .collect();
        assert!(
            widths.iter().all(|w| *w == widths[0]),
            "各帧宽度应当一致，实际：{widths:?}"
        );
    }

    #[test]
    fn 旋转字形逐帧变化() {
        let first: String = (0..SPIN.len())
            .map(|f| strip_ansi(&frame_text(f, Duration::ZERO)))
            .map(|s| s.chars().next().unwrap())
            .collect();
        assert_eq!(first, "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏");
    }

    #[test]
    fn 秒数来自实测耗时() {
        let a = strip_ansi(&frame_text(0, Duration::from_millis(1234)));
        let b = strip_ansi(&frame_text(0, Duration::from_millis(9876)));
        assert!(a.starts_with("⠋ 正在翻译"), "实际：{a}");
        assert!(a.ends_with("1.2s"), "实际：{a}");
        assert!(b.ends_with("9.9s"), "实际：{b}");
    }

    #[test]
    fn 微光带扫过每一个字() {
        let span = TRANSLATION_LABEL.chars().count() + 2;
        let mut seen = vec![false; TRANSLATION_LABEL.chars().count()];
        for f in 0..span * 2 {
            let p = peak(f);
            if p >= 0 && (p as usize) < seen.len() {
                seen[p as usize] = true;
            }
        }
        assert!(seen.iter().all(|s| *s), "有字没被光扫到：{seen:?}");
    }

    #[test]
    fn 光带单向推进() {
        let span = TRANSLATION_LABEL.chars().count() + 2;
        let seq: Vec<isize> = (0..span).map(|f| peak(f * 2)).collect();
        assert!(
            seq.windows(2).all(|w| w[1] > w[0]),
            "波峰应当单调前进：{seq:?}"
        );
    }
}

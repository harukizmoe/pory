pub(crate) fn terminal_width() -> Option<usize> {
    terminal_size::terminal_size().map(|(width, _)| width.0 as usize)
}

pub(crate) fn display_width(text: &str) -> usize {
    text.chars().map(char_width).sum()
}

pub(crate) fn wrap_text(text: &str, first: usize, rest: usize) -> Vec<String> {
    let mut tokens: Vec<String> = Vec::new();
    let mut word = String::new();

    for ch in text.chars() {
        if ch.is_whitespace() || char_width(ch) == 2 {
            if !word.is_empty() {
                tokens.push(std::mem::take(&mut word));
            }
            tokens.push(ch.to_string());
        } else {
            word.push(ch);
        }
    }
    if !word.is_empty() {
        tokens.push(word);
    }

    let mut lines = Vec::new();
    let mut current = String::new();
    let mut width = 0usize;
    let mut limit = first.max(1);

    for token in tokens {
        let token_width = display_width(&token);

        if token.chars().all(char::is_whitespace) {
            if current.is_empty() {
                continue;
            }
            current.push_str(&token);
            width += token_width;
            continue;
        }

        if width + token_width > limit && !current.trim().is_empty() {
            if is_closing_punctuation(&token) {
                if let Some(previous) = current.pop() {
                    if !current.trim().is_empty() {
                        lines.push(current.trim_end().to_string());
                    }
                    current.clear();
                    current.push(previous);
                    width = char_width(previous);
                    limit = rest.max(1);
                }
            } else {
                lines.push(current.trim_end().to_string());
                current.clear();
                width = 0;
                limit = rest.max(1);
            }
        }

        current.push_str(&token);
        width += token_width;
    }

    if !current.trim().is_empty() {
        lines.push(current.trim_end().to_string());
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

pub(crate) fn char_width(ch: char) -> usize {
    let code = ch as u32;
    let wide = (0x1100..=0x115F).contains(&code)
        || (0x2E80..=0xA4CF).contains(&code)
        || (0xAC00..=0xD7A3).contains(&code)
        || (0xF900..=0xFAFF).contains(&code)
        || (0xFE30..=0xFE4F).contains(&code)
        || (0xFF00..=0xFF60).contains(&code)
        || (0xFFE0..=0xFFE6).contains(&code)
        || (0x1F300..=0x1FAFF).contains(&code);
    if wide {
        2
    } else {
        1
    }
}

fn is_closing_punctuation(token: &str) -> bool {
    matches!(
        token.chars().next(),
        Some(
            '。' | '，'
                | '、'
                | '；'
                | '：'
                | '！'
                | '？'
                | '）'
                | '】'
                | '》'
                | '」'
                | '』'
                | '”'
                | '’'
        )
    )
}

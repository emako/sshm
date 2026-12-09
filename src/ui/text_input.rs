use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use crate::ui::styles::{MUTED_COLOR, PRIMARY_COLOR};

/// Lightweight single-line text input model tailored for TUI forms and search.
#[derive(Debug, Clone)]
pub struct TextInput {
    value: String,
    cursor: usize, // char index (0..=chars.count())
    placeholder: String,
    char_limit: usize,
    focused: bool,
    read_only: bool,
}

impl TextInput {
    pub fn new() -> Self {
        Self {
            value: String::new(),
            cursor: 0,
            placeholder: String::new(),
            char_limit: 0,
            focused: false,
            read_only: false,
        }
    }

    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn with_char_limit(mut self, limit: usize) -> Self {
        self.char_limit = limit;
        self
    }

    pub fn with_value(mut self, value: impl Into<String>) -> Self {
        self.set_value(value);
        self
    }

    pub fn with_read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn placeholder(&self) -> &str {
        &self.placeholder
    }

    pub fn set_placeholder(&mut self, placeholder: impl Into<String>) {
        self.placeholder = placeholder.into();
    }

    pub fn set_value(&mut self, value: impl Into<String>) {
        let mut s = value.into();
        if self.char_limit > 0 && s.chars().count() > self.char_limit {
            s = s.chars().take(self.char_limit).collect();
        }
        self.cursor = s.chars().count();
        self.value = s;
    }

    pub fn clear(&mut self) {
        self.value.clear();
        self.cursor = 0;
    }

    pub fn focus(&mut self) {
        self.focused = true;
    }

    pub fn blur(&mut self) {
        self.focused = false;
    }

    pub fn is_focused(&self) -> bool {
        self.focused
    }

    fn byte_index(&self, char_idx: usize) -> usize {
        self.value
            .char_indices()
            .nth(char_idx)
            .map(|(idx, _)| idx)
            .unwrap_or(self.value.len())
    }

    /// Processes a keyboard event. Returns `true` if the value changed.
    pub fn handle_key(&mut self, key: KeyEvent) -> bool {
        if !self.focused || self.read_only {
            return false;
        }
        let char_count = self.value.chars().count();

        match (key.code, key.modifiers) {
            (KeyCode::Left, _) => {
                self.cursor = self.cursor.saturating_sub(1);
                false
            }
            (KeyCode::Right, _) => {
                if self.cursor < char_count {
                    self.cursor += 1;
                }
                false
            }
            (KeyCode::Home, _) | (KeyCode::Char('a'), KeyModifiers::CONTROL) => {
                self.cursor = 0;
                false
            }
            (KeyCode::End, _) | (KeyCode::Char('e'), KeyModifiers::CONTROL) => {
                self.cursor = char_count;
                false
            }
            (KeyCode::Backspace, _) => {
                if self.cursor > 0 {
                    let start = self.byte_index(self.cursor - 1);
                    let end = self.byte_index(self.cursor);
                    self.value.replace_range(start..end, "");
                    self.cursor -= 1;
                    true
                } else {
                    false
                }
            }
            (KeyCode::Delete, _) => {
                if self.cursor < char_count {
                    let start = self.byte_index(self.cursor);
                    let end = self.byte_index(self.cursor + 1);
                    self.value.replace_range(start..end, "");
                    true
                } else {
                    false
                }
            }
            (KeyCode::Char('u'), KeyModifiers::CONTROL) => {
                if self.cursor > 0 {
                    let end = self.byte_index(self.cursor);
                    self.value.replace_range(0..end, "");
                    self.cursor = 0;
                    true
                } else {
                    false
                }
            }
            (KeyCode::Char('w'), KeyModifiers::CONTROL) => {
                if self.cursor > 0 {
                    let chars: Vec<char> = self.value.chars().collect();
                    let mut new_pos = self.cursor;
                    while new_pos > 0 && chars[new_pos - 1].is_whitespace() {
                        new_pos -= 1;
                    }
                    while new_pos > 0 && !chars[new_pos - 1].is_whitespace() {
                        new_pos -= 1;
                    }
                    let start = self.byte_index(new_pos);
                    let end = self.byte_index(self.cursor);
                    self.value.replace_range(start..end, "");
                    self.cursor = new_pos;
                    true
                } else {
                    false
                }
            }
            (KeyCode::Char(c), mods) if !mods.contains(KeyModifiers::CONTROL) && !mods.contains(KeyModifiers::ALT) => {
                if self.char_limit > 0 && char_count >= self.char_limit {
                    return false;
                }
                let idx = self.byte_index(self.cursor);
                self.value.insert(idx, c);
                self.cursor += 1;
                true
            }
            _ => false,
        }
    }

    /// Renders this input as a styled `Line` with cursor indicator when focused.
    pub fn render_line(&self, prefix: &str) -> Line<'static> {
        let mut spans: Vec<Span<'static>> = Vec::new();
        if !prefix.is_empty() {
            spans.push(Span::styled(
                prefix.to_string(),
                if self.focused {
                    Style::default().fg(PRIMARY_COLOR).add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(MUTED_COLOR)
                },
            ));
        }

        if self.value.is_empty() {
            if self.focused && !self.read_only {
                spans.push(Span::styled(
                    " ",
                    Style::default().fg(Color::Black).bg(PRIMARY_COLOR),
                ));
            }
            if !self.placeholder.is_empty() {
                spans.push(Span::styled(
                    self.placeholder.clone(),
                    Style::default().fg(MUTED_COLOR),
                ));
            }
            return Line::from(spans);
        }

        if !self.focused || self.read_only {
            spans.push(Span::raw(self.value.clone()));
            return Line::from(spans);
        }

        let chars: Vec<char> = self.value.chars().collect();
        let before: String = chars[..self.cursor].iter().collect();
        if !before.is_empty() {
            spans.push(Span::raw(before));
        }

        if self.cursor < chars.len() {
            let cur = chars[self.cursor].to_string();
            spans.push(Span::styled(
                cur,
                Style::default().fg(Color::Black).bg(PRIMARY_COLOR),
            ));
            let after: String = chars[self.cursor + 1..].iter().collect();
            if !after.is_empty() {
                spans.push(Span::raw(after));
            }
        } else {
            spans.push(Span::styled(
                " ",
                Style::default().fg(Color::Black).bg(PRIMARY_COLOR),
            ));
        }

        Line::from(spans)
    }
}

impl Default for TextInput {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_text_input_editing() {
        let mut input = TextInput::new().with_char_limit(10);
        input.focus();

        for ch in "hello".chars() {
            assert!(input.handle_key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE)));
        }
        assert_eq!(input.value(), "hello");

        input.handle_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        input.handle_key(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE));
        assert_eq!(input.value(), "helo");

        input.handle_key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE));
        assert_eq!(input.value(), "hello");
    }
}

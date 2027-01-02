//! The local name is separate from the look. Changing clothes, sharing an
//! outfit and replaying a run should never carry a player's name with them.

use super::GameSession;
use crate::controls::MenuActions;

pub(crate) const LIMIT: usize = 16;
const LETTERS: &[u8; 40] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ.'-_0123456789";
const TOOLS: [&str; 5] = ["Aa", "Space", "Erase", "Cancel", "Save"];

#[derive(Clone, Copy)]
pub(crate) enum Key {
    Type(char),
    Case,
    Erase,
    Cancel,
    Save,
}

pub(crate) fn clean(text: &str) -> String {
    let mut name = Editor::new("");
    name.insert(text);
    name.draft.trim_end().to_owned()
}

pub(crate) struct Editor {
    pub friend: bool,
    pub draft: String,
    pub cursor: usize,
    upper: bool,
    /// The key that opened the editor may still be in this frame's text events.
    pub fresh: bool,
    /// Finish only after this frame's keyboard and pointer events arrive.
    pub finish: Option<Key>,
}

impl Editor {
    pub fn new(name: &str) -> Self {
        Self {
            friend: false,
            draft: name.to_owned(),
            cursor: 0,
            upper: name.is_empty(),
            fresh: true,
            finish: None,
        }
    }

    pub fn friend(name: &str) -> Self {
        Self {
            friend: true,
            ..Self::new(name)
        }
    }

    pub fn insert(&mut self, text: &str) {
        let mut len = self.draft.chars().count();
        for c in text.chars() {
            if len == LIMIT || matches!(c, '\n' | '\r') {
                break;
            }
            let space = c == ' ' && !self.draft.is_empty() && !self.draft.ends_with(' ');
            let accent =
                ('\u{300}'..='\u{36f}').contains(&c) && self.draft.ends_with(char::is_alphabetic);
            if c.is_alphanumeric() || ".'-_’".contains(c) || space || accent {
                self.draft.push(c);
                self.upper = space || c == '-';
                len += 1;
            }
        }
    }

    pub fn erase(&mut self) {
        self.draft.pop();
        self.upper = self.draft.is_empty() || self.draft.ends_with([' ', '-']);
    }

    pub fn button(&self, at: usize) -> (String, Key) {
        if let Some(&letter) = LETTERS.get(at) {
            let c = if self.upper {
                letter
            } else {
                letter.to_ascii_lowercase()
            } as char;
            return (c.to_string(), Key::Type(c));
        }
        let tool = at - LETTERS.len();
        let key = [
            Key::Case,
            Key::Type(' '),
            Key::Erase,
            Key::Cancel,
            Key::Save,
        ][tool];
        (TOOLS[tool].into(), key)
    }

    fn navigate(&mut self, actions: MenuActions) -> Option<Key> {
        if actions.back {
            return Some(Key::Cancel);
        }
        if actions.action_y {
            return Some(Key::Save);
        }
        if actions.action_x || actions.backspace {
            return Some(Key::Erase);
        }
        if actions.confirm {
            return Some(self.button(self.cursor).1);
        }
        // The bottom row has five keys, each as wide as two letters.
        let row = self.cursor / 10;
        let col = self.cursor % 10 * if row == 4 { 2 } else { 1 };
        let row = (row + 5 + usize::from(actions.down) - usize::from(actions.up)) % 5;
        let width = if row == 4 { 2 } else { 1 };
        let step = (usize::from(actions.right) + 10 - usize::from(actions.left)) * width;
        self.cursor = row * 10 + (col + step) % 10 / width;
        None
    }
}

impl GameSession {
    pub(crate) fn name_input(&mut self, actions: MenuActions) {
        if let Some(editor) = &mut self.name_editor
            && let Some(key) = editor.navigate(actions)
        {
            match key {
                Key::Save | Key::Cancel => editor.finish = Some(key),
                _ => self.name_key(key),
            }
        }
    }

    pub(crate) fn name_key(&mut self, key: Key) {
        let Some(editor) = &mut self.name_editor else {
            return;
        };
        match key {
            Key::Type(c) => editor.insert(c.encode_utf8(&mut [0; 4])),
            Key::Case => editor.upper = !editor.upper,
            Key::Erase => editor.erase(),
            Key::Cancel => self.name_editor = None,
            Key::Save => {
                let chosen = editor.draft.trim_end();
                if editor.friend {
                    if let Some(peer) = &mut self.lobby.friend {
                        peer.name = chosen.into();
                    }
                } else if chosen != self.settings.run.skier_name {
                    self.settings.run.skier_name = chosen.into();
                    self.settings_dirty = true;
                }
                self.name_editor = None;
            }
        }
    }
}

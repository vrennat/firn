//! Editing an invite never opens a connection. Only Join does that.
use super::*;

pub(crate) const HEX: &[u8; 16] = b"0123456789abcdef";

impl Lobby {
    pub(crate) fn enter_invite(&mut self, input: &str, paste: bool) {
        let Some(code) = &mut self.invite_entry else {
            return;
        };
        let text = input.trim();
        if paste {
            code.clear();
            self.cursor = None;
            self.focus = 0;
            if Way::internet_join(text).is_err() {
                self.error = Some("That paste wasn’t a 32-character code.".into());
                return;
            }
        } else if text.is_empty() || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
            return;
        }
        let start = self.cursor.unwrap_or(code.len());
        let end = start.saturating_add(text.len());
        if end > 32 {
            return;
        }
        code.replace_range(start..end.min(code.len()), &text.to_ascii_lowercase());
        self.error = None;
        if code.len() == 32 {
            self.cursor = None;
            self.focus = 0;
        } else {
            self.cursor = Some(end);
        }
    }

    pub(super) fn erase_digit(&mut self) {
        let Some(code) = &mut self.invite_entry else {
            return;
        };
        let at = self.cursor.unwrap_or(code.len());
        if at > 0 {
            code.remove(at - 1);
            self.cursor = Some(at - 1);
        }
    }

    pub(super) fn invite_keys(&mut self, a: MenuActions) -> Option<Action> {
        let cursor = self.cursor.as_mut()?;
        let len = self.invite_entry.as_ref()?.len();
        if a.code_group < 0 {
            *cursor = cursor.saturating_sub(1) / 4 * 4;
        } else if a.code_group > 0 {
            *cursor = ((*cursor / 4 + 1) * 4).min(len);
        } else if a.confirm {
            return Some(Action::Key(HEX[self.focus] as char));
        } else if a.left || a.right {
            self.focus = self.focus / 4 * 4 + (self.focus + if a.left { 3 } else { 1 }) % 4;
        } else if a.up || a.down {
            self.focus = (self.focus + if a.up { 12 } else { 4 }) % 16;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bumpers_move_in_fours_and_a_correction_preserves_the_other_groups() {
        let mut lobby = Lobby {
            invite_entry: Some(String::new()),
            ..Default::default()
        };
        let bump = |l: &mut Lobby, code_group| {
            assert_eq!(
                l.invite_keys(MenuActions {
                    code_group,
                    ..Default::default()
                }),
                None
            );
        };
        lobby.enter_invite("123456789abc", false);
        bump(&mut lobby, -1);
        assert_eq!(lobby.cursor, Some(8));
        bump(&mut lobby, -1);
        lobby.enter_invite("de", false);
        assert_eq!(lobby.invite_entry.as_deref(), Some("1234de789abc"));
        bump(&mut lobby, 1);
        assert_eq!(lobby.cursor, Some(8));
        bump(&mut lobby, 1);
        bump(&mut lobby, 1);
        assert_eq!(lobby.cursor, Some(12));
        lobby.erase_digit();
        assert_eq!(lobby.invite_entry.as_deref(), Some("1234de789ab"));
    }
}

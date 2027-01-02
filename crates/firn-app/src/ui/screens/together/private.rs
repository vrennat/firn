//! The private group has a separate entrance from the public mountain.
use super::*;

pub(super) fn grouped(code: &str) -> String {
    let mut shown = String::new();
    for (i, c) in code.chars().enumerate() {
        if i == 16 {
            shown.push('\n');
        } else if i != 0 && i % 4 == 0 {
            shown.push_str("  ");
        }
        shown.push(c.to_ascii_uppercase());
    }
    shown
}

struct Panel<'a> {
    p: egui::Painter,
    t: &'a UiTheme,
    origin: Pos2,
    s: f32,
}

impl<'a> Panel<'a> {
    fn new(ctx: &egui::Context, t: &'a UiTheme, g: &GameSession, scale: f32) -> Self {
        let room = ctx.content_rect();
        let s = scale.min(room.height() / 605.).min(room.width() / 1010.);
        let (panel, p) = paint_left_scrim(ctx, "group", 463. * s);
        let origin = panel.min + vec2(50. - t.slide_offset(g.transition_t, 1.), 0.) * s;
        Self { p, t, origin, s }
    }

    fn text(&self, y: f32, value: &str, size: f32, color: Color32) {
        let font = if size < 0. {
            FontId::monospace(-size * self.s)
        } else {
            FontId::proportional(size * self.s)
        };
        let text = self.p.layout(value.to_owned(), font, color, 398. * self.s);
        self.p
            .galley(self.origin + vec2(0., y) * self.s, text, color);
    }

    fn header(&self, tag: &str, title: &str, help: &str) {
        self.text(52., tag, -15., self.t.accent());
        self.text(88., title, 37., self.t.text_primary());
        self.text(145., help, 18., self.t.text_muted());
    }

    fn choices(&self, g: &mut GameSession, top: f32, pitch: f32) -> UiCommand {
        let menu = g.friends_menu();
        let mut focus = g.lobby.focus.min(menu.len() - 1);
        let mut command = UiCommand::None;
        let s = self.s;
        let pos = self.origin + vec2(-18., top) * s;
        let size = vec2(416., pitch * menu.len() as f32) * s;
        egui::Area::new(egui::Id::unique("private_choices"))
            .fade_in(false)
            .fixed_pos(pos)
            .default_size(size)
            .show(self.p.ctx(), |ui| {
                command = menu_list(ui, self.t, &menu, &mut focus, size, pitch * s, s * 1.24);
            });
        g.lobby.focus = focus;
        command
    }
}

pub(super) fn draw(
    ctx: &egui::Context,
    t: &UiTheme,
    g: &mut GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let panel = Panel::new(ctx, t, g, scale);
    let mut command;
    let back;
    if g.lobby.page == Page::Mismatch {
        panel.header(
            "PRIVATE GROUP",
            "Different versions",
            "You need the same build of Firn.",
        );
        panel.text(
            204.,
            crate::version::SCREEN_LABEL.as_str(),
            -20.,
            t.accent(),
        );
        panel.text(
            248.,
            "Compare this with your friend’s title screen, then get a fresh invite.",
            18.,
            t.text_muted(),
        );
        command = panel.choices(g, 343., 80.);
        back = "Main menu";
    } else if g.lobby.rejoining() {
        panel.header(
            "PRIVATE GROUP",
            "Rejoining…",
            "Firn is trying again automatically.",
        );
        command = panel.choices(g, 224., 74.);
        back = "Main menu";
    } else if g.lobby.group_guest() {
        let ready = g.lobby.host_ready();
        panel.header(
            "PRIVATE GROUP    /    GUEST",
            if ready { "You’re in" } else { "Joining…" },
            if ready && g.lobby.waiting() {
                "Stay here to start when your friend does."
            } else if ready {
                "Follow your friend when they’re skiing."
            } else {
                g.company.as_ref().unwrap().line.as_str()
            },
        );
        if ready {
            panel.text(194., &g.group_detail(), 18., t.accent());
        }
        command = panel.choices(g, 236., 72.);
        back = "Main menu";
    } else if let Some(code) = g.lobby.host_invite() {
        let failed = g.lobby.error.is_some() && !g.lobby.copied;
        let title = if failed {
            "Couldn't copy"
        } else if g.lobby.copied {
            "Invite copied"
        } else {
            "Your invite"
        };
        panel.header(
            "PRIVATE GROUP    /    HOST",
            title,
            if failed {
                "Read the code to your friend privately."
            } else {
                "Send it to one friend in a private message."
            },
        );
        let top = if g.lobby.show_code {
            panel.text(193., &grouped(code), -21., t.accent());
            264.
        } else {
            panel.text(
                190.,
                &format!("Invite ends in {}", code[28..].to_ascii_uppercase()),
                -18.,
                t.accent(),
            );
            232.
        };
        command = panel.choices(g, top, (460. - top) / 4.);
        if command == UiCommand::None && ctx.input(|i| i.events.contains(&egui::Event::Copy)) {
            command = UiCommand::Together(Action::CopyInvite);
        }
        panel.text(469.,"Start now or wait. An empty spot lasts up to\n15 minutes. The group lasts up to 1 hour.",17.,t.text_muted());
        back = "Main menu";
    } else if g.lobby.group_active() {
        panel.header(
            "PRIVATE GROUP    /    HOST",
            "Your group",
            &g.company.as_ref().unwrap().line,
        );
        command = panel.choices(g, 215., 78.);
        back = "Main menu";
    } else {
        panel.header(
            "SKI TOGETHER",
            "Private group",
            "Change mountains on the main menu.",
        );
        command = panel.choices(g, 196., 83.);
        if let Some(message) = &g.lobby.error {
            panel.text(460., message, 17., t.accent_alert());
        } else {
            panel.text(
                470.,
                "Cloudflare relays online play for up to 1 hour.",
                16.,
                t.text_muted(),
            );
        }
        back = "Back";
    }
    let bar = action_bar(
        ctx,
        t,
        device,
        g.pad_style(),
        &[
            (PromptGlyph::Confirm, "Select", UiCommand::None),
            (PromptGlyph::Back, back, UiCommand::Back),
        ],
        panel.s,
    );
    if bar == UiCommand::None { command } else { bar }
}

pub(super) fn join(
    ctx: &egui::Context,
    t: &UiTheme,
    g: &mut GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    ctx.input(|input| {
        for event in &input.events {
            match event {
                egui::Event::Paste(text) => g.lobby.enter_invite(text, true),
                egui::Event::Text(text) => g.lobby.enter_invite(text, false),
                _ => {}
            }
        }
    });
    let panel = Panel::new(ctx, t, g, scale);
    let tag = "PRIVATE GROUP    /    JOIN";
    let code = g.lobby.invite_entry.as_deref().unwrap();
    let mut actions = Vec::new();
    let command;
    if let Some(cursor) = g.lobby.cursor {
        panel.header(
            tag,
            "Type the code",
            "Use the 32 characters your friend sent.",
        );
        let mut visible = grouped(code);
        let offset = cursor + cursor / 4 * 2 - usize::from(cursor >= 16);
        if cursor == code.len() {
            visible = grouped(&format!("{code}_"));
        } else {
            visible.insert(offset, '|');
        }
        panel.text(187., &visible, -20., t.accent());
        panel.p.text(
            panel.origin + vec2(378., 190.) * panel.s,
            Align2::RIGHT_TOP,
            format!("{} / 32", code.len()),
            FontId::monospace(15. * panel.s),
            t.text_muted(),
        );
        command = panel.keys(g);
        panel.text(
            480.,
            if device == InputDevice::Gamepad {
                "Bumpers move between groups of four."
            } else {
                "Type 0–9 and A–F. Backspace erases."
            },
            17.,
            t.text_muted(),
        );
        actions.push((PromptGlyph::Confirm, "Type", UiCommand::None));
        actions.push((
            PromptGlyph::ActionX,
            "Erase",
            UiCommand::Together(Action::Erase),
        ));
    } else if code.len() == 32 {
        panel.header(
            tag,
            "Invite ready",
            "Check the last four against the message.",
        );
        panel.text(
            198.,
            &format!("Ends in {}", code[28..].to_ascii_uppercase()),
            -20.,
            t.accent(),
        );
        command = panel.choices(g, 248., 86.);
        panel.text(
            469.,
            "Cloudflare relays play for up to 1 hour.",
            17.,
            t.text_muted(),
        );
        actions.push((PromptGlyph::Confirm, "Select", UiCommand::None));
    } else {
        if let Some(error) = &g.lobby.error {
            panel.header(
                tag,
                if g.lobby.page == Page::Retry {
                    "Couldn’t join"
                } else {
                    "Check the code"
                },
                error,
            );
            panel.text(
                461.,
                "If it expired, ask for a new invite.",
                17.,
                t.text_muted(),
            );
        } else {
            panel.header(
                tag,
                "Join a friend",
                "Get the code from your friend’s message.",
            );
            panel.text(
                442.,
                "You’ll confirm before joining.\nCloudflare relays play for up to 1 hour.",
                17.,
                t.text_muted(),
            );
        }
        command = panel.choices(g, 231., 84.);
        actions.push((PromptGlyph::Confirm, "Select", UiCommand::None));
    }
    actions.push((PromptGlyph::Back, "Back", UiCommand::Back));
    let bar = action_bar(ctx, t, device, g.pad_style(), &actions, panel.s);
    if bar == UiCommand::None { command } else { bar }
}

impl Panel<'_> {
    fn keys(&self, g: &mut GameSession) -> UiCommand {
        use crate::game::lobby::HEX;
        let s = self.s;
        let mut command = UiCommand::None;
        egui::Area::new(egui::Id::unique("invite_keys"))
            .fade_in(false)
            .fixed_pos(self.origin + vec2(0., 252.) * s)
            .default_size(vec2(384., 212.) * s)
            .show(self.p.ctx(), |ui| {
                ui.spacing_mut().item_spacing = vec2(9., 7.) * s;
                let moved = pointer_moved(ui);
                for (row, keys) in HEX.as_chunks::<4>().0.iter().enumerate() {
                    ui.horizontal(|ui| {
                        for (column, &digit) in keys.iter().enumerate() {
                            let i = row * 4 + column;
                            let response = action_button(
                                ui,
                                self.t,
                                vec2(86., 45.) * s,
                                &(digit as char).to_ascii_uppercase().to_string(),
                                i == g.lobby.focus,
                                s,
                            );
                            if moved && response.hovered() || response.clicked() {
                                g.lobby.focus = i;
                            }
                            if response.clicked() {
                                command = UiCommand::Together(Action::Key(digit as char));
                            }
                        }
                    });
                }
            });
        command
    }
}

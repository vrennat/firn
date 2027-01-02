//! Export is always an explicit local action, independent of sharing.
use super::*;
use crate::ui::prompts::paint_prompt_bar_over;

pub(super) fn draw(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &mut GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let screen = ctx.content_rect();
    let s = scale.min(screen.width() / 708.).min(screen.height() / 520.);
    let card = Rect::from_center_size(screen.center() - vec2(0., 22. * s), vec2(608., 356.) * s);
    let pad = session.pad_style();
    let a = session.archive.as_mut().unwrap();
    egui::Area::new(egui::Id::unique("local_reports"))
        .order(egui::Order::Tooltip).fade_in(false).fixed_pos(screen.min)
        .show(ctx,|ui|{
            ui.allocate_rect(screen,egui::Sense::click_and_drag());
            let p=ui.painter().clone();
            p.rect_filled(screen,0.,theme.scrim());
            p.rect_filled(card,10.,theme.panel_solid());
            let at=|x,y| card.min+vec2(x,y)*s;
            let text=|x,y,align,label:&str,pt,ink| p.text(at(x,y),align,label,FontId::proportional(pt*s),ink);
            text(28.,34.,Align2::LEFT_CENTER,"Save a bug report",26.,theme.text_primary());
            text(580.,34.,Align2::RIGHT_CENTER,"Local copy",15.,theme.accent());
            let body=p.layout("Save the game version, settings, frame times and errors without names, messages or pictures. Saving sends nothing and leaves sharing unchanged.".into(),FontId::proportional(16.*s),theme.text_muted(),552.*s);
            p.galley(at(28.,61.),body,theme.text_muted());
            let moved=pointer_moved(ui);
            let enabled=!a.busy() && a.has_log();
            let mut picked=None;
            for (i,(label,value)) in [("Session",a.session()),("Include last run",if a.include {"Yes"} else {"No"}.into())].into_iter().enumerate(){
                let y=142.+i as f32*52.;
                let area=Rect::from_center_size(at(304.,y),vec2(564.,46.)*s);
                let resp=ui.scope_builder(egui::UiBuilder::new().max_rect(area),|ui|{
                    choice_row(ui,theme,area.size(),enabled && a.focus==i,s)
                }).inner;
                let ink=if enabled {theme.text_primary()} else {theme.text_muted()};
                text(36.,y,Align2::LEFT_CENTER,label,17.,ink);
                text(536.,y,Align2::RIGHT_CENTER,&value,16.,ink);
                if enabled {
                    text(562.,y,Align2::CENTER_CENTER,"›",25.,theme.accent());
                    if i==0 {text(234.,y,Align2::CENTER_CENTER,"‹",25.,theme.accent());}
                    if moved && resp.hovered(){a.focus=i;}
                    if resp.clicked_by(egui::PointerButton::Primary) {
                        let previous=i==0 && resp.interact_pointer_pos().is_some_and(|pos|pos.x < at(275.,0.).x);
                        picked=Some((i,previous));
                    }
                }
            }
            text(36.,245.,Align2::LEFT_CENTER,a.status(),15.,theme.text_muted());
            p.hline(at(28.,0.).x..=at(580.,0.).x,at(0.,268.).y,Stroke::new(1.,theme.outline()));
            for (i,label) in [(2,a.action()),(3,"Back")]{
                let area=Rect::from_min_size(at(if i==2{28.}else{310.},286.),vec2(270.,44.)*s);
                let resp=ui.scope_builder(egui::UiBuilder::new().max_rect(area),|ui|{
                    if i==2 && !enabled {ui.disable();}
                    action_button(ui,theme,area.size(),label,a.focus==i,s)
                }).inner;
                if moved && resp.hovered(){a.focus=i;}
                if resp.clicked_by(egui::PointerButton::Primary){picked=Some((i,false));}
            }
            paint_prompt_bar_over(&p,screen,theme,device,pad,&[(PromptGlyph::Navigate,"Choose"),(PromptGlyph::Confirm,"Select"),(PromptGlyph::Back,"Back")],s);
            if let Some((i,previous))=picked && !a.back {a.choose(i,previous);}
        });
    if a.back {
        UiCommand::Back
    } else {
        UiCommand::None
    }
}

#[cfg(test)]
#[path = "reports_tests.rs"]
mod tests;

use crate::egui;

/// Returns true for backwards and false for forwards, consuming the event.
pub fn consume(ctx: &egui::Context) -> Option<bool> {
    if ctx.text_edit_focused() { return None; }
    ctx.input_mut(|input| {
        let reverse = egui::Modifiers { shift: true, ..egui::Modifiers::CTRL };
        if input.modifiers.matches_exact(reverse) && input.consume_key(reverse, egui::Key::Tab) {
            Some(true)
        } else if input.modifiers.matches_exact(egui::Modifiers::CTRL)
            && input.consume_key(egui::Modifiers::CTRL, egui::Key::Tab) {
            Some(false)
        } else { None }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn check(modifiers: egui::Modifiers, expected: Option<bool>) {
        let ctx = egui::Context::default();
        let raw = egui::RawInput { events: vec![egui::Event::ModifiersChanged(modifiers), egui::Event::Key {
            key: egui::Key::Tab, physical_key: None, pressed: true, repeat: false, modifiers,
        }], ..Default::default() };
        let mut output = ctx.run_ui(raw, |ui| assert_eq!(consume(ui.ctx()), expected));
        output.textures_delta.clear();
    }
    #[test] fn shortcuts() {
        check(egui::Modifiers::CTRL, Some(false));
        check(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, Some(true));
        check(egui::Modifiers::NONE, None);
        check(egui::Modifiers::CTRL | egui::Modifiers::ALT, None);
    }
}

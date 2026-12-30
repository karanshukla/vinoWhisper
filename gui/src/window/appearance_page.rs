use super::*;

impl SettingsWindow {
    pub(super) fn appearance(&mut self, ui: &mut egui::Ui) -> bool {
        let mut mode = theme::ThemeMode::parse(&self.settings.theme);
        let changed = vino_ui::window::appearance_group(
            ui,
            &mut mode,
            &mut self.settings.system_title_bar,
            &mut self.app_title_bar,
            &mut self.settings.system_colors,
        );
        if changed {
            self.settings.theme = mode.as_str().into();
        }
        changed
    }
}

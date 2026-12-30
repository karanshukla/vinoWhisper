use super::*;

impl SettingsWindow {
    pub(super) fn general(&mut self, ui: &mut egui::Ui) -> bool {
        let [tray, updates] = widgets::columns(ui, |ui, column| match column {
            Column::Left => self.tray(ui),
            Column::Right => self.updates(ui),
        });
        tray | updates
    }

    fn updates(&mut self, ui: &mut egui::Ui) -> bool {
        vino_ui::about::updates_group(
            ui,
            &self.updater,
            &mut self.settings.update_reminders,
            &mut self.settings.auto_update,
        )
    }

    fn tray(&mut self, ui: &mut egui::Ui) -> bool {
        let mut changed = false;
        widgets::group_label(ui, "Tray");
        widgets::group(ui, |ui| {
            Row::new("Hide tray icon when idle").show(ui, |ui, named| {
                changed |= number(
                    ui,
                    named,
                    &mut self.settings.tray_idle_minutes,
                    0..=1440,
                    "min",
                    "Never",
                );
            });
        });
        changed
    }
}

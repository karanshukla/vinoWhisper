use super::*;

impl SettingsWindow {
    // Tray is on the left: a tiling desktop with no colours to offer draws no Window group.
    pub(super) fn general(&mut self, ui: &mut egui::Ui) -> bool {
        let [tray, window] = widgets::columns(ui, |ui, column| match column {
            Column::Left => {
                let tray = self.tray(ui);
                tray | self.updates(ui)
            }
            Column::Right => vino_ui::window::desktop_group(
                ui,
                &mut self.settings.system_title_bar,
                &mut self.app_title_bar,
                &mut self.settings.system_colors,
            ),
        });
        tray | window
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

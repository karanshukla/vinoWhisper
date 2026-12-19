use super::*;

impl SettingsWindow {
    pub(super) fn dictation(&mut self, ui: &mut egui::Ui) {
        widgets::columns(ui, |ui, column| match column {
            Column::Left => self.dictation_behaviour(ui),
            Column::Right => self.vocabulary(ui),
        });
    }

    fn dictation_behaviour(&mut self, ui: &mut egui::Ui) {
        widgets::group_label(ui, "Behaviour");
        widgets::group(ui, |ui| {
            Row::new("Pause media")
                .help("Pause playback while dictating and resume after.")
                .show(ui, |ui, _| {
                    self.settings_dirty |=
                        widgets::switch(ui, &mut self.settings.pause_media, "Pause media")
                            .changed();
                });
            Row::new("Space between dictations")
                .help("Add a leading space before back-to-back dictations.")
                .show(ui, |ui, _| {
                    self.settings_dirty |= widgets::switch(
                        ui,
                        &mut self.settings.smart_spacing,
                        "Space between dictations",
                    )
                    .changed();
                });
            Row::new("Keep typing access")
                .help("Keep the desktop typing session open between dictations.")
                .show(ui, |ui, named| {
                    self.settings_dirty |= number(
                        ui,
                        named,
                        &mut self.settings.typing_idle_minutes,
                        0..=1440,
                        "min",
                        "Always",
                    );
                });
        });
    }

    fn vocabulary(&mut self, ui: &mut egui::Ui) {
        widgets::group_label(ui, "Vocabulary");
        widgets::group(ui, |ui| self.vocabulary_rows(ui));
    }

    pub(super) fn vocabulary_rows(&mut self, ui: &mut egui::Ui) {
        let full = self.vocabulary.len() >= vocabulary::MAX_TERMS;
        let help = match &self.vocabulary_error {
            Some(error) => error.clone(),
            None => "Names and terms to recognise during dictation.".to_owned(),
        };
        let tone = if self.vocabulary_error.is_some() {
            Tone::Error
        } else {
            Tone::Neutral
        };
        let mut add = false;
        Row::new("Vocabulary")
            .help(&help)
            .tone(tone)
            .show(ui, |ui, _| {
                let enabled = !full && !self.new_term.trim().is_empty();
                add |= ui.add_enabled(enabled, Button::secondary("Add")).clicked();
                let field = ui.add_enabled(
                    !full,
                    widgets::field(&mut self.new_term, "Enter a name or term", 180.0),
                );
                field.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::TextInput, !full, "New term")
                });
                add |= field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            });
        if add {
            let added = vocabulary::add_to(&self.vocabulary_path, &self.new_term);
            self.after_vocabulary_change(added.map(|_| ()));
            self.new_term.clear();
        }
        let mut remove = None;
        for term in &self.vocabulary {
            Row::new(term).show(ui, |ui, _| {
                let button = ui.add(Button::ghost("Remove").small());
                button.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Remove {term}"))
                });
                if button.clicked() {
                    remove = Some(term.clone());
                }
            });
        }
        if let Some(term) = remove {
            let removed = vocabulary::remove_from(&self.vocabulary_path, &term);
            self.after_vocabulary_change(removed);
        }
    }

    pub(super) fn after_vocabulary_change(&mut self, result: std::io::Result<()>) {
        self.vocabulary_error = result
            .err()
            .map(|err| format!("Could not write {}: {err}", self.vocabulary_path.display()));
        self.vocabulary = vocabulary::load_from(&self.vocabulary_path);
    }
}

use super::*;

impl SettingsWindow {
    pub(super) fn speech(&mut self, ui: &mut egui::Ui) -> bool {
        if let Some(notice) = self.notice.clone() {
            if widgets::toast(ui.ctx(), Tone::Error, &notice) {
                self.notice = None;
            }
        } else if let Some(note) = self.speech_note.clone()
            && widgets::toast(ui.ctx(), Tone::Info, &note)
        {
            self.speech_note = None;
        }
        let [recognition, _] = widgets::columns(ui, |ui, column| match column {
            Column::Left => self.recognition(ui),
            Column::Right => {
                self.model_files(ui);
                false
            }
        });
        recognition
    }

    fn recognition(&mut self, ui: &mut egui::Ui) -> bool {
        let mut changed = false;
        widgets::group_label(ui, "Recognition");
        changed |= self.settle_prebuilt_deletes();
        let model = self.speech.model;
        let whisper_state = crate::lock(&self.whisper_model).clone();
        self.settle_whisper_delete(&whisper_state);
        let present = SpeechModel::ALL.map(|option| (option, self.installed(option)));
        let installed = |option: SpeechModel| present.contains(&(option, true));
        let multilingual = model != SpeechModel::Whisper || self.multilingual;
        widgets::group(ui, |ui| {
            Row::new("Speech model")
                .help(model_help(model, installed(model)))
                .tone(if installed(model) {
                    Tone::Neutral
                } else {
                    Tone::Warn
                })
                .show(ui, |ui, named| {
                    let before = self.speech.model;
                    let shown = widgets::combo(
                        ui,
                        "speech-model",
                        model_label(before).to_owned(),
                        COMBO_WIDTH,
                    )
                    .show_ui(ui, |ui| {
                        for option in SpeechModel::ALL {
                            let installed = installed(option);
                            let label = if installed {
                                model_label(option).to_owned()
                            } else {
                                format!("{} (not installed)", model_label(option))
                            };
                            ui.add_enabled_ui(installed, |ui| {
                                ui.selectable_value(&mut self.speech.model, option, label);
                            });
                        }
                    });
                    named(shown.response);
                    if self.speech.model != before {
                        let wanted = self.speech;
                        self.speech = self.speech.normalised();
                        self.speech_note = model_switch_note(wanted, self.speech);
                        changed = true;
                    }
                });
            Row::new("Language")
                .help(match model {
                    SpeechModel::Whisper if multilingual => "",
                    SpeechModel::Whisper => {
                        "Only English is installed. Run vinowhisper-setup --language auto for \
                         more languages."
                    }
                    SpeechModel::Canary => {
                        "Detect automatically translates any language into English; Canary does \
                         not need to know which. Pick a language to caption in it."
                    }
                    SpeechModel::Cohere => {
                        "Pick your language if you know it. Detection is less reliable on short \
                         phrases."
                    }
                })
                .show(ui, |ui, named| {
                    ui.add_enabled_ui(multilingual, |ui| {
                        if combo(
                            ui,
                            "language",
                            named,
                            &mut self.speech.language,
                            self.speech.model.languages(),
                            language_label,
                        ) {
                            self.speech = self.speech.normalised();
                            changed = true;
                        }
                    });
                });
            let foreign =
                multilingual && model.translates() && self.speech.language != Language::En;
            // (pinned by `window::tests::canary_offers_its_own_languages_and_detection_to_translate`)
            let locked = !model.detects_language() && self.speech.language == Language::Auto;
            if foreign {
                Row::new("Translate to English")
                    .help(if locked {
                        "Always on: Canary cannot caption in a language it is not told."
                    } else {
                        ""
                    })
                    .show(ui, |ui, _| {
                        ui.add_enabled_ui(!locked, |ui| {
                            let mut translate = self.speech.task == Task::Translate;
                            if widgets::switch(ui, &mut translate, "Translate to English").changed()
                            {
                                self.speech.task = if translate {
                                    Task::Translate
                                } else {
                                    Task::Transcribe
                                };
                                changed = true;
                            }
                        });
                    });
            }
            Row::new("Device")
                .help("Auto picks the best available hardware (NPU, then GPU, then CPU).")
                .show(ui, |ui, _| {
                    if segmented(
                        ui,
                        "Device",
                        &mut self.server.device,
                        &Device::ALL,
                        device_label,
                    ) {
                        self.server_dirty = true;
                    }
                });
        });
        changed
    }

    fn model_files(&mut self, ui: &mut egui::Ui) {
        let whisper_state = crate::lock(&self.whisper_model).clone();
        match &whisper_state.status {
            Some(Ok(status)) => self.whisper_rows(ui, status, &whisper_state),
            Some(Err(why)) => {
                widgets::group_label(ui, "Whisper small");
                widgets::group(ui, |ui| {
                    Row::new("Exported model")
                        .help(&format!(
                            "Could not check installed models: {why}. Run vinowhisper-setup to \
                             link the required command."
                        ))
                        .tone(Tone::Error)
                        .show(ui, |_, _| {});
                });
            }
            None => {}
        }
        for model in SpeechModel::PREBUILT {
            let tool = Tool::Speech(model);
            let state = crate::lock(&self.model_state(tool)).clone();
            if let Some(Ok(status)) = &state.status {
                self.model_rows(ui, tool, status, &state);
            }
        }
    }
}

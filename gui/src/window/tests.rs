use super::*;
use vino_ui::eframe::egui::accesskit::{Live, Role, Toggled};
use vino_ui::egui_kittest::Harness;
use vino_ui::egui_kittest::kittest::{NodeT, Queryable};

// `show` reads, writes and spawns nothing, and no test presses a button that runs the tray or
// vinowhisper-cleanup.
// The vocabulary is the last row on the Dictation page.
const TALL_ENOUGH_FOR_THE_LAST_ROW: f32 = 1000.0;
// At `WIDE`.
const FIRST_ZOOM_THAT_FOLDS_THE_SIDEBAR: f32 = 1.5;

const WHISPER: Speech = Speech {
    language: Language::En,
    task: Task::Transcribe,
    model: SpeechModel::Whisper,
};

struct Under {
    window: SettingsWindow,
    styled: bool,
    saved: Saved,
}

fn harness(page: Page, width: f32) -> Harness<'static, Under> {
    let mut window =
        SettingsWindow::with(Some(page), Settings::default(), WHISPER, Cleanup::default());
    window.multilingual = true;
    window.apps_data = std::env::temp_dir().join(format!(
        "vinowhisper-gui-test-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    window.model.lock().unwrap().status = Some(Ok(Status {
        label: "SmolLM3-3B".into(),
        download_bytes: 1_702_000_000,
        ..Status::default()
    }));
    *window.shortcuts.lock().unwrap() = Shortcuts::Bound {
        captions: "Meta+Alt+C".into(),
        dictate: "Meta+H".into(),
        configurable: true,
    };
    Harness::builder().with_size((width, 740.0)).build_ui_state(
        |ui, under: &mut Under| {
            let ctx = &ui.ctx().clone();
            // Fonts only bind at the next pass, and the bold family is not stock.
            if !under.styled {
                theme::apply(ctx);
                under.styled = true;
                ctx.request_repaint();
                return;
            }
            let saved = under.window.show(ui);
            under.saved.settings |= saved.settings;
            under.saved.speech |= saved.speech;
        },
        Under {
            window,
            styled: false,
            saved: Saved::default(),
        },
    )
}

const WIDE: f32 = 820.0;
const NARROW: f32 = 400.0;

#[test]
fn the_app_s_title_bar_has_the_window_buttons_and_the_title_once() {
    for width in [WIDE, NARROW] {
        for app_title_bar in [true, false] {
            let mut harness = harness(Page::Captions, width);
            harness.state_mut().window.app_title_bar = app_title_bar;
            harness.run();
            for name in ["Minimise", "Maximise", "Close"] {
                assert_eq!(
                    harness
                        .query_by_role_and_label(Role::Button, name)
                        .is_some(),
                    app_title_bar,
                    "{name} at {width}, app_title_bar {app_title_bar}"
                );
            }
            // In the bar when wide, in the scroll area otherwise: never both.
            assert_eq!(
                harness
                    .query_all_by_role_and_label(Role::Heading, "Captions")
                    .count(),
                1,
                "at {width}, app_title_bar {app_title_bar}"
            );
        }
    }
}

#[test]
fn every_page_is_a_named_tab_and_only_the_current_one_is_selected() {
    for width in [WIDE, NARROW] {
        let mut harness = harness(Page::Captions, width);
        harness.run();
        for page in Page::ALL {
            let tab = harness.get_by_role_and_label(Role::Tab, page.title());
            assert_eq!(
                tab.accesskit_node().is_selected(),
                Some(page == Page::Captions),
                "{} at {width}",
                page.title()
            );
        }
    }
}

#[test]
fn a_tab_opens_its_page_by_pointer_and_by_keyboard() {
    let mut harness = harness(Page::Shortcuts, WIDE);
    harness.run();
    harness.get_by_role_and_label(Role::Tab, "Speech").click();
    harness.run();
    assert!(harness.state().window.page == Page::Speech);

    harness.get_by_role_and_label(Role::Tab, "Captions").focus();
    harness.run();
    assert!(
        harness
            .get_by_role_and_label(Role::Tab, "Captions")
            .is_focused()
    );
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(harness.state().window.page == Page::Captions);
}

#[test]
fn tab_moves_focus_from_one_page_tab_to_the_next() {
    let mut harness = harness(Page::Shortcuts, WIDE);
    harness.run();
    harness
        .get_by_role_and_label(Role::Tab, "Shortcuts")
        .focus();
    harness.run();
    harness.key_press(egui::Key::Tab);
    harness.run();
    assert!(
        harness
            .get_by_role_and_label(Role::Tab, "Captions")
            .is_focused()
    );
    harness.key_press(egui::Key::Space);
    harness.run();
    assert!(harness.state().window.page == Page::Captions);
}

#[test]
fn the_captions_page_names_every_control_after_its_label() {
    for width in [WIDE, NARROW] {
        let mut harness = harness(Page::Captions, width);
        harness.run();
        for label in ["Position", "Text size", "Listen to"] {
            harness.get_by_role_and_label(Role::RadioGroup, label);
        }
        assert!(
            harness
                .query_by_role_and_label(Role::RadioGroup, "Echo cancellation")
                .is_none(),
            "hidden unless listening to Both"
        );
        harness.state_mut().window.settings.source = Source::Both;
        harness.run();
        harness.get_by_role_and_label(Role::RadioGroup, "Echo cancellation");
        harness.get_by_role_and_label(Role::SpinButton, "Hide after silence");
        harness.get_by_role_and_label(Role::Switch, "Save transcripts");
        for title in ["Overlay", "Listening"] {
            harness.get_by_role_and_label(Role::Heading, title);
        }
    }
}

#[test]
fn the_tray_and_update_settings_are_on_the_general_page() {
    for width in [WIDE, NARROW] {
        let mut harness = harness(Page::General, width);
        harness.run();
        for title in ["Tray", "Updates"] {
            harness.get_by_role_and_label(Role::Heading, title);
        }
        harness.get_by_role_and_label(Role::SpinButton, "Hide tray icon when idle");
    }
}

#[test]
fn the_appearance_page_switches_theme_mode_and_marks_settings_to_save() {
    for width in [WIDE, NARROW] {
        let mut harness = harness(Page::Appearance, width);
        harness.run();
        harness.get_by_role_and_label(Role::RadioGroup, "Theme");
        harness.get_by_role_and_label(Role::Switch, "System title bar");
        let system = harness.get_by_role_and_label(Role::RadioButton, "System");
        assert_eq!(system.accesskit_node().toggled(), Some(Toggled::True));
        harness
            .get_by_role_and_label(Role::RadioButton, "Dark")
            .click();
        harness.run();
        assert_eq!(harness.state().window.settings.theme, "dark");
        assert!(harness.state().saved.settings);
    }
}

#[test]
fn page_arguments_name_their_pages_and_the_window_still_opens_on_shortcuts() {
    for page in Page::ALL {
        assert!(Page::parse(&page.title().to_lowercase()) == Some(page));
    }
    let window = SettingsWindow::with(None, Settings::default(), WHISPER, Cleanup::default());
    assert!(window.page == Page::Shortcuts);
}

#[test]
fn echo_cancellation_starts_on_auto_and_off_is_saved_for_the_next_session() {
    let mut harness = harness(Page::Captions, WIDE);
    harness.run();
    assert!(
        harness
            .query_by_role_and_label(Role::RadioGroup, "Echo cancellation")
            .is_none()
    );
    harness
        .get_by_role_and_label(Role::RadioButton, "Both")
        .click();
    harness.run();
    let auto = harness.get_by_role_and_label(Role::RadioButton, "Auto");
    assert_eq!(auto.accesskit_node().toggled(), Some(Toggled::True));

    harness
        .get_by_role_and_label(Role::RadioButton, "Off")
        .click();
    harness.run();

    assert_eq!(harness.state().window.settings.echo_cancel, EchoCancel::Off);
    assert!(harness.state().saved.settings);
}

#[test]
fn a_segmented_control_can_be_changed_and_says_what_it_is_set_to() {
    let mut harness = harness(Page::Captions, WIDE);
    harness.run();
    let bottom = harness.get_by_role_and_label(Role::RadioButton, "Bottom");
    assert_eq!(bottom.accesskit_node().toggled(), Some(Toggled::True));
    harness
        .get_by_role_and_label(Role::RadioButton, "Top")
        .click();
    harness.run();
    assert_eq!(harness.state().window.settings.position, Position::Top);
    assert!(harness.state().saved.settings);
    let top = harness.get_by_role_and_label(Role::RadioButton, "Top");
    assert_eq!(top.accesskit_node().toggled(), Some(Toggled::True));
}

#[test]
fn escape_closes_an_open_combo_box_without_changing_it() {
    let mut harness = harness(Page::Cleanup, WIDE);
    harness.state_mut().window.cleanup.enabled = true;
    harness.run();
    harness.get_by_role_and_label(Role::ComboBox, "Run").click();
    harness.run();
    assert!(harness.query_by_label("Every dictation").is_some());
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.query_by_label("Every dictation").is_none());
    assert_eq!(harness.state().window.cleanup.mode, CleanupMode::Smart);
}

#[test]
fn a_switch_reports_and_flips_its_state() {
    let mut harness = harness(Page::Captions, WIDE);
    harness.run();
    let switch = harness.get_by_role_and_label(Role::Switch, "Save transcripts");
    let before = switch.accesskit_node().toggled();
    switch.focus();
    harness.run();
    harness.key_press(egui::Key::Space);
    harness.run();
    assert!(harness.state().window.settings.save_transcripts);
    assert!(harness.state().saved.settings);
    let after = harness
        .get_by_role_and_label(Role::Switch, "Save transcripts")
        .accesskit_node()
        .toggled();
    assert_ne!(before, after);
}

#[test]
fn the_speech_page_names_its_controls() {
    let mut harness = harness(Page::Speech, WIDE);
    harness.state_mut().window.speech.language = Language::Fr;
    harness.run();
    harness.get_by_role_and_label(Role::ComboBox, "Speech model");
    harness.get_by_role_and_label(Role::ComboBox, "Language");
    harness.get_by_role_and_label(Role::Switch, "Translate to English");
    assert!(harness.query_by_label("Pause media").is_none());
}

#[test]
fn pausing_media_is_a_switch_that_is_off_and_marks_the_settings_to_save() {
    let mut harness = harness(Page::Dictation, WIDE);
    harness.run();
    let switch = harness.get_by_role_and_label(Role::Switch, "Pause media");
    assert_eq!(switch.accesskit_node().toggled(), Some(Toggled::False));
    switch.click();
    harness.run();
    assert!(harness.state().window.settings.pause_media);
}

#[test]
fn labelling_speakers_is_a_switch_that_is_off_until_asked_for() {
    let mut harness = harness(Page::Sessions, WIDE);
    harness.run();
    let switch = harness.get_by_role_and_label(Role::Switch, "Label speakers");
    assert_eq!(switch.accesskit_node().toggled(), Some(Toggled::False));
    switch.click();
    harness.run();
    assert!(harness.state().window.settings.label_speakers);
    assert!(harness.state().saved.settings);
}

#[test]
fn spacing_between_dictations_is_a_switch_that_is_off_until_asked_for() {
    let mut harness = harness(Page::Dictation, WIDE);
    harness.run();
    let switch = harness.get_by_role_and_label(Role::Switch, "Space between dictations");
    assert_eq!(switch.accesskit_node().toggled(), Some(Toggled::False));
    switch.click();
    harness.run();
    assert!(harness.state().window.settings.smart_spacing);
}

fn vocabulary_harness(name: &str) -> Harness<'static, Under> {
    let mut harness = harness(Page::Dictation, WIDE);
    harness.set_size(egui::vec2(WIDE, TALL_ENOUGH_FOR_THE_LAST_ROW));
    let path = harness.state().window.apps_data.join(name);
    let _ = std::fs::remove_file(&path);
    harness.state_mut().window.vocabulary_path = path;
    harness.run();
    harness
}

#[test]
fn a_term_typed_into_the_vocabulary_is_written_to_the_file_and_listed() {
    let mut harness = vocabulary_harness("vocabulary-add.txt");
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Add")
            .is_some_and(|add| add.accesskit_node().is_disabled())
    );
    harness
        .get_by_role_and_label(Role::TextInput, "New term")
        .focus();
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, "New term")
        .type_text("Kubernetes");
    harness.run();
    assert_eq!(harness.state().window.new_term, "Kubernetes");
    harness.get_by_role_and_label(Role::Button, "Add").click();
    harness.run();
    let path = harness.state().window.vocabulary_path.clone();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "Kubernetes\n");
    harness.get_by_role_and_label(Role::Button, "Remove Kubernetes");
    assert!(harness.state().window.new_term.is_empty());
}

#[test]
fn removing_a_term_takes_it_out_of_the_file() {
    let mut harness = vocabulary_harness("vocabulary-remove.txt");
    let path = harness.state().window.vocabulary_path.clone();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "Kubernetes\nSaoirse\n").unwrap();
    harness.state_mut().window.vocabulary = vocabulary::load_from(&path);
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Remove Kubernetes")
        .click();
    harness.run();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "Saoirse\n");
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Remove Kubernetes")
            .is_none()
    );
}

#[test]
fn canary_says_how_to_install_it_until_it_is_there() {
    let mut harness = harness(Page::Speech, WIDE);
    harness.run();
    harness.get_by_label_contains("5 languages, English translation");
    harness.state_mut().window.speech.model = SpeechModel::Canary;
    harness.run();
    harness.get_by_label_contains("Not downloaded. Download it below");
    harness.state_mut().window.canary().installed = true;
    harness.run();
    harness.get_by_label_contains("25 European languages");
    assert!(harness.query_by_label_contains("Not downloaded.").is_none());
}

#[test]
fn canary_offers_its_own_languages_and_detection_to_translate() {
    let mut harness = harness(Page::Speech, WIDE);
    harness.state_mut().window.canary().installed = true;
    harness.state_mut().window.speech.model = SpeechModel::Canary;
    harness.run();
    harness
        .get_by_role_and_label(Role::ComboBox, "Language")
        .click();
    harness.run();
    harness.get_by_label("Italian");
    harness.get_by_label("Detect automatically");
}

#[test]
fn switching_to_canary_keeps_auto_translate() {
    let mut harness = harness(Page::Speech, WIDE);
    let window = &mut harness.state_mut().window;
    window.canary().installed = true;
    window.speech.language = Language::Auto;
    window.speech.task = Task::Translate;
    harness.run();
    harness
        .get_by_role_and_label(Role::ComboBox, "Speech model")
        .click();
    harness.run();
    harness.get_by_label("Canary 1B v2").click();
    harness.run();
    let speech = harness.state().window.speech;
    assert_eq!(
        (speech.model, speech.language, speech.task),
        (SpeechModel::Canary, Language::Auto, Task::Translate)
    );
    assert!(harness.state().window.speech_note.is_none());
    let switch = harness.get_by_role_and_label(Role::Switch, "Translate to English");
    assert!(
        switch.accesskit_node().is_disabled(),
        "locked on for Canary's auto"
    );
    assert_eq!(
        switch.accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::True)
    );
}

#[test]
fn a_model_switch_that_drops_the_language_says_so() {
    let mut harness = harness(Page::Speech, WIDE);
    let window = &mut harness.state_mut().window;
    window.canary().installed = true;
    window.speech.language = Language::Auto;
    harness.run();
    harness
        .get_by_role_and_label(Role::ComboBox, "Speech model")
        .click();
    harness.run();
    harness.get_by_label("Canary 1B v2").click();
    harness.run();
    assert_eq!(harness.state().window.speech.language, Language::En);
    harness.get_by_label_contains("Reset language to English");
}

impl SettingsWindow {
    fn canary(&mut self) -> &mut Prebuilt {
        self.prebuilt_mut(SpeechModel::Canary).unwrap()
    }
}

fn canary_status(present: bool) -> Status {
    Status {
        label: "Canary 1B v2".into(),
        download_bytes: 972_131_242,
        present,
        bytes: if present { 972_131_242 } else { 0 },
        cache_bytes: 0,
        source_bytes: 0,
    }
}

#[test]
fn canary_can_be_downloaded_from_the_speech_page() {
    let mut harness = harness(Page::Speech, WIDE);
    harness
        .state_mut()
        .window
        .canary()
        .state
        .lock()
        .unwrap()
        .status = Some(Ok(canary_status(false)));
    harness.run();
    harness.get_by_label("Not downloaded (972 MB)");
    harness.get_by_role_and_label(Role::Button, "Download Canary 1B v2");
    harness
        .get_by_role_and_label(Role::ComboBox, "Speech model")
        .click();
    harness.run();
    harness.get_by_label("Canary 1B v2 (not installed)");
}

#[test]
fn a_downloaded_canary_can_be_picked() {
    let mut harness = harness(Page::Speech, WIDE);
    harness
        .state_mut()
        .window
        .canary()
        .state
        .lock()
        .unwrap()
        .status = Some(Ok(canary_status(true)));
    harness.run();
    harness.get_by_label("Downloaded, 972 MB");
    harness
        .get_by_role_and_label(Role::ComboBox, "Speech model")
        .click();
    harness.run();
    // The download group is headed "Canary 1B v2" too; the option is the one that isn't a label.
    harness
        .get_all_by_label("Canary 1B v2")
        .find(|node| node.accesskit_node().role() != Role::Label)
        .unwrap()
        .click();
    harness.run();
    assert_eq!(harness.state().window.speech.model, SpeechModel::Canary);
    assert!(harness.state().saved.speech, "the switch is saved");
}

#[test]
fn deleting_the_canary_in_use_goes_back_to_whisper() {
    let mut window = SettingsWindow::with(
        Some(Page::Speech),
        Settings::default(),
        Speech {
            language: Language::Auto,
            task: Task::Translate,
            model: SpeechModel::Canary,
        },
        Cleanup::default(),
    );
    assert!(window.forget_prebuilt(SpeechModel::Canary));
    assert_eq!(
        window.speech,
        Speech {
            language: Language::Auto,
            task: Task::Translate,
            model: SpeechModel::Whisper,
        }
    );
    assert!(window.speech_note.is_some());
    assert!(
        !window.forget_prebuilt(SpeechModel::Canary),
        "Whisper in use: nothing to switch"
    );
}

fn whisper_status(present: bool, source_bytes: u64) -> Status {
    Status {
        label: "Whisper small".into(),
        present,
        bytes: if present { 930_000_000 } else { 0 },
        source_bytes,
        ..Status::default()
    }
}

#[test]
fn whisper_in_use_confirms_its_delete_in_place_and_says_what_stops() {
    let mut harness = harness(Page::Speech, WIDE);
    harness
        .state_mut()
        .window
        .whisper_model
        .lock()
        .unwrap()
        .status = Some(Ok(whisper_status(true, 967_000_000)));
    harness.run();
    harness.get_by_label("On disk, 930 MB");
    harness.get_by_label("967 MB");
    harness
        .get_by_role_and_label(Role::Button, "Delete… Whisper small")
        .click();
    harness.run();
    assert!(harness.state().window.confirm_delete_whisper);
    harness.get_by_label_contains("Deletes Whisper exports and source (1.9 GB)");
    harness.get_by_label_contains("will stop until you pick or download another model");
    harness.get_by_role_and_label(Role::Button, "Delete Whisper");
    harness
        .get_by_role_and_label(Role::Button, "Cancel")
        .click();
    harness.run();
    assert!(!harness.state().window.confirm_delete_whisper);
}

#[test]
fn deleting_whisper_under_canary_says_canary_keeps_running() {
    let mut harness = harness(Page::Speech, WIDE);
    {
        let window = &mut harness.state_mut().window;
        window.canary().installed = true;
        window.speech.model = SpeechModel::Canary;
        window.confirm_delete_whisper = true;
        window.whisper_model.lock().unwrap().status = Some(Ok(whisper_status(true, 0)));
    }
    harness.run();
    harness.get_by_label_contains("Canary will keep running");
    assert!(
        harness.query_by_label("Source download").is_none(),
        "no source on disk, no row"
    );
}

#[test]
fn the_source_download_has_its_own_safe_delete() {
    let mut harness = harness(Page::Speech, WIDE);
    {
        let window = &mut harness.state_mut().window;
        window.confirm_delete_source = true;
        window.whisper_model.lock().unwrap().status = Some(Ok(whisper_status(true, 967_000_000)));
    }
    harness.run();
    harness.get_by_label_contains("Captions and dictation will keep working");
    harness.get_by_role_and_label(Role::Button, "Delete source");
    assert!(!harness.state().window.confirm_delete_whisper);
}

#[test]
fn a_deleted_whisper_is_not_installed_and_says_how_to_get_it_back() {
    let mut harness = harness(Page::Speech, WIDE);
    harness
        .state_mut()
        .window
        .whisper_model
        .lock()
        .unwrap()
        .status = Some(Ok(whisper_status(false, 0)));
    harness.run();
    harness.get_by_label("Not exported");
    harness.get_by_label_contains("Run vinowhisper-setup --model whisper-small to export it");
    let delete = harness.get_by_role_and_label(Role::Button, "Delete… Whisper small");
    assert!(delete.accesskit_node().is_disabled(), "nothing to delete");
    harness
        .get_by_role_and_label(Role::ComboBox, "Speech model")
        .click();
    harness.run();
    harness.get_by_label("Whisper small (not installed)");
}

#[test]
fn a_whisper_delete_that_failed_changes_nothing_on_the_page() {
    let mut harness = harness(Page::Speech, WIDE);
    {
        let window = &mut harness.state_mut().window;
        window.multilingual = true;
        window.whisper_delete_pending = true;
        let mut state = window.whisper_model.lock().unwrap();
        state.busy = true;
        state.status = Some(Ok(whisper_status(true, 0)));
    }
    harness.run();
    assert!(
        harness.state().window.whisper_delete_pending,
        "still deleting: nothing is decided yet"
    );
    {
        let window = &mut harness.state_mut().window;
        let mut state = window.whisper_model.lock().unwrap();
        state.busy = false;
        state.error = "Permission denied".into();
    }
    harness.run();
    let window = &harness.state().window;
    assert!(!window.whisper_delete_pending);
    assert!(window.multilingual, "the exports are still there");
    assert!(window.speech_note.is_none(), "nothing was deleted");
    harness.get_by_label("Last error");
    harness.get_by_label("Permission denied");
}

#[test]
fn a_whisper_delete_takes_effect_once_the_status_says_it_is_gone() {
    let mut harness = harness(Page::Speech, WIDE);
    {
        let window = &mut harness.state_mut().window;
        window.multilingual = true;
        window.whisper_delete_pending = true;
        window.whisper_model.lock().unwrap().status = Some(Ok(whisper_status(false, 0)));
    }
    harness.run();
    let window = &harness.state().window;
    assert!(!window.whisper_delete_pending && !window.multilingual);
    assert!(
        window
            .speech_note
            .as_deref()
            .unwrap()
            .contains("Deleted Whisper")
    );
}

#[test]
fn a_whisper_status_that_could_not_be_read_is_shown() {
    let mut harness = harness(Page::Speech, WIDE);
    harness
        .state_mut()
        .window
        .whisper_model
        .lock()
        .unwrap()
        .status = Some(Err("could not run vinowhisper-whisper: not found".into()));
    harness.run();
    harness.get_by_label_contains(
        "Could not check installed models: could not run vinowhisper-whisper: not found",
    );
}

#[test]
fn deleting_the_last_model_says_everything_stays_off() {
    let mut harness = harness(Page::Speech, WIDE);
    {
        let window = &mut harness.state_mut().window;
        window.canary().installed = true;
        window.speech.model = SpeechModel::Canary;
        window.canary().confirm_delete = true;
        window.canary().state.lock().unwrap().status = Some(Ok(canary_status(true)));
        window.whisper_model.lock().unwrap().status = Some(Ok(whisper_status(false, 0)));
    }
    harness.run();
    harness.get_by_label_contains("will stop until you download a model");
    assert!(harness.query_by_label_contains("and switches to").is_none());
    let window = &mut harness.state_mut().window;
    assert!(window.forget_prebuilt(SpeechModel::Canary));
    assert!(
        window
            .speech_note
            .as_deref()
            .unwrap()
            .contains("Download one below")
    );
    assert_eq!(window.speech.model, SpeechModel::default());
}

#[test]
fn deleting_cohere_with_no_whisper_export_hands_over_to_canary() {
    let mut harness = harness(Page::Speech, WIDE);
    let window = &mut harness.state_mut().window;
    window.whisper_model.lock().unwrap().status = Some(Ok(whisper_status(false, 0)));
    window.canary().installed = true;
    window.speech.model = SpeechModel::Cohere;
    assert!(window.forget_prebuilt(SpeechModel::Cohere));
    assert_eq!(window.speech.model, SpeechModel::Canary);
}

#[test]
fn a_canary_delete_that_failed_leaves_canary_the_speech_model() {
    let mut harness = harness(Page::Speech, WIDE);
    {
        let window = &mut harness.state_mut().window;
        window.canary().installed = true;
        window.speech.model = SpeechModel::Canary;
        window.canary().delete_pending = true;
        let mut state = window.canary().state.lock().unwrap();
        state.busy = true;
        state.status = Some(Ok(canary_status(true)));
    }
    harness.run();
    assert!(
        harness.state_mut().window.canary().delete_pending,
        "still deleting: nothing is decided yet"
    );
    assert_eq!(harness.state().window.speech.model, SpeechModel::Canary);
    {
        let window = &mut harness.state_mut().window;
        let mut state = window.canary().state.lock().unwrap();
        state.busy = false;
        state.error = "Permission denied".into();
    }
    harness.run();
    let window = &mut harness.state_mut().window;
    assert!(!window.canary().delete_pending);
    assert_eq!(window.speech.model, SpeechModel::Canary);
    assert!(window.speech_note.is_none(), "nothing was deleted");
}

#[test]
fn a_canary_delete_switches_to_whisper_once_the_status_says_it_is_gone() {
    let mut harness = harness(Page::Speech, WIDE);
    {
        let window = &mut harness.state_mut().window;
        window.canary().installed = true;
        window.speech.model = SpeechModel::Canary;
        window.canary().delete_pending = true;
        window.canary().state.lock().unwrap().status = Some(Ok(canary_status(false)));
    }
    harness.run();
    let window = &mut harness.state_mut().window;
    assert!(!window.canary().delete_pending);
    assert_eq!(window.speech.model, SpeechModel::Whisper);
    assert!(
        window
            .speech_note
            .as_deref()
            .unwrap()
            .contains("Deleted Canary")
    );
}

#[test]
fn cohere_offers_detection_and_no_translation() {
    let mut harness = harness(Page::Speech, WIDE);
    let window = &mut harness.state_mut().window;
    window.prebuilt_mut(SpeechModel::Cohere).unwrap().installed = true;
    window.speech.model = SpeechModel::Cohere;
    window.speech.language = Language::Auto;
    harness.run();
    harness.get_by_label_contains("11 languages, no translation");
    assert!(harness.query_by_label("Translate to English").is_none());
    harness
        .get_by_role_and_label(Role::ComboBox, "Language")
        .click();
    harness.run();
    harness.get_by_label("Korean");
}

#[test]
fn a_switch_to_a_model_that_cannot_translate_says_so() {
    let mut harness = harness(Page::Speech, WIDE);
    let window = &mut harness.state_mut().window;
    window.prebuilt_mut(SpeechModel::Cohere).unwrap().installed = true;
    window.speech.language = Language::Fr;
    window.speech.task = Task::Translate;
    harness.run();
    harness
        .get_by_role_and_label(Role::ComboBox, "Speech model")
        .click();
    harness.run();
    harness.get_by_label("Cohere Transcribe 2 Nano").click();
    harness.run();
    let speech = harness.state().window.speech;
    assert_eq!(
        (speech.language, speech.task),
        (Language::Fr, Task::Transcribe)
    );
    harness.get_by_label_contains("can't translate");
}

#[test]
fn cleanup_without_its_model_still_works_with_cohere() {
    let mut harness = harness(Page::Cleanup, WIDE);
    let window = &mut harness.state_mut().window;
    window.cleanup.enabled = true;
    window.model.lock().unwrap().status = Some(Ok(canary_status(false)));
    harness.run();
    harness.get_by_label_contains("Download the model to turn on cleanup");
    harness.state_mut().window.speech.model = SpeechModel::Cohere;
    harness.run();
    harness.get_by_label_contains("leaves out filler words itself");
}

#[test]
fn each_downloaded_model_has_its_own_rows_and_delete() {
    let mut harness = harness(Page::Speech, WIDE);
    let window = &mut harness.state_mut().window;
    window.canary().state.lock().unwrap().status = Some(Ok(canary_status(true)));
    let cohere = window.prebuilt_mut(SpeechModel::Cohere).unwrap();
    cohere.confirm_delete = true;
    cohere.state.lock().unwrap().status = Some(Ok(Status {
        label: "Cohere Transcribe 2 Nano".into(),
        ..canary_status(true)
    }));
    harness.run();
    harness.get_by_label_contains("NVIDIA");
    harness.get_by_label_contains("Deletes Cohere Transcribe (");
}

#[test]
fn forgetting_whisper_in_use_leaves_a_note() {
    let mut window = SettingsWindow::with(
        Some(Page::Speech),
        Settings::default(),
        WHISPER,
        Cleanup::default(),
    );
    window.multilingual = true;
    window.forget_whisper();
    assert!(!window.multilingual);
    assert!(
        window
            .speech_note
            .as_deref()
            .unwrap()
            .contains("pick or download another model")
    );
    window.speech_note = None;
    window.speech.model = SpeechModel::Canary;
    window.forget_whisper();
    assert!(
        window.speech_note.is_none(),
        "Canary in use: nothing stopped"
    );
}

#[test]
fn the_cleanup_delete_says_what_goes() {
    let mut harness = harness(Page::Cleanup, WIDE);
    {
        let window = &mut harness.state_mut().window;
        window.confirm_delete = true;
        window.model.lock().unwrap().status = Some(Ok(Status {
            label: "SmolLM3-3B".into(),
            present: true,
            bytes: 1_701_000_000,
            cache_bytes: 300_000_000,
            ..Status::default()
        }));
    }
    harness.run();
    harness.get_by_label_contains("Deletes the model and cache (2.0 GB)");
}

#[test]
fn translation_only_shows_for_non_english_languages() {
    let mut harness = harness(Page::Speech, WIDE);
    harness.run();
    assert!(
        harness
            .query_by_role_and_label(Role::Switch, "Translate to English")
            .is_none(),
        "hidden when language is English"
    );
    harness.state_mut().window.speech.language = Language::Fr;
    harness.run();
    let switch = harness.get_by_role_and_label(Role::Switch, "Translate to English");
    assert!(!switch.accesskit_node().is_disabled());
}

#[test]
fn the_cleanup_page_names_its_fields_and_asks_for_no_key() {
    let mut harness = harness(Page::Cleanup, WIDE);
    harness.state_mut().window.cleanup.enabled = true;
    harness.run();
    harness.get_by_role_and_label(Role::Switch, "Clean up dictation");
    harness.get_by_role_and_label(Role::ComboBox, "Run");
    harness.get_by_role_and_label(Role::SpinButton, "Time limit");
    for gone in ["Address", "Model"] {
        assert!(
            harness
                .query_by_role_and_label(Role::TextInput, gone)
                .is_none(),
            "{gone}"
        );
    }
    assert!(
        harness
            .query_by_role_and_label(Role::PasswordInput, "New key")
            .is_none()
    );
    harness.get_by_label("Not downloaded (1.7 GB)");
    harness.get_by_label("Download the model to turn on cleanup.");
    let delete = harness.get_by_role_and_label(Role::Button, "Delete… SmolLM3-3B");
    assert!(delete.accesskit_node().is_disabled(), "nothing to delete");
    harness.get_by_role_and_label(Role::Button, "Download SmolLM3-3B");
    harness.get_by_role_and_label(Role::Heading, "Cleanup");
}

#[test]
fn a_downloaded_model_offers_verify_and_a_confirmed_delete() {
    let mut harness = harness(Page::Cleanup, WIDE);
    harness.state_mut().window.model.lock().unwrap().status = Some(Ok(Status {
        label: "SmolLM3-3B".into(),
        download_bytes: 1_702_000_000,
        present: true,
        bytes: 1_701_000_000,
        cache_bytes: 2_100_000_000,
        source_bytes: 0,
    }));
    harness.run();
    harness.get_by_label("Downloaded, 1.7 GB");
    harness.get_by_label("2.1 GB");
    harness.get_by_role_and_label(Role::Button, "Verify SmolLM3-3B");
    harness
        .get_by_role_and_label(Role::Button, "Delete… SmolLM3-3B")
        .click();
    harness.run();
    assert!(harness.state().window.confirm_delete);
    harness.get_by_role_and_label(Role::Button, "Delete model");
    harness
        .get_by_role_and_label(Role::Button, "Cancel")
        .click();
    harness.run();
    assert!(!harness.state().window.confirm_delete);
}

#[test]
fn a_download_in_progress_shows_how_far_it_has_got() {
    let mut harness = harness(Page::Cleanup, WIDE);
    {
        let state = &mut harness.state_mut().window.model;
        let mut state = state.lock().unwrap();
        state.busy = true;
        state.fetching = Some((400_000_000, 1_702_000_000));
    }
    harness.run();
    harness.get_by_label("400 MB of 1.7 GB");
    let download = harness.get_by_role_and_label(Role::Button, "Download SmolLM3-3B");
    assert!(
        download.accesskit_node().is_disabled(),
        "one fetch at a time"
    );
}

#[test]
fn a_failed_fetch_says_why() {
    let mut harness = harness(Page::Cleanup, WIDE);
    harness.state_mut().window.model.lock().unwrap().error = "sha256 mismatch".into();
    harness.run();
    harness.get_by_label("Last error");
    harness.get_by_label("sha256 mismatch");
}

// accesskit_atspi_common before 0.21 dropped the disabled flag for buttons, so Orca called
// every one usable (AccessKit#788). The tree above can't see that, so hold the lock at 0.21+.
#[test]
fn the_atspi_bridge_is_one_that_exposes_disabled_buttons() {
    let lock = include_str!("../../Cargo.lock");
    let version = lock
        .split("[[package]]")
        .find(|package| package.contains("name = \"accesskit_atspi_common\""))
        .and_then(|package| package.split("version = \"").nth(1))
        .and_then(|rest| rest.split('"').next())
        .expect("accesskit_atspi_common is locked");
    let minor: u32 = version.split('.').nth(1).unwrap().parse().unwrap();
    assert!(
        version.starts_with("0.") && minor >= 21,
        "accesskit_atspi_common {version} announces disabled buttons as usable"
    );
}

#[test]
fn the_model_status_is_announced_when_it_changes() {
    let mut harness = harness(Page::Cleanup, WIDE);
    harness.run();
    let status = harness.get_by_label("Not downloaded (1.7 GB)");
    assert_eq!(status.accesskit_node().live(), Live::Polite);
}

#[test]
fn fields_left_unused_by_cleanup_being_off_say_so() {
    let mut harness = harness(Page::Cleanup, WIDE);
    harness.run();
    assert!(!harness.state().window.cleanup.enabled);
    let limit = harness.get_by_role_and_label(Role::SpinButton, "Time limit");
    assert!(limit.accesskit_node().is_disabled());
}

#[test]
fn the_shortcuts_page_reads_the_keys_and_offers_change() {
    let mut harness = harness(Page::Shortcuts, WIDE);
    harness.run();
    harness.get_by_label("Meta+Alt+C");
    harness.get_by_label("Meta+H");
    harness.get_by_role_and_label(Role::Button, "Change…");
    harness.get_by_role_and_label(Role::Heading, "Shortcuts");
    harness.get_by_label("Running in the tray");
}

#[test]
fn nothing_focusable_is_nameless() {
    for page in Page::ALL {
        for width in [WIDE, NARROW] {
            let mut harness = harness(page, width);
            harness.state_mut().window.cleanup.enabled = true;
            harness.run();
            let nameless: Vec<String> = harness
                .query_all_by(|node| {
                    node.data().supports_action(egui::accesskit::Action::Focus)
                        && node.label().is_none_or(|label| label.trim().is_empty())
                })
                .map(|node| format!("{:?} at {:?}", node.accesskit_node().role(), node.rect()))
                .collect();
            assert!(
                nameless.is_empty(),
                "{} at {width}: {nameless:?}",
                page.title()
            );
        }
    }
}

#[test]
fn the_window_is_named() {
    let mut harness = harness(Page::Captions, WIDE);
    harness.run();
    assert_eq!(
        harness.root().accesskit_node().label().as_deref(),
        Some(TITLE)
    );
}

#[test]
fn the_sessions_page_keeps_the_setting_and_opens_the_sessions_window() {
    let mut harness = harness(Page::Sessions, WIDE);
    *harness.state_mut().window.model_ready.lock().unwrap() = Some(false);
    harness.run();
    harness.get_by_role_and_label(Role::Switch, "Summarise saved sessions automatically");
    harness.get_by_label("Needs the model from Cleanup.");
    harness.get_by_role_and_label(Role::Button, "Go to Cleanup");
    harness.get_by_role_and_label(Role::Button, "Open saved sessions");
    harness.get_by_label("Transcript saving is off in Captions.");
    harness
        .get_by_role_and_label(Role::Button, "Turn on")
        .click();
    harness.run();
    assert!(harness.state().window.settings.save_transcripts);
    assert!(harness.state().saved.settings);
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Turn on")
            .is_none()
    );
}

#[test]
fn the_app_menu_switch_adds_and_removes_the_sessions_entry() {
    let mut harness = harness(Page::Sessions, WIDE);
    let data = harness.state().window.apps_data.clone();
    let _ = std::fs::remove_dir_all(&data);
    harness.run();
    let switch = "Show saved sessions in the app menu";
    assert_eq!(
        harness
            .get_by_role_and_label(Role::Switch, switch)
            .accesskit_node()
            .toggled(),
        Some(egui::accesskit::Toggled::False),
        "off until turned on"
    );
    harness.get_by_role_and_label(Role::Switch, switch).click();
    harness.run();
    assert!(vinowhisper_settings::sessions_entry_shown_in(&data));
    let entry = std::fs::read_to_string(vinowhisper_settings::sessions_entry_in(&data)).unwrap();
    assert!(entry.contains("vinowhisper-gui --sessions\n"));
    harness.get_by_role_and_label(Role::Switch, switch).click();
    harness.run();
    assert!(!vinowhisper_settings::sessions_entry_shown_in(&data));
    let _ = std::fs::remove_dir_all(&data);
}

#[test]
fn a_full_screen_window_puts_a_page_s_groups_in_two_columns() {
    for (page, left, right) in [
        (Page::Captions, "Overlay", "Listening"),
        (Page::Dictation, "Behaviour", "Vocabulary"),
        (Page::Cleanup, "Dictation cleanup", "SmolLM3-3B"),
        (Page::Sessions, "Summaries", "Saved sessions"),
        (Page::General, "Tray", "Updates"),
    ] {
        let mut harness = harness(page, 1440.0);
        harness.run();
        let left = harness.get_by_role_and_label(Role::Heading, left).rect();
        let right = harness.get_by_role_and_label(Role::Heading, right).rect();
        assert_eq!(left.top(), right.top(), "{}", page.title());
        assert!(right.left() > left.right(), "{}", page.title());
    }
}

#[test]
fn large_text_keeps_every_control_inside_the_window() {
    for zoom in [FIRST_ZOOM_THAT_FOLDS_THE_SIDEBAR, *theme::TEXT_SCALE.end()] {
        for page in Page::ALL {
            let mut harness = harness(page, WIDE);
            harness.state_mut().window.cleanup.enabled = true;
            harness.ctx.set_zoom_factor(zoom);
            harness.run();
            let outside: Vec<String> = harness
                .query_all_by(|node| node.data().supports_action(egui::accesskit::Action::Focus))
                .filter(|node| node.rect().max.x > WIDE + 0.5 || node.rect().min.x < -0.5)
                .map(|node| format!("{:?} {:?}", node.accesskit_node().label(), node.rect()))
                .collect();
            assert!(
                outside.is_empty(),
                "{} at {zoom}x: {outside:?}",
                page.title()
            );
        }
    }
}

#[test]
fn the_desktop_text_scale_sets_zoom_but_keeps_a_later_ctrl_plus() {
    let mut harness = harness(Page::Captions, WIDE);
    harness.run();
    let ctx = harness.ctx.clone();
    // Zoom lands at the start of the next pass.
    let follow = |harness: &mut Harness<'static, Under>, scale| {
        harness.state_mut().window.follow_text_scale(&ctx, scale);
        harness.run();
        ctx.zoom_factor()
    };
    assert_eq!(follow(&mut harness, Some(1.25)), 1.25);
    harness.ctx.set_zoom_factor(1.5);
    harness.run();
    assert_eq!(
        follow(&mut harness, Some(1.25)),
        1.5,
        "unchanged desktop setting, user zoom kept"
    );
    assert_eq!(
        follow(&mut harness, None),
        1.0,
        "the desktop stopped asking"
    );
}

#[test]
fn doubled_text_size_folds_the_sidebar_and_keeps_every_control() {
    let mut harness = harness(Page::Captions, WIDE);
    harness.ctx.set_zoom_factor(2.0);
    harness.run();
    assert!(harness.ctx.content_rect().width() < widgets::SIDEBAR_FROM);
    harness.get_by_role_and_label(Role::Tab, "Cleanup");
    harness.get_by_role_and_label(Role::RadioGroup, "Position");
    harness.get_by_role_and_label(Role::Switch, "Save transcripts");
}

#[test]
fn the_system_title_bar_switch_starts_off_and_takes_the_app_s_buttons_away() {
    let mut harness = harness(Page::Appearance, WIDE);
    harness.state_mut().window.app_title_bar = true;
    harness.run();
    let switch = harness.get_by_role_and_label(Role::Switch, "System title bar");
    assert_eq!(switch.accesskit_node().toggled(), Some(Toggled::False));
    switch.click_accesskit();
    harness.run();
    assert!(harness.state().window.settings.system_title_bar);
    assert!(harness.state().saved.settings);
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Minimise")
            .is_none()
    );
}

#[test]
fn speech_page_device_switch_updates_server_device_and_marks_dirty() {
    let mut harness = harness(Page::Speech, WIDE);
    harness.run();
    assert_eq!(harness.state().window.server.device, Device::Auto);
    assert!(!harness.state().window.server_dirty);

    harness.get_by_role_and_label(Role::RadioGroup, "Device");
    for label in ["Auto", "NPU", "GPU", "CPU"] {
        harness.get_by_role_and_label(Role::RadioButton, label);
    }

    harness
        .get_by_role_and_label(Role::RadioButton, "GPU")
        .click();
    harness.run();
    assert_eq!(harness.state().window.server.device, Device::Gpu);
    assert!(harness.state().window.server_dirty);
}

#[test]
fn appearance_and_about_are_pinned_below_the_main_pages_in_the_sidebar() {
    let mut harness = harness(Page::Shortcuts, WIDE);
    harness.run();
    harness.get_by_role_and_label(Role::TabList, "Pages");
    harness.get_by_role_and_label(Role::TabList, "App");
    let last_main = harness.get_by_role_and_label(Role::Tab, "General").rect();
    let appearance = harness
        .get_by_role_and_label(Role::Tab, "Appearance")
        .rect();
    let about = harness.get_by_role_and_label(Role::Tab, "About").rect();
    assert!(
        appearance.top() > last_main.bottom() + 20.0,
        "Appearance ({appearance:?}) should be pinned below General ({last_main:?})"
    );
    assert!(
        about.top() >= appearance.bottom(),
        "About ({about:?}) should sit below Appearance ({appearance:?})"
    );
}

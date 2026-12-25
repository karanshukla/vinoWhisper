use super::*;
use vino_ui::eframe::egui::accesskit::Role;
use vino_ui::egui_kittest::Harness;
use vino_ui::egui_kittest::kittest::{NodeT, Queryable};

// `show` never lists, reads or spawns, and no test presses a button that runs
// vinowhisper-session.
struct Under {
    window: SessionsWindow,
    styled: bool,
}

fn harness(save_transcripts: bool) -> Harness<'static, Under> {
    Harness::builder().with_size((820.0, 760.0)).build_ui_state(
        |ui, under: &mut Under| {
            let ctx = &ui.ctx().clone();
            if !under.styled {
                theme::apply(ctx);
                under.styled = true;
                ctx.request_repaint();
                return;
            }
            under.window.show(ui);
        },
        Under {
            window: SessionsWindow {
                // Never the user's gui.json.
                settings_path: scratch_settings(),
                ..SessionsWindow::with(save_transcripts)
            },
            styled: false,
        },
    )
}

fn scratch_settings() -> PathBuf {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir()
        .join(format!("vinowhisper-gui-test-{}-{n}", std::process::id()))
        .join("gui.json")
}

const CARD_WITH_SUMMARY: usize = 0;
const CARD_WITHOUT_SUMMARY: usize = 1;

fn listing() -> Listing {
    sessions::parse_listing(
            r#"{"directory": "/t", "auto": true, "model_ready": false, "backfill": 3,
               "sessions": [
                 {"path": "/t/b.vwsession", "name": "b.vwsession", "started": "2026-10-27T14:05:12-04:00",
                  "duration_s": 2530, "source": "system audio", "summary": true, "title": "Local captions talk",
                  "playing": "How NPUs work (Firefox)",
                  "verified": true},
                 {"path": "/t/a.vwsession", "name": "a.vwsession", "started": "2026-10-26T09:00:00-04:00",
                  "duration_s": 40, "source": "microphone", "summary": false, "verified": true}]}"#,
        )
        .unwrap()
}

#[test]
fn the_window_is_named() {
    let mut harness = harness(true);
    harness.run();
    harness.get_by_role_and_label(Role::Heading, "Saved sessions");
    assert_eq!(
        harness.root().accesskit_node().label().as_deref(),
        Some(TITLE)
    );
    harness.get_by_role_and_label(Role::Button, "Settings");
}

#[test]
fn the_app_s_title_bar_puts_the_window_buttons_in_the_list_and_a_session() {
    for app_title_bar in [true, false] {
        let mut harness = harness(true);
        harness.state_mut().window.app_title_bar = app_title_bar;
        harness.state_mut().window.state.lock().unwrap().listing = Some(Ok(listing()));
        harness.run();
        let buttons = |harness: &Harness<'static, Under>| {
            ["Minimise", "Maximise", "Close"].iter().all(|name| {
                harness
                    .query_by_role_and_label(Role::Button, name)
                    .is_some()
            })
        };
        assert_eq!(buttons(&harness), app_title_bar);
        harness.get_by_role_and_label(Role::Button, "Settings");
        harness.state_mut().window.state.lock().unwrap().viewer = Viewer {
            target: Some(Target::parse("/t/b.vwsession#transcript")),
            text: Some(Ok("Hello.".into())),
            ..Viewer::default()
        };
        harness.run();
        assert_eq!(buttons(&harness), app_title_bar);
        harness.get_by_role_and_label(Role::Button, "All sessions");
    }
}

#[test]
fn each_session_is_listed_with_what_it_can_do() {
    let mut harness = harness(false);
    harness.state_mut().window.state.lock().unwrap().listing = Some(Ok(listing()));
    harness.run();
    harness.get_by_label("Download the summary model in Settings (Cleanup).");
    assert_eq!(
        harness
            .query_all_by_role_and_label(Role::Button, "Open settings")
            .count(),
        2
    );
    harness.get_by_role_and_label(Role::Button, "Bundle and summarise 3 transcripts");
    harness.get_by_role_and_label(Role::Heading, "Tuesday 27 October 2026");
    harness.get_by_role_and_label(Role::Heading, "Monday 26 October 2026");
    harness.get_by_label("2 sessions · 42 min");
    harness.get_by_role_and_label(Role::Heading, "Local captions talk");
    harness.get_by_label("14:05 · 42 min · system audio · How NPUs work (Firefox)");
    harness.get_by_role_and_label(Role::Heading, "Microphone recording");
    harness.get_by_label("09:00 · 40 s");
    assert_eq!(
        harness
            .query_all_by_role_and_label(Role::Button, "Transcript")
            .count(),
        2
    );
    harness.get_by_role_and_label(Role::Button, "Summary");
    harness.get_by_role_and_label(Role::Button, "Summarise");
    assert_eq!(
        harness
            .query_all_by_role_and_label(Role::Button, "More")
            .count(),
        2
    );
    assert!(harness.query_by_label("Delete summary").is_none());
    harness.get_by_label("Transcript saving is off. New sessions won't be saved.");
}

#[test]
fn deleting_asks_in_the_card_and_cancel_backs_out() {
    let mut harness = harness(true);
    harness.state_mut().window.state.lock().unwrap().listing = Some(Ok(listing()));
    harness.state_mut().window.confirm_delete = Some("/t/b.vwsession".into());
    harness.run();
    harness.get_by_label("Delete this session and its summary?");
    harness.get_by_role_and_label(Role::Button, "Delete session");
    harness
        .get_by_role_and_label(Role::Button, "Cancel")
        .click();
    harness.run();
    assert!(harness.state().window.confirm_delete.is_none());
    assert!(
        harness
            .query_by_label("Delete this session and its summary?")
            .is_none()
    );
}

#[test]
fn a_summary_opens_with_its_stamps_as_links_and_says_a_model_wrote_it() {
    let mut harness = harness(true);
    {
        let mut state = harness.state_mut().window.state.lock().unwrap();
        state.listing = Some(Ok(listing()));
        state.viewer = Viewer {
                target: Some(Target::parse("/t/b.vwsession#summary")),
                text: Some(Ok(
                    "# Local captions talk\n\nAn overview.\n\n#### Key point (0:02)\n- Runs locally [03:10]\n\n_Machine-written summary._\n".into(),
                )),
                ..Viewer::default()
            };
    }
    harness.run();
    harness.get_by_role_and_label(Role::Button, "All sessions");
    harness.get_by_role_and_label(Role::Button, "Show in folder");
    assert_eq!(
        harness
            .query_all_by_role_and_label(Role::Heading, "Local captions talk")
            .count(),
        1
    );
    harness.get_by_role_and_label(Role::Heading, "Key point (0:02)");
    harness.get_by_role_and_label(Role::Link, "[00:02]");
    harness.get_by_role_and_label(Role::Link, "[03:10]");
    harness.get_by_label("Machine-written summary.");
    let tab = harness.get_by_role_and_label(Role::Tab, "Summary");
    assert_eq!(tab.accesskit_node().is_selected(), Some(true));
}

#[test]
fn a_transcript_opened_at_a_stamp_marks_that_paragraph() {
    let mut harness = harness(true);
    harness.state_mut().window.state.lock().unwrap().viewer = Viewer {
        target: Some(Target::parse("/t/b.vwsession#transcript@01:30")),
        text: Some(Ok(
            "vinoWhisper transcript, x\n\n[00:00] One.\n\n[01:10] Two.\n".into(),
        )),
        ..Viewer::default()
    };
    harness.run();
    harness.get_by_label("01:10");
    harness.get_by_label("Two.");
    assert!(
        harness
            .query_by_label("vinoWhisper transcript, x")
            .is_none()
    );
    assert!(
        harness
            .state()
            .window
            .state
            .lock()
            .unwrap()
            .viewer
            .jumped_to_stamp
    );
}

const TALK: &str = "vinoWhisper transcript, x\n\n\
    [00:00] Speaker 1: What comes to mind when you think of him?\n\n\
    [00:03] Speaker 2: The captain, the man. Funny, and the best in the league at what he does, \
    which is a thing people say a lot and in this case I happen to think that it is true.\n\n\
    [00:20] Speaker 2: Why do people love him?\n\n\
    [00:22] Speaker 3: Look at him.\n\n\
    [00:29] Speaker 4: He hits.\n\n\
    [00:48] Speaker 5: He smiles.\n\n\
    [00:51] Speaker 6: He runs, sort of.\n";

#[test]
fn a_speaker_is_named_once_a_turn_and_apart_from_the_words() {
    let mut harness = harness(true);
    harness.state_mut().window.state.lock().unwrap().viewer = reading("transcript", TALK);
    harness.run();
    harness.get_by_label("Speaker 1");
    harness.get_by_label("Speaker 2");
    harness.get_by_label("Why do people love him?");
}

/// Nordic and Breeze Light, whose pages are far from ours.
fn desktop_palettes() -> [theme::Palette; 2] {
    let c = Color32::from_rgb;
    let nordic = theme::Scheme {
        window: c(59, 66, 82),
        view: c(67, 76, 94),
        button: c(60, 68, 84),
        text: c(216, 222, 233),
        muted: c(102, 106, 115),
        accent: c(143, 188, 187),
    };
    let breeze_light = theme::Scheme {
        window: c(239, 240, 241),
        view: c(255, 255, 255),
        button: c(252, 252, 252),
        text: c(35, 38, 41),
        muted: c(112, 125, 138),
        accent: c(61, 174, 233),
    };
    [nordic, breeze_light].map(|scheme| theme::Palette::from_scheme(&scheme).unwrap())
}

#[test]
fn every_speaker_colour_can_be_read_on_the_page() {
    let [nordic, breeze_light] = desktop_palettes();
    for (page, colors, ours) in [
        (theme::DARK, viewer::SPEAKERS_ON_DARK, true),
        (theme::LIGHT, viewer::SPEAKERS_ON_LIGHT, true),
        (nordic, viewer::SPEAKERS_ON_DARK, false),
        (breeze_light, viewer::SPEAKERS_ON_LIGHT, false),
    ] {
        for color in colors {
            let shown = viewer::readable_on_the_page(color, &page);
            assert!(!ours || shown == color, "{color:?} is changed on ours");
            // A paragraph opened at its stamp sits on `tint`.
            for ground in [page.bg, page.bg.blend(page.tint)] {
                let ratio = viewer::contrast(shown, ground);
                assert!(ratio >= 4.5, "{shown:?} on {ground:?}: {ratio:.2}");
            }
        }
    }
}

#[test]
fn a_session_being_summarised_says_so_and_cannot_be_asked_again() {
    let mut harness = harness(true);
    let mut working = listing();
    working.current = Some("/t/a.vwsession".into());
    working.queued = vec!["/t/b.vwsession".into()];
    harness.state_mut().window.state.lock().unwrap().listing = Some(Ok(working));
    harness.run_steps(2);
    harness.get_by_label("Summarising…");
    harness.get_by_label("Queued");
    let button = harness.get_by_role_and_label(Role::Button, "Summarise");
    assert!(button.accesskit_node().is_disabled());
}

fn reading(fragment: &str, text: &str) -> Viewer {
    Viewer {
        target: Some(Target::parse(&format!("/t/b.vwsession#{fragment}"))),
        text: Some(Ok(text.into())),
        ..Viewer::default()
    }
}

fn until_exported(harness: &mut Harness<'static, Under>) {
    for _ in 0..500 {
        harness.step();
        if harness
            .state()
            .window
            .state
            .lock()
            .unwrap()
            .exported
            .is_some()
        {
            harness.run();
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("the export never finished");
}

fn exporter_answering(
    harness: &mut Harness<'static, Under>,
    answer: Result<Option<Exported>, String>,
) -> Arc<Mutex<Vec<ExportRequest>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&seen);
    harness.state_mut().window.exporter = Arc::new(move |request| {
        recorded.lock().unwrap().push(request.clone());
        answer.clone()
    });
    seen
}

fn is_on(harness: &Harness<'static, Under>, label: &str) -> bool {
    harness
        .get_by_role_and_label(Role::RadioButton, label)
        .accesskit_node()
        .toggled()
        == Some(egui::accesskit::Toggled::True)
}

#[test]
fn export_in_the_viewer_follows_the_tab_and_says_where_it_went() {
    let mut harness = harness(true);
    let seen = exporter_answering(
        &mut harness,
        Ok(Some(Exported {
            path: "/d/2026-10-27 Local captions talk.odt".into(),
            state: "written".into(),
            ..Exported::default()
        })),
    );
    {
        let mut state = harness.state_mut().window.state.lock().unwrap();
        state.listing = Some(Ok(listing()));
        state.viewer = reading("summary", "# Local captions talk\n\nText.\n");
    }
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Export…")
        .click();
    harness.run();
    harness.get_by_role_and_label(Role::Heading, "Export");
    assert!(is_on(&harness, "Summary"));
    assert!(is_on(&harness, "Markdown"));
    harness
        .get_by_role_and_label(Role::RadioButton, "Document (.odt)")
        .click();
    harness.run();
    harness.get_by_label("For LibreOffice, Word, and Google Docs.");
    harness.get_by_role_and_label(Role::Button, "Save…").click();
    until_exported(&mut harness);
    assert_eq!(
        *seen.lock().unwrap(),
        [ExportRequest {
            path: "/t/b.vwsession".into(),
            scope: Scope::Summary,
            format: Format::Odt,
        }]
    );
    assert!(harness.state().window.export_dialog.is_none());
    harness.get_by_label("Exported to /d/2026-10-27 Local captions talk.odt.");
    // The header's and the notice's.
    assert_eq!(
        harness
            .query_all_by_role_and_label(Role::Button, "Show in folder")
            .count(),
        2
    );
    harness
        .get_by_role_and_label(Role::Button, "Dismiss")
        .click();
    harness.run();
    assert!(
        harness
            .state()
            .window
            .state
            .lock()
            .unwrap()
            .exported
            .is_none()
    );
}

#[test]
fn export_from_a_card_offers_only_the_transcript_without_a_summary_and_cancels() {
    let mut harness = harness(true);
    let seen = exporter_answering(&mut harness, Ok(None));
    harness.state_mut().window.state.lock().unwrap().listing = Some(Ok(listing()));
    harness.run();
    harness
        .query_all_by_role_and_label(Role::Button, "More")
        .nth(CARD_WITHOUT_SUMMARY)
        .unwrap()
        .click();
    harness.run();
    harness.get_by_label("Export…").click();
    harness.run();
    harness.get_by_label("Transcript only — no summary yet.");
    assert!(
        harness
            .query_by_role_and_label(Role::RadioButton, "Summary")
            .is_none()
    );
    let dialog = harness.state().window.export_dialog.clone().unwrap();
    assert_eq!(dialog.path, PathBuf::from("/t/a.vwsession"));
    assert_eq!(dialog.scope, Scope::Transcript);
    harness
        .get_by_role_and_label(Role::Button, "Cancel")
        .click();
    harness.run();
    assert!(harness.state().window.export_dialog.is_none());
    assert!(seen.lock().unwrap().is_empty());

    harness
        .query_all_by_role_and_label(Role::Button, "More")
        .nth(CARD_WITH_SUMMARY)
        .unwrap()
        .click();
    harness.run();
    harness.get_by_label("Export…").click();
    harness.run();
    assert!(is_on(&harness, "Both"));
}

#[test]
fn without_a_save_dialog_the_notice_says_where_it_went_and_what_was_left_out() {
    let mut harness = harness(true);
    exporter_answering(
        &mut harness,
        Ok(Some(Exported {
            path: "/home/me/Documents/vinoWhisper/2026-10-26 Transcript.md".into(),
            summary_missing: true,
            saved_without_dialog: true,
            ..Exported::default()
        })),
    );
    harness.state_mut().window.state.lock().unwrap().listing = Some(Ok(listing()));
    harness.state_mut().window.export_dialog = Some(ExportDialog {
        path: "/t/a.vwsession".into(),
        scope: Scope::Both,
        format: Format::Markdown,
        has_summary: true,
    });
    harness.run();
    harness.get_by_role_and_label(Role::Button, "Save…").click();
    until_exported(&mut harness);
    harness.get_by_label(
        "No save dialog available. Saved to \
         /home/me/Documents/vinoWhisper/2026-10-26 Transcript.md. \
         Transcript only — no summary yet.",
    );
    harness.get_by_role_and_label(Role::Button, "Show in folder");
}

#[test]
fn a_failed_export_says_why_and_a_cancelled_one_says_nothing() {
    let mut harness = harness(true);
    exporter_answering(&mut harness, Err("/d/x.md already exists".into()));
    harness.state_mut().window.state.lock().unwrap().listing = Some(Ok(listing()));
    let dialog = ExportDialog {
        path: "/t/a.vwsession".into(),
        scope: Scope::Transcript,
        format: Format::Markdown,
        has_summary: false,
    };
    harness.state_mut().window.export_dialog = Some(dialog.clone());
    harness.run();
    harness.get_by_role_and_label(Role::Button, "Save…").click();
    until_exported(&mut harness);
    harness.get_by_label("Export failed: /d/x.md already exists");

    exporter_answering(&mut harness, Ok(None));
    harness.state_mut().window.export_dialog = Some(dialog);
    harness.run();
    harness.get_by_role_and_label(Role::Button, "Save…").click();
    for _ in 0..500 {
        harness.step();
        if !harness.state().window.state.lock().unwrap().exporting {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    harness.run();
    assert!(
        harness
            .state()
            .window
            .state
            .lock()
            .unwrap()
            .exported
            .is_none()
    );
    assert!(harness.query_by_label_contains("Export failed").is_none());
}

#[test]
fn copy_puts_the_part_on_screen_on_the_clipboard() {
    let text = "vinoWhisper transcript, x\n\n[00:00] One.\n";
    let mut harness = harness(true);
    harness.state_mut().window.state.lock().unwrap().viewer = reading("transcript", text);
    harness.run();
    harness.get_by_role_and_label(Role::Button, "Copy").click();
    harness.step();
    assert!(
        harness
            .output()
            .platform_output
            .commands
            .contains(&egui::OutputCommand::CopyText(text.into()))
    );
    harness.run();
    harness.get_by_role_and_label(Role::Button, "Copied");
}

#[test]
fn there_is_nothing_to_copy_until_the_text_is_in() {
    let mut harness = harness(true);
    harness.state_mut().window.state.lock().unwrap().viewer = Viewer {
        text: None,
        ..reading("transcript", "vinoWhisper transcript, x\n\n[00:00] One.\n")
    };
    harness.run();
    let copy = harness.get_by_role_and_label(Role::Button, "Copy");
    assert!(copy.accesskit_node().is_disabled());
}

// A stand-in for `vinospeak --file BUNDLE --part PART`.
fn fake_speaker(body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "vinowhisper-fake-vinospeak-{}-{n}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("vinospeak");
    let script = format!("#!/bin/sh\ncd '{}'\n{body}\n", dir.display());
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn viewing_summary(harness: &mut Harness<'static, Under>) {
    let mut state = harness.state_mut().window.state.lock().unwrap();
    state.listing = Some(Ok(listing()));
    state.viewer = Viewer {
        target: Some(Target::parse("/t/b.vwsession#summary")),
        text: Some(Ok("# Local captions talk\n\nText.\n".into())),
        ..Viewer::default()
    };
}

fn until(harness: &mut Harness<'static, Under>, done: impl Fn(&Under) -> bool) {
    for _ in 0..400 {
        harness.step();
        if done(harness.state()) {
            harness.run();
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("gave up waiting");
}

#[test]
fn read_aloud_is_not_offered_without_vinospeak() {
    let mut harness = harness(true);
    viewing_summary(&mut harness);
    harness.run();
    assert!(harness.query_by_label("Read aloud").is_none());
    harness.state_mut().window.state.lock().unwrap().viewer = Viewer::default();
    harness.run();
    harness
        .query_all_by_role_and_label(Role::Button, "More")
        .next()
        .unwrap()
        .click();
    harness.run();
    harness.get_by_label("Show in folder");
    assert!(harness.query_by_label("Read aloud").is_none());
}

#[test]
fn read_aloud_turns_to_stop_while_it_reads_and_back_when_it_ends() {
    let speaker = fake_speaker("echo \"$@\" > args\nsleep 0.5");
    let args = speaker.with_file_name("args");
    let mut harness = harness(true);
    harness.state_mut().window.speaker = Some(speaker);
    viewing_summary(&mut harness);
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Read aloud")
        .click();
    harness.run();
    harness.get_by_role_and_label(Role::Button, "Stop");
    until(&mut harness, |under| under.window.reading.is_none());
    harness.get_by_role_and_label(Role::Button, "Read aloud");
    assert_eq!(
        std::fs::read_to_string(&args).unwrap(),
        "--file /t/b.vwsession --part summary\n"
    );
    assert!(harness.state().window.read_error.is_none());
}

#[test]
fn stop_ends_the_reading_and_whatever_it_started() {
    let speaker = fake_speaker("echo $$ > pid\nsleep 30 &\necho $! > child\nwait");
    let dir = speaker.parent().unwrap().to_path_buf();
    let mut harness = harness(true);
    harness.state_mut().window.speaker = Some(speaker);
    viewing_summary(&mut harness);
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Read aloud")
        .click();
    harness.run();
    let pids: Vec<String> = ["pid", "child"]
        .iter()
        .map(|name| {
            for _ in 0..200 {
                match std::fs::read_to_string(dir.join(name)) {
                    Ok(pid) if pid.ends_with('\n') => return pid.trim().to_owned(),
                    _ => std::thread::sleep(Duration::from_millis(10)),
                }
            }
            panic!("the fake never wrote {name}");
        })
        .collect();
    harness.get_by_role_and_label(Role::Button, "Stop").click();
    harness.run();
    assert!(harness.state().window.reading.is_none());
    harness.get_by_role_and_label(Role::Button, "Read aloud");
    for pid in pids {
        let proc = PathBuf::from(format!("/proc/{pid}"));
        for _ in 0..300 {
            // Gone, or a zombie its parent has not reaped yet.
            let state = std::fs::read_to_string(proc.join("stat")).unwrap_or_default();
            if state.is_empty() || state.contains(") Z ") {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let state = std::fs::read_to_string(proc.join("stat")).unwrap_or_default();
        assert!(
            state.is_empty() || state.contains(") Z "),
            "{pid} still runs"
        );
    }
    assert!(harness.state().window.read_error.is_none());
}

#[test]
fn an_old_vinospeak_says_to_update_it() {
    let speaker = fake_speaker(
        "echo 'usage: vinospeak [-h] [--file FILE]' >&2\n\
             echo 'vinospeak: error: unrecognized arguments: --part summary' >&2\nexit 2",
    );
    let mut harness = harness(true);
    harness.state_mut().window.speaker = Some(speaker);
    viewing_summary(&mut harness);
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Read aloud")
        .click();
    until(&mut harness, |under| under.window.reading.is_none());
    harness.get_by_label("Reading aloud stopped: Update vinoSpeak to read sessions aloud.");
    harness
        .get_by_role_and_label(Role::Button, "Dismiss")
        .click();
    harness.run();
    assert!(harness.state().window.read_error.is_none());
}

#[test]
fn going_back_to_all_sessions_stops_it_and_a_card_reads_its_summary() {
    let speaker = fake_speaker("echo \"$@\" > args\nexec sleep 30");
    let args = speaker.with_file_name("args");
    let mut harness = harness(true);
    harness.state_mut().window.speaker = Some(speaker);
    viewing_summary(&mut harness);
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Read aloud")
        .click();
    harness.run();
    assert!(harness.state().window.reading.is_some());
    harness
        .get_by_role_and_label(Role::Button, "All sessions")
        .click();
    harness.run();
    assert!(harness.state().window.reading.is_none());

    harness.state_mut().window.state.lock().unwrap().listing = Some(Ok(listing()));
    harness.run();
    let _ = std::fs::remove_file(&args);
    harness
        .query_all_by_role_and_label(Role::Button, "More")
        .next()
        .unwrap()
        .click();
    harness.run();
    harness.get_by_label("Read aloud").click();
    harness.run();
    until(&mut harness, |_| args.exists());
    assert_eq!(
        std::fs::read_to_string(&args).unwrap(),
        "--file /t/b.vwsession --part summary\n"
    );
    harness
        .query_all_by_role_and_label(Role::Button, "More")
        .next()
        .unwrap()
        .click();
    harness.run();
    harness.get_by_label("Stop reading").click();
    harness.run();
    assert!(harness.state().window.reading.is_none());
}

fn importer_answering(
    harness: &mut Harness<'static, Under>,
    events: Vec<ImportEvent>,
    answer: Result<Option<PathBuf>, String>,
) {
    harness.state_mut().window.importer = Arc::new(move |on_event| {
        for event in events.clone() {
            on_event(event);
        }
        answer.clone()
    });
}

fn importing(name: &str, position_s: f64, duration_s: Option<f64>) -> Import {
    Import {
        name: name.to_owned(),
        position_s,
        duration_s,
        ..Import::default()
    }
}

#[test]
fn an_import_that_lost_its_speech_detector_says_so_with_the_result() {
    let mut harness = harness(true);
    importer_answering(
        &mut harness,
        vec![
            ImportEvent::Chosen("lecture.mp3".to_owned()),
            ImportEvent::Warning("the speech detector stopped at 0:05".to_owned()),
        ],
        Ok(Some("/t/c.vwsession".into())),
    );
    harness.state_mut().window.state.lock().unwrap().listing = Some(Ok(listing()));
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Import audio or video…")
        .click();
    until(&mut harness, |under| {
        under.window.state.lock().unwrap().imported.is_some()
    });
    harness.run();
    harness.get_by_label("Imported and queued for summarisation.");
    harness.get_by_label("Import note: the speech detector stopped at 0:05.");
    harness
        .get_by_role_and_label(Role::Button, "Import audio or video…")
        .click();
    until(&mut harness, |under| {
        under.window.state.lock().unwrap().imported.is_some()
    });
    assert_eq!(
        harness
            .state()
            .window
            .state
            .lock()
            .unwrap()
            .import_warnings
            .len(),
        1,
        "one per import, not one more each time"
    );
}

#[test]
fn import_audio_transcribes_the_file_picked_and_offers_its_transcript() {
    let mut harness = harness(true);
    importer_answering(
        &mut harness,
        vec![ImportEvent::Chosen("lecture.mp3".to_owned())],
        Ok(Some("/t/c.vwsession".into())),
    );
    harness.state_mut().window.state.lock().unwrap().listing = Some(Ok(listing()));
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Import audio or video…")
        .click();
    until(&mut harness, |under| {
        under.window.state.lock().unwrap().imported.is_some()
    });
    harness.run();
    harness.get_by_label("Imported and queued for summarisation.");
    assert!(
        harness.state().window.state.lock().unwrap().relist,
        "the window's next frame lists again"
    );
    harness.get_by_role_and_label(Role::Button, "Transcript of the import");
    assert_eq!(
        harness.state().window.state.lock().unwrap().imported,
        Some(Ok(PathBuf::from("/t/c.vwsession")))
    );
}

#[test]
fn an_import_under_way_says_how_far_it_is_and_cannot_be_started_twice() {
    let mut harness = harness(true);
    {
        let mut state = harness.state_mut().window.state.lock().unwrap();
        state.listing = Some(Ok(listing()));
        state.import = Some(importing("lecture.mp3", 750.0, Some(2700.0)));
    }
    harness.run();
    harness.get_by_label("lecture.mp3");
    harness.get_by_label("Transcribing");
    harness.get_by_label("12:30 of 45:00");
    let button = harness.get_by_role_and_label(Role::Button, "Import audio or video…");
    assert!(button.accesskit_node().is_disabled());
}

#[test]
fn an_import_that_labels_speakers_says_which_of_its_two_steps_it_is_on() {
    let mut harness = harness(true);
    harness.state_mut().window.state.lock().unwrap().listing = Some(Ok(listing()));
    harness.state_mut().window.state.lock().unwrap().import = Some(Import {
        finding_speakers: true,
        labels_speakers: true,
        ..importing("call.mp3", 750.0, Some(2700.0))
    });
    harness.run();
    harness.get_by_label("Step 1 of 2: finding speakers");
    harness
        .state_mut()
        .window
        .state
        .lock()
        .unwrap()
        .import
        .as_mut()
        .unwrap()
        .finding_speakers = false;
    harness.run();
    harness.get_by_label("Step 2 of 2: transcribing");
}

#[test]
fn without_ffprobe_an_import_says_only_how_far_it_has_got() {
    let mut harness = harness(true);
    harness.state_mut().window.state.lock().unwrap().listing = Some(Ok(listing()));
    harness.state_mut().window.state.lock().unwrap().import =
        Some(importing("lecture.mp3", 750.0, None));
    harness.run();
    harness.get_by_label("12:30 done");
}

#[test]
fn before_the_dialog_answers_the_import_names_no_file() {
    let mut harness = harness(true);
    harness.state_mut().window.state.lock().unwrap().listing = Some(Ok(listing()));
    harness.state_mut().window.state.lock().unwrap().import = Some(Import::default());
    harness.run();
    harness.get_by_label("Waiting for file dialog…");
}

#[test]
fn cancel_marks_the_import_and_its_ending_is_not_reported_as_a_failure() {
    let mut harness = harness(true);
    {
        let mut state = harness.state_mut().window.state.lock().unwrap();
        state.listing = Some(Ok(listing()));
        // No pid: nothing real to signal.
        state.import = Some(importing("lecture.mp3", 10.0, Some(60.0)));
    }
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Cancel")
        .click();
    harness.run();
    harness.get_by_label("Stopping…");
    assert!(
        harness
            .state()
            .window
            .state
            .lock()
            .unwrap()
            .import
            .as_ref()
            .unwrap()
            .cancelled
    );
}

#[test]
fn a_failed_import_says_why_and_a_closed_dialog_says_nothing() {
    let mut harness = harness(true);
    importer_answering(
        &mut harness,
        vec![ImportEvent::Chosen("quiet.wav".to_owned())],
        Err("no speech found in quiet.wav; nothing was saved".to_owned()),
    );
    harness.state_mut().window.state.lock().unwrap().listing = Some(Ok(listing()));
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Import audio or video…")
        .click();
    until(&mut harness, |under| {
        under.window.state.lock().unwrap().imported.is_some()
    });
    harness.run();
    harness.get_by_label("Import failed: no speech found in quiet.wav; nothing was saved");
    assert!(!harness.state().window.state.lock().unwrap().relist);
    harness
        .get_by_role_and_label(Role::Button, "Dismiss")
        .click();
    harness.run();

    importer_answering(&mut harness, Vec::new(), Ok(None));
    harness
        .get_by_role_and_label(Role::Button, "Import audio or video…")
        .click();
    until(&mut harness, |under| {
        under.window.state.lock().unwrap().import.is_none()
    });
    harness.run();
    assert!(harness.query_by_label_contains("Import failed").is_none());
    assert!(
        harness
            .query_by_label_contains("Imported and queued")
            .is_none()
    );
}

#[test]
fn a_narrow_window_keeps_import_as_a_named_plus_button() {
    let mut harness = harness(true);
    harness.state_mut().window.state.lock().unwrap().listing = Some(Ok(listing()));
    harness.set_size(egui::vec2(340.0, 560.0));
    harness.run();
    harness.get_by_role_and_label(Role::Button, "Import audio or video…");
    assert!(harness.query_by_label("Import audio or video…").is_some());
    harness.get_by_role_and_label(Role::Heading, "Saved sessions");
}

#[test]
fn a_narrow_row_moves_its_buttons_into_the_menu() {
    let mut harness = harness(true);
    harness.state_mut().window.state.lock().unwrap().listing = Some(Ok(listing()));
    harness.set_size(egui::vec2(340.0, 700.0));
    harness.run();
    assert!(harness.query_by_label("Transcript").is_none());
    assert!(harness.query_by_label("Summarise").is_none());
    let more = harness
        .query_all_by_role_and_label(Role::Button, "More")
        .nth(CARD_WITHOUT_SUMMARY)
        .unwrap();
    assert!(more.rect().max.x <= 340.0);
    more.click();
    harness.run();
    harness.get_by_label("Transcript");
    harness.get_by_label("Summarise");
    assert!(harness.query_by_label("Summary").is_none());
}

#[test]
fn a_narrow_delete_still_asks_its_whole_question() {
    let mut harness = harness(true);
    harness.state_mut().window.state.lock().unwrap().listing = Some(Ok(listing()));
    harness.state_mut().window.confirm_delete = Some("/t/b.vwsession".into());
    harness.set_size(egui::vec2(340.0, 700.0));
    harness.run();
    let question = harness
        .get_by_label("Delete this session and its summary?")
        .rect();
    let button = harness
        .get_by_role_and_label(Role::Button, "Delete session")
        .rect();
    assert!(question.width() > 180.0, "{question:?}");
    assert!(button.min.y >= question.max.y, "{button:?} {question:?}");
}

// The bundles do not exist, so opening one only fails to read it.
#[test]
fn a_click_anywhere_on_a_row_opens_its_summary_or_else_its_transcript() {
    for (facts, target) in [
        (
            "14:05 · 42 min · system audio · How NPUs work (Firefox)",
            "/t/b.vwsession#summary",
        ),
        ("09:00 · 40 s", "/t/a.vwsession#transcript"),
    ] {
        let mut harness = harness(true);
        harness.state_mut().window.state.lock().unwrap().listing = Some(Ok(listing()));
        harness.run();
        let at = harness.get_by_label(facts).rect().center();
        click_at(&mut harness, at);
        let state = harness.state().window.state.lock().unwrap().clone();
        assert_eq!(state.viewer.target, Some(Target::parse(target)));
    }
}

#[test]
fn a_click_on_a_row_being_deleted_opens_nothing() {
    let mut harness = harness(true);
    harness.state_mut().window.state.lock().unwrap().listing = Some(Ok(listing()));
    harness.state_mut().window.confirm_delete = Some("/t/b.vwsession".into());
    harness.run();
    let question = harness.get_by_label("Delete this session and its summary?");
    let at = question.rect().center();
    click_at(&mut harness, at);
    let state = harness.state().window.state.lock().unwrap().clone();
    assert_eq!(state.viewer.target, None);
}

fn click_at(harness: &mut Harness<'static, Under>, at: egui::Pos2) {
    harness.hover_at(at);
    harness.step();
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        harness.step();
    }
}

#[test]
fn the_viewer_s_subtitle_is_not_clipped() {
    let mut harness = harness(true);
    viewing_summary(&mut harness);
    harness.run();
    let subtitle = harness
        .get_by_label("2026-10-27 14:05 · 42 min · system audio · How NPUs work (Firefox)")
        .rect();
    let tab = harness.get_by_role_and_label(Role::Tab, "Summary").rect();
    assert!(
        subtitle.height() > 12.0 && subtitle.max.y <= tab.min.y,
        "{subtitle:?} {tab:?}"
    );
}

fn opener_answering(
    harness: &mut Harness<'static, Under>,
    answer: Result<Option<Opened>, String>,
) -> Arc<Mutex<Vec<ExportRequest>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&seen);
    harness.state_mut().window.opener = Arc::new(move |request| {
        recorded.lock().unwrap().push(request.clone());
        answer.clone()
    });
    seen
}

fn until_opened(harness: &mut Harness<'static, Under>) {
    for _ in 0..500 {
        harness.step();
        if !harness.state().window.state.lock().unwrap().opening {
            harness.run();
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("opening never finished");
}

fn opened(path: &str, state: &str) -> Opened {
    Opened {
        exported: Exported {
            path: path.into(),
            state: state.into(),
            ..Exported::default()
        },
        by_xdg_open: true,
    }
}

#[test]
fn open_in_sends_the_tab_being_read_to_the_last_app_picked() {
    let mut harness = harness(true);
    let seen = opener_answering(
        &mut harness,
        Ok(Some(opened(
            "/d/2026-10-27 Local captions talk.odt",
            "written",
        ))),
    );
    {
        let mut state = harness.state_mut().window.state.lock().unwrap();
        state.listing = Some(Ok(listing()));
        state.viewer = reading("summary", "# Local captions talk\n\nText.\n");
    }
    harness.run();
    harness.get_by_role_and_label(Role::Button, "Open in…");
    harness
        .get_by_role_and_label(Role::Button, "Open in word processor")
        .click();
    until_opened(&mut harness);
    assert_eq!(
        *seen.lock().unwrap(),
        [ExportRequest {
            path: "/t/b.vwsession".into(),
            scope: Scope::Summary,
            format: Format::Odt,
        }]
    );
    harness.get_by_label("Opened /d/2026-10-27 Local captions talk.odt.");
    assert!(
        !harness.state().window.settings_path.exists(),
        "using the remembered app writes nothing"
    );
}

#[test]
fn the_app_picked_from_the_menu_is_remembered_in_the_settings() {
    let mut harness = harness(true);
    let seen = opener_answering(&mut harness, Ok(None));
    harness.state_mut().window.state.lock().unwrap().viewer =
        reading("transcript", "[00:00] One.\n");
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Open in…")
        .click();
    harness.run();
    harness.get_by_label("Text editor").click();
    until_opened(&mut harness);
    assert_eq!(seen.lock().unwrap()[0].format, Format::Markdown);
    assert_eq!(seen.lock().unwrap()[0].scope, Scope::Transcript);
    assert!(
        harness.query_by_label_contains("Opened").is_none(),
        "a closed app chooser says nothing"
    );
    harness.get_by_role_and_label(Role::Button, "Open in text editor");

    let path = harness.state().window.settings_path.clone();
    assert_eq!(Settings::load_from(&path).open_in, OpenIn::TextEditor);
    let mut next = SessionsWindow::with(true);
    next.open_in = Settings::load_from(&path).open_in;
    assert_eq!(next.open_in, OpenIn::TextEditor);
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn open_in_is_off_on_the_summary_tab_of_a_session_with_no_summary() {
    let mut harness = harness(true);
    {
        let mut state = harness.state_mut().window.state.lock().unwrap();
        state.listing = Some(Ok(listing()));
        state.viewer = Viewer {
            target: Some(Target::parse("/t/a.vwsession#summary")),
            text: Some(Err("a.vwsession has no summary yet".into())),
            ..Viewer::default()
        };
    }
    harness.run();
    let button = harness.get_by_role_and_label(Role::Button, "Open in word processor");
    assert!(button.accesskit_node().is_disabled());
    let menu = harness.get_by_role_and_label(Role::Button, "Open in…");
    assert!(menu.accesskit_node().is_disabled());

    harness.state_mut().window.state.lock().unwrap().viewer =
        reading("transcript", "[00:00] One.\n");
    harness.run();
    let button = harness.get_by_role_and_label(Role::Button, "Open in word processor");
    assert!(!button.accesskit_node().is_disabled());
}

#[test]
fn an_edited_copy_is_opened_as_it_is_and_the_notice_says_so() {
    let mut harness = harness(true);
    opener_answering(
        &mut harness,
        Ok(Some(opened("/d/2026-10-26 Transcript.md", "edited"))),
    );
    harness.state_mut().window.state.lock().unwrap().listing = Some(Ok(listing()));
    harness.run();
    harness
        .query_all_by_role_and_label(Role::Button, "More")
        .nth(CARD_WITHOUT_SUMMARY)
        .unwrap()
        .click();
    harness.run();
    harness.get_by_label("Open in word processor");
    harness.get_by_label("Open in text editor").click();
    until_opened(&mut harness);
    harness.get_by_label(
        "Opened your edited copy at /d/2026-10-26 Transcript.md. Use Export… for a fresh copy.",
    );
}

#[test]
fn a_failure_to_open_says_why() {
    let mut harness = harness(true);
    opener_answering(
        &mut harness,
        Err("xdg-open found no app for /d/x.odt".into()),
    );
    harness.state_mut().window.state.lock().unwrap().viewer =
        reading("transcript", "[00:00] One.\n");
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Open in word processor")
        .click();
    until_opened(&mut harness);
    harness.get_by_label("Could not open file: xdg-open found no app for /d/x.odt");
}

#[test]
fn a_long_viewer_subtitle_does_not_overlap_the_header_actions() {
    let mut harness = harness(true);
    let long_listing = sessions::parse_listing(
        r#"{"directory": "/t", "auto": true, "model_ready": true, "backfill": 0,
           "sessions": [
             {"path": "/t/b.vwsession", "name": "b.vwsession", "started": "2026-11-27T21:28:00-08:00",
              "duration_s": 44, "source": "system audio", "summary": true, "title": "Trade & Bases",
              "playing": "JAYS SIGN JAZZ CHISHOLM by Gate 14 Podcast (Chrome)",
              "verified": true}]}"#,
    )
    .unwrap();
    {
        let mut state = harness.state_mut().window.state.lock().unwrap();
        state.listing = Some(Ok(long_listing));
        state.viewer = Viewer {
            target: Some(Target::parse("/t/b.vwsession#transcript")),
            text: Some(Ok("[00:02] Hello world.\n".into())),
            ..Viewer::default()
        };
    }
    harness.run();
    let subtitle = harness
        .get_by_label(
            "2026-11-27 21:28 · 44 s · system audio · JAYS SIGN JAZZ CHISHOLM by Gate 14 Podcast (Chrome)",
        )
        .rect();
    let open_in = harness
        .get_by_role_and_label(Role::Button, "Open in word processor")
        .rect();
    assert!(
        subtitle.max.x <= open_in.min.x + 1.0,
        "subtitle {subtitle:?} overlapped action button {open_in:?}"
    );
}

#[test]
fn escape_closes_confirm_delete_then_export_dialog_then_viewer() {
    let mut harness = harness(true);
    {
        let mut state = harness.state_mut().window.state.lock().unwrap();
        state.listing = Some(Ok(listing()));
        state.viewer = reading("transcript", "[00:00] One.\n");
    }
    harness.state_mut().window.confirm_delete = Some("/t/b.vwsession".into());
    harness.state_mut().window.export_dialog = Some(ExportDialog {
        path: "/t/b.vwsession".into(),
        scope: Scope::Transcript,
        format: Format::Markdown,
        has_summary: false,
    });
    harness.run();

    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.state().window.confirm_delete.is_none());
    assert!(harness.state().window.export_dialog.is_some());
    assert!(
        harness
            .state()
            .window
            .state
            .lock()
            .unwrap()
            .viewer
            .target
            .is_some()
    );

    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.state().window.export_dialog.is_none());
    assert!(
        harness
            .state()
            .window
            .state
            .lock()
            .unwrap()
            .viewer
            .target
            .is_some()
    );

    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(
        harness
            .state()
            .window
            .state
            .lock()
            .unwrap()
            .viewer
            .target
            .is_none()
    );
}

use std::sync::OnceLock;

use ksni::menu::{CheckmarkItem, RadioGroup, RadioItem, StandardItem, Submenu};
use ksni::{Category, MenuItem, ToolTip};
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use vino_ui::tray::MenuIcon;

use crate::APP_ID;
use crate::app::Command;
use crate::captions::Phase;
use crate::dictation::Recent;
use crate::icon;
use crate::settings::Source;
use crate::shortcut::State as ShortcutState;

pub type Handle = ksni::blocking::Handle<Tray>;

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub visible: bool,
    pub source: Source,
    pub status: String,
    pub dictation: Option<String>,
    pub shortcut: ShortcutState,
    pub passive: bool,
    pub autostart: bool,
    pub recent: Recent,
    /// A newer release, while reminders are on.
    pub update: Option<String>,
}

pub struct Tray {
    tx: Sender<Command>,
    view: View,
}

impl Tray {
    pub fn new(tx: Sender<Command>, view: View) -> Tray {
        Tray { tx, view }
    }

    fn send(&self, command: Command) {
        let _ = self.tx.send(command);
    }
}

pub fn spawn(tray: Tray) -> Option<Handle> {
    use ksni::blocking::TrayMethods;
    // Assumed, not checked: at login this can start before Plasma's tray does. A Flatpak
    // may not own the item's well-known name, so there it registers under its unique one.
    match tray
        .disable_dbus_name(crate::settings::sandbox::flatpak_id().is_some())
        .assume_sni_available(true)
        .spawn()
    {
        Ok(handle) => Some(handle),
        Err(err) => {
            eprintln!(
                "[vinowhisper-tray] no tray icon ({err}); the overlay and the shortcut still work"
            );
            None
        }
    }
}

pub fn show(handle: &Handle, view: View) {
    handle.update(move |tray| tray.view = view);
}

pub fn caption_status(
    visible: bool,
    phase: &Phase,
    device: Option<&str>,
    degraded: bool,
) -> String {
    if !visible {
        return "Captions hidden".into();
    }
    match phase {
        Phase::Starting => "Captions starting".into(),
        Phase::Live => match (device, degraded) {
            (Some(device), true) => {
                format!("Captions live on {device} (higher lag than NPU)")
            }
            (Some(device), false) => format!("Captions live on {device}"),
            (None, _) => "Captions live".into(),
        },
        Phase::Stopped => "Captions stopped".into(),
        Phase::Failed(message) => format!("Captions stopped: {message}"),
    }
}

fn tool_tip_text(view: &View) -> String {
    match &view.dictation {
        Some(dictation) => format!("{dictation}\n{}", view.status),
        None => view.status.clone(),
    }
}

fn source_name(source: Source) -> &'static str {
    match source {
        Source::Output => "System audio",
        Source::Mic => "Microphone",
        Source::Both => "Microphone and system audio",
    }
}

const LABEL_CHARS: usize = 40;

fn recent_label(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let shown = if flat.chars().count() > LABEL_CHARS {
        let head: String = flat.chars().take(LABEL_CHARS - 1).collect();
        format!("{}…", head.trim_end())
    } else {
        flat
    };
    escape_access_keys(&shown)
}

// ksni takes "_" as an access-key marker (pinned by `tests::underscores_in_a_label_are_escaped`).
fn escape_access_keys(label: &str) -> String {
    label.replace('_', "__")
}

fn recent_menu(recent: &Recent) -> MenuItem<Tray> {
    let mut submenu: Vec<MenuItem<Tray>> = recent
        .items()
        .map(|(id, text)| {
            StandardItem {
                label: recent_label(text),
                activate: Box::new(move |tray: &mut Tray, _| tray.send(Command::CopyRecent(id))),
                ..Default::default()
            }
            .into()
        })
        .collect();
    if recent.is_empty() {
        submenu.push(
            StandardItem {
                label: "None yet".into(),
                enabled: false,
                ..Default::default()
            }
            .into(),
        );
    } else {
        submenu.push(MenuItem::Separator);
        submenu.push(
            StandardItem {
                label: "Clear".into(),
                icon_name: MenuIcon::Clear.name().into(),
                activate: Box::new(|tray: &mut Tray, _| tray.send(Command::ClearRecent)),
                ..Default::default()
            }
            .into(),
        );
    }
    submenu.push(MenuItem::Separator);
    submenu.push(
        StandardItem {
            label: "Add to dictionary…".into(),
            activate: Box::new(|tray: &mut Tray, _| tray.send(Command::OpenVocabulary)),
            ..Default::default()
        }
        .into(),
    );
    Submenu {
        label: "Recent dictations".into(),
        icon_name: MenuIcon::Recent.name().into(),
        submenu,
        ..Default::default()
    }
    .into()
}

fn tray_status(passive: bool) -> ksni::Status {
    if passive {
        ksni::Status::Passive
    } else {
        ksni::Status::Active
    }
}

fn dictate_label(state: &ShortcutState) -> String {
    match state {
        ShortcutState::Bound { dictate, .. } if !dictate.is_empty() => {
            format!("Dictate ({dictate}) — hold or tap")
        }
        _ => "Dictate: no shortcut (Settings → Shortcuts)".into(),
    }
}

fn radio_menu<T: Copy + PartialEq + Send + Sync + 'static>(
    label: &str,
    icon: MenuIcon,
    options: &'static [T],
    selected: T,
    name: fn(T) -> &'static str,
    command: fn(T) -> Command,
) -> MenuItem<Tray> {
    Submenu {
        label: label.into(),
        icon_name: icon.name().into(),
        submenu: vec![
            RadioGroup {
                selected: options
                    .iter()
                    .position(|option| *option == selected)
                    .unwrap_or(0),
                select: Box::new(move |tray: &mut Tray, index, _| {
                    if let Some(option) = options.get(index) {
                        tray.send(command(*option));
                    }
                }),
                options: options
                    .iter()
                    .map(|option| RadioItem {
                        label: name(*option).into(),
                        ..Default::default()
                    })
                    .collect(),
            }
            .into(),
        ],
        ..Default::default()
    }
    .into()
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "vinowhisper".into()
    }

    fn title(&self) -> String {
        "vinoWhisper".into()
    }

    fn category(&self) -> Category {
        Category::ApplicationStatus
    }

    fn status(&self) -> ksni::Status {
        tray_status(self.view.passive)
    }

    fn icon_name(&self) -> String {
        format!("{APP_ID}-symbolic")
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        static ICONS: OnceLock<Vec<ksni::Icon>> = OnceLock::new();
        ICONS.get_or_init(icon::tray_icons).clone()
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip {
            title: "vinoWhisper".into(),
            description: tool_tip_text(&self.view),
            ..Default::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32, _token: Option<String>) {
        self.send(Command::Toggle);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let mut items = vec![
            CheckmarkItem {
                label: "Show captions".into(),
                checked: self.view.visible,
                activate: Box::new(|tray: &mut Self, _| {
                    tray.send(if tray.view.visible {
                        Command::Hide
                    } else {
                        Command::Show
                    })
                }),
                ..Default::default()
            }
            .into(),
            radio_menu(
                "Listen to",
                MenuIcon::Audio,
                &Source::ALL,
                self.view.source,
                source_name,
                Command::SetSource,
            ),
            MenuItem::Separator,
            recent_menu(&self.view.recent),
            StandardItem {
                label: dictate_label(&self.view.shortcut),
                icon_name: MenuIcon::Keyboard.name().into(),
                enabled: false,
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Settings…".into(),
                icon_name: MenuIcon::Settings.name().into(),
                activate: Box::new(|tray: &mut Self, _| tray.send(Command::OpenSettings)),
                ..Default::default()
            }
            .into(),
            CheckmarkItem {
                label: "Start at login".into(),
                checked: self.view.autostart,
                activate: Box::new(|tray: &mut Self, _| {
                    tray.send(Command::SetAutostart(!tray.view.autostart))
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Quit".into(),
                icon_name: MenuIcon::Quit.name().into(),
                activate: Box::new(|tray: &mut Self, _| tray.send(Command::Quit)),
                ..Default::default()
            }
            .into(),
        ];
        if let Some(tag) = &self.view.update {
            let before_settings = items.len() - UNDER_THE_UPDATE;
            items.insert(before_settings, update_item(tag));
        }
        items
    }
}

/// Settings, Start at login, the separator and Quit.
const UNDER_THE_UPDATE: usize = 4;

fn update_item(tag: &str) -> MenuItem<Tray> {
    StandardItem {
        label: format!("Update to {}…", escape_access_keys(tag)),
        icon_name: MenuIcon::Update.name().into(),
        activate: Box::new(|tray: &mut Tray, _| tray.send(Command::OpenAbout)),
        ..Default::default()
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dictation_key_is_named_or_the_fallback_command_is() {
        let bound = ShortcutState::Bound {
            trigger: "Meta+Alt+C".into(),
            dictate: "Meta+H".into(),
            configurable: true,
        };
        assert!(dictate_label(&bound).contains("Meta+H"));
        assert!(dictate_label(&ShortcutState::Pending).contains("Settings"));
    }

    fn labels(items: &[MenuItem<Tray>]) -> Vec<String> {
        items
            .iter()
            .filter_map(|item| match item {
                MenuItem::Standard(item) => Some(item.label.clone()),
                MenuItem::Checkmark(item) => Some(item.label.clone()),
                MenuItem::Submenu(item) => Some(item.label.clone()),
                _ => None,
            })
            .collect()
    }

    use ksni::Tray as _;
    use smithay_client_toolkit::reexports::calloop::channel;

    fn view() -> View {
        View {
            visible: true,
            source: Source::Output,
            status: caption_status(true, &Phase::Live, Some("NPU"), false),
            dictation: None,
            shortcut: ShortcutState::Pending,
            passive: false,
            autostart: false,
            recent: Recent::default(),
            update: None,
        }
    }

    fn tray(view: View) -> Tray {
        let (tx, _rx) = channel::channel();
        Tray::new(tx, view)
    }

    fn all_labels(items: &[MenuItem<Tray>], out: &mut Vec<String>) {
        for item in items {
            match item {
                MenuItem::Standard(item) => out.push(item.label.clone()),
                MenuItem::Checkmark(item) => out.push(item.label.clone()),
                MenuItem::Submenu(item) => {
                    out.push(item.label.clone());
                    all_labels(&item.submenu, out);
                }
                MenuItem::RadioGroup(group) => {
                    out.extend(group.options.iter().map(|option| option.label.clone()))
                }
                MenuItem::Separator => {}
            }
        }
    }

    #[test]
    fn every_menu_item_has_a_text_label() {
        let mut recent = Recent::default();
        recent.push("hello");
        for view in [
            view(),
            View {
                recent,
                visible: false,
                ..view()
            },
        ] {
            let mut found = Vec::new();
            all_labels(&tray(view).menu(), &mut found);
            assert!(found.len() >= 9, "{found:?}");
            for label in &found {
                assert!(!label.trim().is_empty(), "{found:?}");
            }
        }
    }

    #[test]
    fn on_off_items_are_checkmarks_that_report_their_state() {
        for (visible, autostart) in [(true, false), (false, true)] {
            let menu = tray(View {
                visible,
                autostart,
                ..view()
            })
            .menu();
            let checks: Vec<(String, bool)> = menu
                .iter()
                .filter_map(|item| match item {
                    MenuItem::Checkmark(item) => Some((item.label.clone(), item.checked)),
                    _ => None,
                })
                .collect();
            assert_eq!(
                checks,
                [
                    ("Show captions".to_owned(), visible),
                    ("Start at login".to_owned(), autostart)
                ]
            );
        }
    }

    #[test]
    fn the_source_is_a_radio_group_with_the_current_one_selected() {
        for source in Source::ALL {
            let menu = tray(View { source, ..view() }).menu();
            let listen = menu
                .iter()
                .find_map(|item| match item {
                    MenuItem::Submenu(menu) if menu.label == "Listen to" => Some(menu),
                    _ => None,
                })
                .expect("a Listen to submenu");
            let MenuItem::RadioGroup(group) = &listen.submenu[0] else {
                panic!("a radio group");
            };
            assert_eq!(group.options[group.selected].label, source_name(source));
        }
    }

    #[test]
    fn the_item_is_named_and_every_state_reads_differently() {
        let views = [
            caption_status(false, &Phase::Live, Some("NPU"), false),
            caption_status(true, &Phase::Starting, None, false),
            caption_status(true, &Phase::Live, Some("NPU"), false),
            caption_status(true, &Phase::Live, Some("CPU"), true),
            caption_status(true, &Phase::Stopped, None, false),
            caption_status(true, &Phase::Failed("no audio".into()), None, false),
        ]
        .into_iter()
        .flat_map(|status| {
            [
                None,
                Some("Dictation recording (release the key to finish)".to_owned()),
                Some("Dictation failed: the server stopped".to_owned()),
            ]
            .map(|dictation| View {
                status: status.clone(),
                dictation,
                ..view()
            })
        });
        let mut seen = std::collections::HashSet::new();
        for view in views {
            let tray = tray(view);
            assert_eq!(tray.title(), "vinoWhisper");
            let tip = tray.tool_tip();
            assert_eq!(tip.title, "vinoWhisper");
            assert!(seen.insert(tip.description.clone()), "{}", tip.description);
        }
        assert_eq!(seen.len(), 18);
        assert!(seen.iter().any(|tip| tip.contains("higher lag than NPU")));
        assert!(
            seen.iter()
                .any(|tip| tip.contains("Captions stopped: no audio"))
        );
        assert!(
            seen.iter()
                .any(|tip| tip.starts_with("Dictation recording"))
        );
    }

    #[test]
    fn the_menu_ends_with_quit() {
        let menu = tray(view()).menu();
        let [.., MenuItem::Separator, MenuItem::Standard(quit)] = menu.as_slice() else {
            panic!("the menu should end with a separator, then Quit");
        };
        assert_eq!(quit.label, "Quit");
    }

    #[test]
    fn the_menu_lists_no_other_vinopilot_apps() {
        let menu = tray(view()).menu();
        let mut all = Vec::new();
        all_labels(&menu, &mut all);
        assert!(
            !all.iter().any(|label| label.contains("vinoPilot")
                || label.contains("vinopilot.ca")
                || label == "vinoWatch"),
            "{all:?}"
        );
    }

    #[test]
    fn top_level_actions_and_submenus_carry_an_icon() {
        for item in tray(view()).menu() {
            match item {
                MenuItem::Standard(item) => assert!(!item.icon_name.is_empty(), "{}", item.label),
                MenuItem::Submenu(item) => assert!(!item.icon_name.is_empty(), "{}", item.label),
                _ => {}
            }
        }
    }

    #[test]
    fn an_idle_overlay_asks_to_be_tucked_away() {
        assert_eq!(tray_status(true), ksni::Status::Passive);
        assert_eq!(tray_status(false), ksni::Status::Active);
    }

    #[test]
    fn menu_labels_carry_no_stray_access_key_underscores() {
        let names = Source::ALL.map(source_name);
        for name in names {
            assert!(!name.contains('_'), "{name}");
        }
    }

    fn submenu_labels(item: &MenuItem<Tray>) -> Vec<String> {
        let MenuItem::Submenu(menu) = item else {
            panic!("a submenu");
        };
        labels(&menu.submenu)
    }

    #[test]
    fn an_empty_history_says_none_yet_and_offers_no_clear() {
        let item = recent_menu(&Recent::default());
        assert_eq!(submenu_labels(&item), ["None yet", "Add to dictionary…"]);
        let MenuItem::Submenu(menu) = &item else {
            panic!("a submenu");
        };
        let MenuItem::Standard(none) = &menu.submenu[0] else {
            panic!("a standard item");
        };
        assert!(!none.enabled);
    }

    #[test]
    fn the_history_lists_newest_first_then_clear_and_the_dictionary() {
        let mut recent = Recent::default();
        recent.push("first");
        recent.push("second");
        assert_eq!(
            submenu_labels(&recent_menu(&recent)),
            ["second", "first", "Clear", "Add to dictionary…"]
        );
    }

    #[test]
    fn long_labels_are_cut_and_flattened() {
        let text = format!("one\ntwo {}", "word ".repeat(30));
        let label = recent_label(&text);
        assert!(label.starts_with("one two word"));
        assert!(label.ends_with('…'));
        assert!(label.chars().count() <= LABEL_CHARS);
        assert_eq!(recent_label("short"), "short");
    }

    #[test]
    fn underscores_in_a_label_are_escaped() {
        assert_eq!(recent_label("snake_case"), "snake__case");
    }

    #[test]
    fn a_newer_release_is_one_row_above_settings() {
        let labels = |update: Option<&str>| -> Vec<String> {
            let menu = tray(View {
                update: update.map(str::to_owned),
                ..view()
            })
            .menu();
            menu.iter()
                .filter_map(|item| match item {
                    MenuItem::Standard(item) => Some(item.label.clone()),
                    _ => None,
                })
                .collect()
        };
        assert!(!labels(None).iter().any(|label| label.contains("Update")));
        let shown = labels(Some("v9.0.0"));
        let at = shown.iter().position(|label| label == "Update to v9.0.0…");
        assert_eq!(shown[at.unwrap() + 1], "Settings…");
    }
}

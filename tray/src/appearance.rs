use std::thread;

use ashpd::desktop::settings::{ColorScheme, Settings};
use futures_lite::{StreamExt, future};
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use vino_ui::egui::Theme;
use vino_ui::overlay;

use crate::app::Command;

pub fn before_the_portal_answers() -> Theme {
    overlay::theme_from_portal(None)
}

pub fn follow(tx: Sender<Command>) {
    let spawned = thread::Builder::new()
        .name("portal-appearance".into())
        .spawn(move || {
            if let Err(err) = future::block_on(watch(&tx)) {
                eprintln!("[vinowhisper-tray] cannot follow the desktop's light or dark: {err}");
            }
        });
    if let Err(err) = spawned {
        eprintln!("[vinowhisper-tray] cannot follow the desktop's light or dark: {err}");
    }
}

async fn watch(tx: &Sender<Command>) -> ashpd::Result<()> {
    // Its own connection: the portal refuses to register the app id
    // (shortcut.rs) on one that has already made another portal call.
    let portal = Settings::with_connection(ashpd::zbus::Connection::session().await?).await?;
    let mut changes = portal.receive_color_scheme_changed().await?;
    // A desktop where nothing set it yet has no value to read, only changes.
    let mut scheme = match portal.color_scheme().await {
        Ok(now) => Some(now),
        Err(_) => changes.next().await,
    };
    while let Some(now) = scheme {
        if tx.send(Command::Theme(theme(now))).is_err() {
            break;
        }
        scheme = changes.next().await;
    }
    Ok(())
}

fn theme(scheme: ColorScheme) -> Theme {
    overlay::theme_from_portal(Some(match scheme {
        ColorScheme::NoPreference => 0,
        ColorScheme::PreferDark => 1,
        ColorScheme::PreferLight => 2,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_prefer_dark_is_dark_once_the_portal_answers() {
        assert_eq!(theme(ColorScheme::PreferDark), Theme::Dark);
        assert_eq!(theme(ColorScheme::PreferLight), Theme::Light);
        assert_eq!(theme(ColorScheme::NoPreference), Theme::Light);
        assert_eq!(before_the_portal_answers(), Theme::Dark);
    }
}

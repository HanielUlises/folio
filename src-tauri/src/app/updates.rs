//! Updates on screen: the check at startup, "Folio X is available" (unless
//! updates install by themselves), "ready, restart" once installed, and the
//! Updates part of Settings. The work itself is in `crate::update`.

use super::*;
use crate::update::{Release, State, Updater};

/// What the updater has shown or done this session.
#[derive(Default)]
pub(super) struct UpdateUi {
    /// The startup check has been started.
    pub checked: bool,
    /// The user asked for this (Check now, Update now): report failures.
    pub asked: bool,
    /// "Available" or "ready" was answered with Later.
    pub dismissed: Option<String>,
    /// An automatic install was started for this version.
    pub auto_started: Option<String>,
    /// A failure already reported.
    pub reported: bool,
}

impl Folio {
    /// Each frame: start the startup check, install by itself when asked
    /// to, and show the dialogs.
    pub(super) fn ui_updates(&mut self, ctx: &egui::Context) {
        // Screenshot runs stay offline, unless FOLIO_CHECK_UPDATES asks.
        let screenshot = std::env::var_os("FOLIO_SCREENSHOT").is_some() && std::env::var_os("FOLIO_CHECK_UPDATES").is_none();
        if !self.upd.checked && !screenshot && !self.data.no_update_check && ctx.input(|i| i.time) > 3.0 {
            self.upd.checked = true;
            self.updater.check(ctx);
        }
        let state = self.updater.state();
        match &state {
            State::Available(r) if self.data.auto_update && Updater::can_install(r) && self.upd.auto_started.as_deref() != Some(&r.version) => {
                self.upd.auto_started = Some(r.version.clone());
                self.updater.install(ctx, r.clone());
            }
            State::Failed(e) if self.upd.asked && !self.upd.reported => {
                self.upd.reported = true;
                self.notify(ctx, ToastKind::Error, tr("Couldn't update Folio"), Some(e.clone()));
            }
            _ => {}
        }
        // Settings shows the same, so no dialog over it.
        if self.settings_open || self.upd.dismissed.as_deref() == Some(version_of(&state)) {
            return;
        }
        match state {
            State::Available(r) if !self.data.auto_update || !Updater::can_install(&r) => self.update_available_dialog(ctx, r),
            State::Installed(r) => self.update_ready_dialog(ctx, r),
            _ => {}
        }
    }

    fn update_available_dialog(&mut self, ctx: &egui::Context, r: Release) {
        let pal = self.pal;
        let mut later = backdrop(ctx, "update-backdrop");
        later |= ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let mut go = false;
        let installs = Updater::can_install(&r);
        dialog(ctx, &pal, "update-available", |ui| {
            let detail = trf!("You have {v}.", v = env!("CARGO_PKG_VERSION"));
            dialog_header(ui, &pal, Icon::Export, pal.accent, &trf!("Folio {v} is available", v = r.version), Some(&detail));
            let primary = if installs { tr("Update now") } else { tr("Download") };
            let (ok, cancel) = dialog_buttons_labeled(ui, &pal, primary, tr("Later"));
            go |= ok;
            later |= cancel;
        });
        if go {
            self.update_now(ctx, r);
        } else if later {
            self.upd.dismissed = Some(r.version);
        }
    }

    fn update_ready_dialog(&mut self, ctx: &egui::Context, r: Release) {
        let pal = self.pal;
        let mut later = backdrop(ctx, "update-backdrop");
        later |= ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let mut restart = false;
        dialog(ctx, &pal, "update-ready", |ui| {
            dialog_header(ui, &pal, Icon::Success, Color32::from_rgb(0x4c, 0xb7, 0x82), &trf!("Folio {v} is installed", v = r.version), Some(tr("Restart Folio to use it. Otherwise it starts next time.")));
            let (ok, cancel) = dialog_buttons_labeled(ui, &pal, tr("Restart now"), tr("Later"));
            restart |= ok;
            later |= cancel;
        });
        if restart {
            self.restart_for_update(ctx);
        } else if later {
            self.upd.dismissed = Some(r.version);
        }
    }

    /// An update dialog is showing (for Back on a phone).
    pub(super) fn update_dialog_open(&self) -> bool {
        let s = self.updater.state();
        !self.settings_open
            && self.upd.dismissed.as_deref() != Some(version_of(&s))
            && match &s {
                State::Available(r) => !self.data.auto_update || !Updater::can_install(r),
                State::Installed(_) => true,
                _ => false,
            }
    }

    /// Install `r` here if Folio can, else open its download.
    pub(super) fn update_now(&mut self, ctx: &egui::Context, r: Release) {
        if Updater::can_install(&r) {
            self.upd.asked = true;
            self.upd.reported = false;
            self.updater.install(ctx, r);
            self.toast(ctx, tr("Downloading the update…"));
        } else {
            let url = r.asset.as_ref().map_or(r.page.clone(), |(_, u)| u.clone());
            platform::open_url(&url);
            self.upd.dismissed = Some(r.version);
        }
    }

    pub(super) fn restart_for_update(&mut self, ctx: &egui::Context) {
        self.remember_position();
        self.save();
        if crate::update::restart() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else {
            self.notify(ctx, ToastKind::Error, tr("Couldn't restart Folio"), Some(tr("Close it and open it again.").to_string()));
        }
    }

    /// The Updates part of Settings.
    pub(super) fn ui_update_settings(&mut self, ui: &mut egui::Ui, mobile: bool) {
        let pal = self.pal;
        let ctx = ui.ctx().clone();
        let state = self.updater.state();
        let (line, color) = match &state {
            State::Idle => (trf!("Folio {v}", v = env!("CARGO_PKG_VERSION")), pal.txt),
            State::Checking => (tr("Checking for updates…").to_string(), pal.txt_dim),
            State::UpToDate => (trf!("Folio {v} is up to date", v = env!("CARGO_PKG_VERSION")), pal.txt),
            State::Available(r) => (trf!("Folio {v} is available", v = r.version), pal.accent),
            State::Installing(r) => (trf!("Installing Folio {v}…", v = r.version), pal.txt_dim),
            State::Installed(r) => (trf!("Folio {v} is installed. Restart to use it.", v = r.version), pal.accent),
            State::Failed(e) => (e.clone(), DANGER),
        };
        ui.add(egui::Label::new(egui::RichText::new(line).color(color).size(14.0)).wrap());
        let bh = if mobile { 46.0 } else { 34.0 };
        let (mut check, mut install, mut restart) = (false, false, false);
        ui.horizontal_wrapped(|ui| {
            match &state {
                State::Available(r) => {
                    let label = if Updater::can_install(r) { tr("Update now") } else { tr("Download") };
                    install = settings::button(ui, &pal, Icon::Export, label, bh).clicked();
                }
                State::Installed(_) => restart = settings::button(ui, &pal, Icon::Success, tr("Restart now"), bh).clicked(),
                State::Checking | State::Installing(_) => {}
                _ => check = settings::button(ui, &pal, Icon::Recent, tr("Check now"), bh).clicked(),
            }
        });
        let flip_check = settings::toggle(ui, &pal, tr("Check for updates"), Some(tr("When Folio starts")), !self.data.no_update_check);
        let auto_help = if cfg!(any(target_os = "linux", target_os = "windows")) {
            tr("Download and install new versions without asking")
        } else {
            tr("On this system updates are installed by hand")
        };
        let flip_auto = settings::toggle(ui, &pal, tr("Install updates automatically"), Some(auto_help), self.data.auto_update);
        if check {
            self.upd.asked = true;
            self.upd.reported = false;
            self.updater.check(&ctx);
        }
        if install {
            if let State::Available(r) = state.clone() {
                self.update_now(&ctx, r);
            }
        }
        if restart {
            self.restart_for_update(&ctx);
        }
        if flip_check {
            self.data.no_update_check = !self.data.no_update_check;
            self.save();
        }
        if flip_auto {
            self.data.auto_update = !self.data.auto_update;
            self.save();
            // Turned on with an update waiting: install it now.
            if self.data.auto_update {
                if let State::Available(r) = state {
                    if Updater::can_install(&r) {
                        self.update_now(&ctx, r);
                    }
                }
            }
        }
    }
}

/// The version a state is about ("" when none).
fn version_of(s: &State) -> &str {
    match s {
        State::Available(r) | State::Installing(r) | State::Installed(r) => &r.version,
        _ => "",
    }
}

/// `dialog_buttons` with its own label for the dismiss button.
fn dialog_buttons_labeled(ui: &mut egui::Ui, pal: &Pal, primary: &str, other: &str) -> (bool, bool) {
    ui.add_space(16.0);
    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
    let (mut ok, mut no) = (enter, false);
    if platform::is_mobile() {
        let w = ((ui.available_width() - 10.0) / 2.0).floor();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let b = egui::Button::new(egui::RichText::new(other).color(pal.txt).size(16.0)).fill(pal.card).corner_radius(CornerRadius::same(12));
            no |= ui.add_sized(Vec2::new(w, 48.0), b).clicked();
            let b = egui::Button::new(egui::RichText::new(primary).color(Color32::BLACK).size(16.0).strong()).fill(pal.accent).corner_radius(CornerRadius::same(12));
            ok |= ui.add_sized(Vec2::new(w, 48.0), b).clicked();
        });
        return (ok, no);
    }
    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 32.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let b = egui::Button::new(egui::RichText::new(primary).color(Color32::BLACK).strong()).fill(pal.accent).min_size(Vec2::new(96.0, 30.0)).corner_radius(CornerRadius::same(7));
        ok |= ui.add(b).clicked();
        let b = egui::Button::new(egui::RichText::new(other).color(pal.txt)).min_size(Vec2::new(84.0, 30.0)).corner_radius(CornerRadius::same(7));
        no |= ui.add(b).clicked();
    });
    (ok, no)
}

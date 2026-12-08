//! "Open project from board": reads the project copy kept in the board's flash.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::thread;

use eframe::egui;

use crate::app::{EditorApp, LogLevel};

/// What the reader thread reports.
enum Report {
    Done(Result<Outcome, String>),
}

struct Outcome {
    path: PathBuf,
}

pub struct PullWindow {
    port: String,
    password: String,
    rx: Option<Receiver<Report>>,
    status: String,
}

impl PullWindow {
    /// Not opened in 2.0: the Rust master keeps no copy of the project (the window spoke the
    /// protocol of the removed debug firmware). Kept for a master-side copy later.
    #[allow(dead_code)]
    pub fn new(port: String) -> Self {
        Self {
            port,
            password: String::new(),
            rx: None,
            status: String::new(),
        }
    }

    /// Reads the board in a thread and saves the project to `path`.
    fn start(&mut self, path: PathBuf, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let (port, password) = (self.port.trim().to_owned(), self.password.clone());
        let ctx = ctx.clone();
        thread::spawn(move || {
            let send = |r: Report| {
                let _ = tx.send(r);
                ctx.request_repaint();
            };
            send(Report::Done(read(&port, &password, path)));
        });
        self.status = crate::i18n::tr("Чтение проекта с платы...").to_owned();
        self.rx = Some(rx);
    }
}

/// Reads the copy through the same path as `crablogic pull` (text protocol of the master).
fn read(port: &str, password: &str, path: PathBuf) -> Result<Outcome, String> {
    crab_ai::pull_project(&path, Some(port.to_owned()), password)?;
    Ok(Outcome { path })
}

pub fn show(app: &mut EditorApp, ctx: &egui::Context) {
    let Some(mut win) = app.pull.take() else {
        return;
    };
    let mut keep = true;
    let mut opened = None;
    if let Some(rx) = &win.rx {
        while let Ok(report) = rx.try_recv() {
            match report {
                Report::Done(Ok(outcome)) => {
                    app.info(LogLevel::Ok, crate::i18n::tr("Проект прочитан с платы"));
                    opened = Some(outcome.path);
                    keep = false;
                }
                Report::Done(Err(e)) => {
                    win.status = e;
                    win.rx = None;
                    break;
                }
            }
        }
    }
    let busy = win.rx.is_some();
    let mut open = true;
    egui::Window::new(crate::i18n::tr("Открыть проект с платы"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.label(crate::i18n::tr(
                "Нужна плата с мастером CrabLogic, в который залита схема (копия проекта хранится на плате).",
            ));
            ui.horizontal(|ui| {
                ui.label(crate::i18n::tr("Порт:"));
                egui::ComboBox::from_id_salt("pull_port")
                    .selected_text(win.port.clone())
                    .show_ui(ui, |ui| {
                        for p in &app.ports {
                            ui.selectable_value(&mut win.port, p.address.clone(), &p.address);
                        }
                    });
                ui.add_enabled(
                    !busy,
                    egui::TextEdit::singleline(&mut win.port).desired_width(80.0),
                );
            });
            ui.horizontal(|ui| {
                ui.label(crate::i18n::tr("Пароль проекта:"));
                ui.add_enabled(
                    !busy,
                    egui::TextEdit::singleline(&mut win.password).password(true),
                );
            });
            if !win.status.is_empty() {
                ui.label(&win.status);
            }
            let ready = !busy && !win.port.trim().is_empty();
            if ui
                .add_enabled(ready, egui::Button::new(crate::i18n::tr("Прочитать...")))
                .on_hover_text(crate::i18n::tr("Спросит, куда сохранить проект"))
                .clicked()
            {
                let picked = rfd::FileDialog::new()
                    .set_title(crate::i18n::tr("Сохранить проект с платы"))
                    .add_filter(
                        crate::i18n::tr("Проект CrabLogic"),
                        &[crab_core::project::PROJECT_EXT],
                    )
                    .set_file_name(format!("С платы.{}", crab_core::project::PROJECT_EXT))
                    .save_file();
                if let Some(mut path) = picked {
                    if !crab_core::project::is_project_file(&path) {
                        path.set_extension(crab_core::project::PROJECT_EXT);
                    }
                    win.start(path, ctx);
                }
            }
        });
    if !open && !busy {
        keep = false;
    }
    if keep {
        app.pull = Some(win);
    }
    if let Some(path) = opened {
        app.request_open(path);
    }
}

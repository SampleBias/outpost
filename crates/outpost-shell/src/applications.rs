//! Native package controls inside the existing Applications panel.
use gtk::{Align, Box as GtkBox, Button, Label, Orientation, glib, prelude::*};
use outpost_platform::flatpak::{Event, read_line};
use std::{
    cell::{Cell, RefCell},
    io::{BufReader, Write},
    process::{Command, Stdio},
    rc::Rc,
    sync::mpsc,
    time::Duration,
};

struct Worker(std::process::Child);
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
impl std::ops::Deref for Worker {
    type Target = std::process::Child;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl std::ops::DerefMut for Worker {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

struct State {
    rows: GtkBox,
    status: Label,
    progress: gtk::ProgressBar,
    consent: GtkBox,
    controls: GtkBox,
    source_actions: GtkBox,
    update_all: Button,
    search: gtk::SearchEntry,
    scope: gtk::DropDown,
    view: RefCell<String>,
    generation: Cell<u64>,
    control: RefCell<Option<mpsc::Sender<String>>>,
    workspace: usize,
}
impl State {
    fn stop(&self) {
        if let Some(sender) = self.control.borrow_mut().take() {
            let _ = sender.send("cancel\n".into());
        }
    }
    fn scope(&self) -> String {
        if self.scope.selected() == 0 {
            "user"
        } else {
            "system"
        }
        .into()
    }
    fn load(self: &Rc<Self>) {
        let view = self.view.borrow().clone();
        self.source_actions.set_visible(view == "sources");
        self.update_all.set_visible(view == "updates");
        let mut args = vec![view.clone(), self.scope()];
        if view == "discover" {
            args.push(self.search.text().to_string());
        }
        self.start(args, false);
    }
    fn start(self: &Rc<Self>, args: Vec<String>, transaction: bool) {
        self.stop();
        self.generation.set(self.generation.get() + 1);
        let generation = self.generation.get();
        crate::remove_box_children(&self.rows);
        crate::remove_box_children(&self.consent);
        self.status.set_text("Loading…");
        self.progress.set_fraction(0.0);
        self.progress.set_visible(true);
        self.controls.set_sensitive(!transaction);
        self.source_actions.set_sensitive(!transaction);
        self.update_all.set_sensitive(!transaction);
        self.search.set_sensitive(!transaction);
        self.scope.set_sensitive(!transaction);
        let (control_tx, control_rx) = mpsc::channel::<String>();
        *self.control.borrow_mut() = Some(control_tx);
        let (events_tx, events_rx) = mpsc::sync_channel::<Event>(128);
        std::thread::spawn(move || {
            let result = (|| -> std::io::Result<()> {
                let mut child = Worker(
                    Command::new("outpost-flatpak")
                        .args(args)
                        .stdin(Stdio::piped())
                        .stdout(Stdio::piped())
                        .stderr(Stdio::null())
                        .spawn()?,
                );
                let mut input = child
                    .stdin
                    .take()
                    .ok_or_else(|| std::io::Error::other("Worker input unavailable"))?;
                std::thread::spawn(move || {
                    while let Ok(line) = control_rx.recv() {
                        if input.write_all(line.as_bytes()).is_err() {
                            break;
                        }
                    }
                });
                let mut reader = BufReader::new(
                    child
                        .stdout
                        .take()
                        .ok_or_else(|| std::io::Error::other("Worker output unavailable"))?,
                );
                let mut terminal = false;
                while let Some(line) = read_line(&mut reader)? {
                    let event = Event::decode(&line)
                        .ok_or_else(|| std::io::Error::other("Invalid package worker response"))?;
                    terminal |= matches!(event, Event::Done | Event::Error(_));
                    if events_tx.send(event).is_err() {
                        let _ = child.kill();
                        break;
                    }
                }
                let status = child.wait()?;
                if !terminal {
                    return Err(std::io::Error::other(format!(
                        "Package worker stopped ({status}); refresh to check installed state."
                    )));
                }
                Ok(())
            })();
            if let Err(e) = result {
                let _ = events_tx.send(Event::Error(e.to_string()));
            }
        });
        let weak = Rc::downgrade(self);
        let mut count = 0;
        let mut failed = false;
        glib::timeout_add_local(Duration::from_millis(50), move || {
            let Some(state) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if state.generation.get() != generation {
                return glib::ControlFlow::Break;
            }
            for _ in 0..128 {
                match events_rx.try_recv() {
                    Ok(Event::App {
                        scope,
                        reference,
                        origin,
                        name,
                        summary,
                        installed,
                    }) => {
                        let query = state.search.text().to_lowercase();
                        if format!("{name} {reference} {summary}")
                            .to_lowercase()
                            .contains(&query)
                        {
                            count += 1;
                            state.app_row(scope, reference, origin, name, summary, installed);
                        }
                    }
                    Ok(Event::Source { scope, name, url }) => {
                        count += 1;
                        state
                            .rows
                            .append(&Label::new(Some(&format!("{name} · {scope}\n{url}"))));
                    }
                    Ok(Event::Progress { percent, message }) => {
                        state.progress.set_fraction(f64::from(percent) / 100.0);
                        state.status.set_text(&message);
                    }
                    Ok(Event::Consent(message)) => state.ask(&message),
                    Ok(Event::Error(message)) => {
                        failed = true;
                        state.status.set_text(&message);
                    }
                    Ok(Event::Done) => {
                        if failed {
                            state.finish();
                            return glib::ControlFlow::Break;
                        }
                        state.status.set_text(if transaction {
                            "Completed. Refreshing installed state…"
                        } else if count == 0 {
                            "No applications found. Try Discover or enable a source."
                        } else {
                            ""
                        });
                        state.finish();
                        if transaction {
                            state.load();
                        }
                        return glib::ControlFlow::Break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        state.finish();
                        if !failed {
                            state
                                .status
                                .set_text("Worker disconnected. Refresh to check installed state.");
                        }
                        return glib::ControlFlow::Break;
                    }
                }
            }
            glib::ControlFlow::Continue
        });
    }
    fn finish(&self) {
        self.control.borrow_mut().take();
        self.progress.set_visible(false);
        self.controls.set_sensitive(true);
        self.source_actions.set_sensitive(true);
        self.update_all.set_sensitive(true);
        self.search.set_sensitive(true);
        self.scope.set_sensitive(true);
        crate::remove_box_children(&self.consent);
    }
    fn ask(self: &Rc<Self>, message: &str) {
        crate::remove_box_children(&self.consent);
        let text = Label::new(Some(message));
        text.set_wrap(true);
        text.set_xalign(0.0);
        text.set_selectable(true);
        let scroll = gtk::ScrolledWindow::builder()
            .min_content_height(120)
            .max_content_height(220)
            .propagate_natural_height(true)
            .child(&text)
            .build();
        self.consent.append(&scroll);
        let actions = GtkBox::new(Orientation::Horizontal, 12);
        for (title, reply) in [("Cancel", "reject\n"), ("Confirm", "accept\n")] {
            let b = Button::with_label(title);
            let state = Rc::clone(self);
            b.connect_clicked(move |_| {
                if let Some(tx) = state.control.borrow().as_ref() {
                    let _ = tx.send(reply.into());
                }
                crate::remove_box_children(&state.consent);
            });
            actions.append(&b);
        }
        self.consent.append(&actions);
    }
    fn app_row(
        self: &Rc<Self>,
        scope: String,
        reference: String,
        origin: String,
        name: String,
        summary: String,
        installed: bool,
    ) {
        let row = GtkBox::new(Orientation::Horizontal, 12);
        row.add_css_class("outpost-settings-section");
        let text = GtkBox::new(Orientation::Vertical, 4);
        text.set_hexpand(true);
        let title = Label::new(Some(&name));
        title.set_xalign(0.0);
        title.add_css_class("heading");
        text.append(&title);
        let subtitle = Label::new(Some(&format!(
            "{summary}\n{origin} · {}",
            if scope == "user" {
                "Your account"
            } else {
                "System-wide"
            }
        )));
        subtitle.set_xalign(0.0);
        subtitle.set_wrap(true);
        text.append(&subtitle);
        row.append(&text);
        let action = if !installed {
            "Install"
        } else if *self.view.borrow() == "updates" {
            "Update"
        } else {
            "Open"
        };
        let button = Button::with_label(action);
        button.set_valign(Align::Center);
        let state = Rc::clone(self);
        let s = scope.clone();
        let r = reference.clone();
        button.connect_clicked(move |b| {
            if action == "Open" {
                match crate::send_command(&format!(
                    "v1 launch-flatpak {} {s} {r}\n",
                    state.workspace
                )) {
                    Ok(()) => crate::ui::dismiss_containing_panel(b),
                    Err(e) => state.status.set_text(&e),
                }
            } else {
                let mut args = vec![action.to_lowercase(), s.clone()];
                if action == "Install" {
                    args.push(origin.clone());
                }
                args.push(r.clone());
                state.start(args, true);
            }
        });
        row.append(&button);
        if installed && *self.view.borrow() != "updates" {
            let remove = Button::with_label("Remove");
            remove.set_tooltip_text(Some("Remove application; keep its data"));
            remove.set_valign(Align::Center);
            let state = Rc::clone(self);
            remove.connect_clicked(move |_| {
                state.start(
                    vec!["remove".into(), scope.clone(), reference.clone()],
                    true,
                )
            });
            row.append(&remove);
        }
        self.rows.append(&row);
    }
}
pub fn panel(workspace: usize) -> (GtkBox, Rc<dyn Fn()>) {
    let root = GtkBox::new(Orientation::Vertical, 12);
    let controls = GtkBox::new(Orientation::Horizontal, 8);
    let search = gtk::SearchEntry::builder()
        .placeholder_text("Search Flatpak applications")
        .hexpand(true)
        .build();
    let search_label = Label::new(Some("_Search"));
    search_label.set_use_underline(true);
    search_label.set_mnemonic_widget(Some(&search));
    let scope = gtk::DropDown::from_strings(&["Your account", "System-wide"]);
    let header = GtkBox::new(Orientation::Horizontal, 8);
    header.append(&search_label);
    header.append(&search);
    header.append(&scope);
    root.append(&header);
    root.append(&controls);
    let rows = GtkBox::new(Orientation::Vertical, 8);
    let scroll = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .min_content_height(240)
        .child(&rows)
        .build();
    root.append(&scroll);
    let consent = GtkBox::new(Orientation::Vertical, 8);
    root.append(&consent);
    let progress = gtk::ProgressBar::new();
    progress.set_visible(false);
    root.append(&progress);
    let status = Label::new(None);
    status.set_wrap(true);
    status.set_xalign(0.0);
    root.append(&status);
    let footer = GtkBox::new(Orientation::Horizontal, 8);
    let refresh = Button::with_label("Refresh");
    let cancel = Button::with_label("Cancel operation");
    footer.append(&refresh);
    footer.append(&cancel);
    root.append(&footer);
    let source_actions = GtkBox::new(Orientation::Horizontal, 8);
    root.insert_child_after(&source_actions, Some(&controls));
    let update_all = Button::with_label("Update all");
    controls.append(&update_all);
    let state = Rc::new(State {
        source_actions,
        update_all,
        rows,
        status,
        progress,
        consent,
        controls,
        search,
        scope,
        view: RefCell::new("installed".into()),
        generation: Cell::new(0),
        control: RefCell::new(None),
        workspace,
    });
    for (label, view) in [
        ("Installed", "installed"),
        ("Discover", "discover"),
        ("Updates", "updates"),
        ("Sources", "sources"),
    ] {
        let b = Button::with_label(label);
        let s = state.clone();
        b.connect_clicked(move |_| {
            *s.view.borrow_mut() = view.into();
            s.load();
        });
        state.controls.append(&b);
    }
    let update_all = state.update_all.clone();
    let s = state.clone();
    update_all.connect_clicked(move |_| s.start(vec!["update-all".into(), s.scope()], true));

    let add = Button::with_label("Add source…");
    let s = state.clone();
    add.connect_clicked(move |button| {
        let parent = button.root().and_downcast::<gtk::Window>();
        let chooser = gtk::FileChooserNative::new(
            Some("Add Flatpak repository"),
            parent.as_ref(),
            gtk::FileChooserAction::Open,
            Some("Add"),
            Some("Cancel"),
        );
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("Flatpak repository"));
        filter.add_pattern("*.flatpakrepo");
        chooser.add_filter(&filter);
        let state = s.clone();
        chooser.connect_response(move |dialog, response| {
            if response == gtk::ResponseType::Accept
                && let Some(path) = dialog.file().and_then(|f| f.path())
                && let (Some(name), Some(path_text)) =
                    (path.file_stem().and_then(|n| n.to_str()), path.to_str())
            {
                state.start(
                    vec![
                        "add-source".into(),
                        state.scope(),
                        name.into(),
                        path_text.into(),
                    ],
                    true,
                );
            }
            dialog.destroy();
        });
        chooser.show();
    });
    state.source_actions.append(&add);
    let enable = Button::with_label("Enable Flathub");
    let s = state.clone();
    enable.connect_clicked(move |_| s.start(vec!["enable-flathub".into(), "user".into()], true));
    state.source_actions.append(&enable);
    let s = state.clone();
    refresh.connect_clicked(move |_| {
        if *s.view.borrow() == "discover" {
            s.start(vec!["refresh".into(), s.scope()], true);
        } else {
            s.load();
        }
    });
    let s = state.clone();
    cancel.connect_clicked(move |_| s.stop());
    let s = state.clone();
    state.scope.connect_selected_notify(move |_| s.load());
    let s = state.clone();
    state.search.connect_search_changed(move |_| {
        if *s.view.borrow() != "sources" {
            s.load();
        }
    });
    let s = state.clone();
    root.connect_unmap(move |_| s.stop());
    (root, Rc::new(move || state.load()))
}

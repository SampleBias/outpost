//! Native Applications storefront. Inventory and transactions have independent lifetimes.
use gtk::{Align, Box as Box_, Button, Label, Orientation, glib, prelude::*};
use outpost_platform::flatpak::{Event, matches_query, read_line};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    io::{BufReader, Read, Write},
    process::{Command, Stdio},
    rc::Rc,
    sync::mpsc,
    time::Duration,
};

#[derive(Clone, Debug)]
struct App {
    scope: String,
    reference: String,
    origin: String,
    name: String,
    summary: String,
    installed: bool,
    categories: String,
    icon: String,
    description: String,
    screenshots: String,
}
impl App {
    fn from_event(e: Event) -> Option<Self> {
        if let Event::App {
            scope,
            reference,
            origin,
            name,
            summary,
            installed,
            categories,
            icon,
            description,
            screenshots,
        } = e
        {
            Some(Self {
                scope,
                reference,
                origin,
                name,
                summary,
                installed,
                categories,
                icon,
                description,
                screenshots,
            })
        } else {
            None
        }
    }
    fn category(&self) -> &'static str {
        category(&self.categories)
    }
    fn matches(&self, q: &str) -> bool {
        matches_query(
            &format!("{} {} {}", self.name, self.reference, self.summary),
            q,
        )
    }
}
fn category(tags: &str) -> &'static str {
    let tags: Vec<_> = tags.split(';').collect();
    if tags.contains(&"Game") {
        "Games"
    } else if tags.contains(&"Development") {
        "Development"
    } else if tags.contains(&"Graphics") {
        "Graphics"
    } else if tags.contains(&"AudioVideo") || tags.contains(&"Audio") || tags.contains(&"Video") {
        "Audio & video"
    } else if tags.contains(&"Office") {
        "Work"
    } else if tags.contains(&"Network") {
        "Internet"
    } else if tags.contains(&"Education") || tags.contains(&"Science") {
        "Learning"
    } else {
        "Utilities"
    }
}
fn column(gap: i32) -> Box_ {
    Box_::new(Orientation::Vertical, gap)
}
fn row(gap: i32) -> Box_ {
    Box_::new(Orientation::Horizontal, gap)
}
fn label(s: &str, class: &str) -> Label {
    let l = Label::new(Some(s));
    l.set_xalign(0.);
    l.set_wrap(true);
    l.add_css_class(class);
    l
}
fn action(s: &str) -> Button {
    let b = Button::with_label(s);
    b.set_valign(Align::Center);
    b.add_css_class("outpost-software-action");
    b
}
fn image(app: &App, size: i32) -> gtk::Image {
    let i = if !app.icon.is_empty() && std::path::Path::new(&app.icon).is_file() {
        gtk::Image::from_file(&app.icon)
    } else {
        gtk::Image::from_icon_name(
            app.reference
                .split('/')
                .nth(1)
                .unwrap_or("application-x-executable"),
        )
    };
    if i.icon_name().is_some_and(|n| {
        !gtk::IconTheme::for_display(&gtk::gdk::Display::default().unwrap()).has_icon(&n)
    }) {
        i.set_icon_name(Some("application-x-executable-symbolic"));
    }
    i.set_pixel_size(size);
    i
}

struct Worker(std::process::Child);
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn worker(args: Vec<String>) -> (mpsc::Sender<String>, mpsc::Receiver<Event>) {
    let (tx, rx) = mpsc::channel::<String>();
    let (et, er) = mpsc::sync_channel(128);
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
                .0
                .stdin
                .take()
                .ok_or_else(|| std::io::Error::other("Worker input unavailable"))?;
            std::thread::spawn(move || {
                while let Ok(line) = rx.recv() {
                    if input.write_all(line.as_bytes()).is_err() {
                        break;
                    }
                }
            });
            let mut reader = BufReader::new(
                child
                    .0
                    .stdout
                    .take()
                    .ok_or_else(|| std::io::Error::other("Worker output unavailable"))?,
            );
            let mut done = false;
            while let Some(line) = read_line(&mut reader)? {
                let e = Event::decode(&line)
                    .ok_or_else(|| std::io::Error::other("Invalid worker response"))?;
                done |= matches!(e, Event::Done);
                if et.send(e).is_err() {
                    return Ok(());
                }
            }
            let status = child.0.wait()?;
            if !done {
                return Err(std::io::Error::other(format!(
                    "Software operation stopped ({status}). Retry to check its state."
                )));
            }
            Ok(())
        })();
        if let Err(e) = result {
            let _ = et.send(Event::Error(e.to_string()));
        }
    });
    (tx, er)
}

#[derive(Clone)]
pub struct Manager(Rc<State>);
struct State {
    root: Box_,
    launcher: Box_,
    content: Box_,
    scroll: gtk::ScrolledWindow,
    browse_all: Cell<bool>,
    stack: gtk::Stack,
    search: gtk::SearchEntry,
    status: Label,
    progress: gtk::ProgressBar,
    activity: Box_,
    cancel: Button,
    consent: Box_,
    scope: gtk::DropDown,
    view: RefCell<String>,
    category: RefCell<String>,
    limit: Cell<usize>,
    cache: RefCell<HashMap<String, Vec<App>>>,
    generation: Cell<u64>,
    load_control: RefCell<Option<mpsc::Sender<String>>>,
    transaction_control: RefCell<Option<mpsc::Sender<String>>>,
    busy: Cell<bool>,
    transaction_name: RefCell<String>,
    refresh: RefCell<Option<Rc<dyn Fn()>>>,
    reset_launcher: RefCell<Option<Rc<dyn Fn()>>>,
    workspace: usize,
}
impl Manager {
    pub fn new(workspace: usize, search: &gtk::SearchEntry) -> Self {
        let root = column(12);
        root.add_css_class("outpost-storefront");
        root.set_vexpand(true);
        let nav = row(8);
        root.append(&nav);
        let launcher = column(12);
        let content = column(16);
        content.add_css_class("outpost-store-content");
        let scroll = gtk::ScrolledWindow::builder()
            .vexpand(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&content)
            .build();
        let stack = gtk::Stack::new();
        stack.set_vexpand(true);
        stack.set_hhomogeneous(false);
        stack.set_vhomogeneous(false);
        stack.add_named(&launcher, Some("launcher"));
        stack.add_named(&scroll, Some("store"));
        root.append(&stack);
        let consent = column(8);
        consent.set_visible(false);
        root.append(&consent);
        let activity = column(6);
        activity.add_css_class("outpost-store-activity");
        let status = label("", "outpost-card-detail");
        activity.append(&status);
        let progress = gtk::ProgressBar::new();
        activity.append(&progress);
        let cancel = action("Cancel operation");
        cancel.set_halign(Align::End);
        activity.append(&cancel);
        activity.set_visible(false);
        root.append(&activity);
        let scope = gtk::DropDown::from_strings(&["Your account", "System-wide"]);
        let s = Rc::new(State {
            root,
            launcher,
            content,
            scroll,
            browse_all: Cell::new(false),
            stack,
            search: search.clone(),
            status,
            progress,
            activity,
            cancel,
            consent,
            scope,
            view: RefCell::new("launcher".into()),
            category: RefCell::new("All categories".into()),
            limit: Cell::new(48),
            cache: RefCell::new(HashMap::new()),
            generation: Cell::new(0),
            load_control: RefCell::new(None),
            transaction_control: RefCell::new(None),
            busy: Cell::new(false),
            transaction_name: RefCell::new(String::new()),
            refresh: RefCell::new(None),
            reset_launcher: RefCell::new(None),
            workspace,
        });
        for (name, id) in [
            ("Your apps", "launcher"),
            ("Discover", "discover"),
            ("Updates", "updates"),
        ] {
            let b = action(name);
            b.add_css_class("outpost-tab");
            if id == "launcher" {
                b.add_css_class("active");
            }
            let st = s.clone();
            b.connect_clicked(move |_| st.show(id));
            let st = s.clone();
            let bb = b.clone();
            s.stack.connect_visible_child_notify(move |_| {
                if st.view.borrow().as_str() == id {
                    bb.add_css_class("active")
                } else {
                    bb.remove_css_class("active")
                }
            });
            nav.append(&b);
        }
        let spacer = row(0);
        spacer.set_hexpand(true);
        nav.append(&spacer);
        let settings = action("Software settings");
        let st = s.clone();
        settings.connect_clicked(move |_| st.show("sources"));
        nav.append(&settings);
        let st = s.clone();
        s.search.connect_search_changed(move |_| {
            if st.view.borrow().as_str() != "launcher" {
                st.limit.set(48);
                st.render();
            }
        });
        let st = s.clone();
        s.scope.connect_selected_notify(move |_| st.load());
        let st = s.clone();
        s.cancel.connect_clicked(move |_| {
            if let Some(tx) = st.transaction_control.borrow().as_ref() {
                let _ = tx.send("cancel\n".into());
                st.status.set_text("Cancelling…");
            }
        });
        Self(s)
    }
    pub fn root(&self) -> &Box_ {
        &self.0.root
    }
    pub fn launcher(&self) -> &Box_ {
        &self.0.launcher
    }
    pub fn set_refresh(&self, f: Rc<dyn Fn()>, reset: Rc<dyn Fn()>) {
        *self.0.refresh.borrow_mut() = Some(f);
        *self.0.reset_launcher.borrow_mut() = Some(reset);
    }
    pub fn is_launcher(&self) -> bool {
        self.0.view.borrow().as_str() == "launcher"
    }
    pub fn refresh_launcher(&self) {
        if let Some(f) = self.0.refresh.borrow().as_ref() {
            f();
        }
    }
    pub fn reset(&self) {
        self.0.search.set_text("");
        if let Some(f) = self.0.reset_launcher.borrow().as_ref() {
            f();
        }
        self.0.show("launcher");
    }
    pub fn discover(&self) {
        self.0.show("discover");
    }
    pub fn uninstall(&self, scope: &str, reference: &str, name: &str) {
        self.0.transact(
            vec!["remove".into(), scope.into(), reference.into()],
            &format!("Uninstall {name}"),
        );
    }
}
impl State {
    fn scope(&self) -> String {
        if self.scope.selected() == 0 {
            "user"
        } else {
            "system"
        }
        .into()
    }
    fn key(&self) -> String {
        format!("{}:{}", self.view.borrow(), self.scope())
    }
    fn invalidate_load(&self) {
        self.generation.set(self.generation.get() + 1);
        if let Some(tx) = self.load_control.borrow_mut().take() {
            let _ = tx.send("cancel\n".into());
        }
    }
    fn show(self: &Rc<Self>, view: &str) {
        self.invalidate_load();
        *self.view.borrow_mut() = view.into();
        self.search.set_text("");
        self.limit.set(48);
        self.browse_all.set(false);
        *self.category.borrow_mut() = "All categories".into();
        self.search.set_placeholder_text(Some(match view {
            "launcher" => "Search installed apps",
            "updates" => "Search available updates",
            "sources" => "Software settings",
            _ => "Search all available apps",
        }));
        self.search.set_sensitive(view != "sources");
        // Force a notification even when switching between pages inside the store surface.
        self.stack.set_visible_child_name("launcher");
        if view != "launcher" {
            self.stack.set_visible_child_name("store");
            self.load();
        } else if let Some(f) = self.refresh.borrow().as_ref() {
            f();
        }
    }
    fn load(self: &Rc<Self>) {
        if self.view.borrow().as_str() == "launcher" {
            return;
        }
        self.invalidate_load();
        if self.view.borrow().as_str() != "sources" && self.cache.borrow().contains_key(&self.key())
        {
            self.render();
            return;
        }
        let generation = self.generation.get();
        let key = self.key();
        let view = self.view.borrow().clone();
        crate::remove_box_children(&self.content);
        self.content
            .append(&label("Loading applications…", "outpost-section-title"));
        let mut args = vec![view.clone(), self.scope()];
        if view == "discover" {
            args.push(String::new());
        }
        let (tx, rx) = worker(args);
        *self.load_control.borrow_mut() = Some(tx);
        let weak = Rc::downgrade(self);
        let mut apps = Vec::new();
        let mut sources = Vec::new();
        let mut failed = false;
        glib::timeout_add_local(Duration::from_millis(40), move || {
            let Some(s) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if s.generation.get() != generation {
                return glib::ControlFlow::Break;
            }
            for _ in 0..256 {
                match rx.try_recv() {
                    Ok(e @ Event::App { .. }) => apps.push(App::from_event(e).unwrap()),
                    Ok(Event::Source { scope, name, url }) => sources.push((scope, name, url)),
                    Ok(Event::Progress { message, .. }) => {
                        if let Some(l) = s.content.first_child().and_downcast::<Label>() {
                            l.set_text(&message);
                        }
                    }
                    Ok(Event::Done) => {
                        s.load_control.borrow_mut().take();
                        if !failed {
                            if view == "sources" {
                                s.render_sources(&sources);
                            } else {
                                apps.sort_by_cached_key(|a| a.name.to_lowercase());
                                s.cache
                                    .borrow_mut()
                                    .insert(key.clone(), std::mem::take(&mut apps));
                                s.render();
                            }
                        }
                        return glib::ControlFlow::Break;
                    }
                    Ok(Event::Error(e)) => {
                        failed = true;
                        s.load_error(&e);
                    }
                    Ok(Event::Consent(_)) => {}
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        if !failed {
                            s.load_error("Catalog connection ended. Please retry.");
                        }
                        return glib::ControlFlow::Break;
                    }
                }
            }
            glib::ControlFlow::Continue
        });
    }
    fn load_error(self: &Rc<Self>, message: &str) {
        crate::remove_box_children(&self.content);
        self.content.append(&label(message, "outpost-card-detail"));
        let b = action("Retry");
        let s = self.clone();
        b.connect_clicked(move |_| s.load());
        self.content.append(&b);
    }
    fn render(self: &Rc<Self>) {
        let view = self.view.borrow().clone();
        if view == "launcher" || view == "sources" {
            return;
        }
        let cache = self.cache.borrow();
        let Some(all) = cache.get(&self.key()) else {
            return;
        };
        let query = self.search.text();
        let selected = self.category.borrow().clone();
        let filtered: Vec<App> = all
            .iter()
            .filter(|a| {
                a.matches(&query)
                    && (!query.is_empty()
                        || selected == "All categories"
                        || a.category() == selected)
            })
            .cloned()
            .collect();
        drop(cache);
        crate::remove_box_children(&self.content);
        if view == "discover" {
            let heading = row(12);
            let t = label(
                if selected == "All categories" {
                    "Find your next favorite"
                } else {
                    &selected
                },
                "outpost-section-title",
            );
            t.set_hexpand(true);
            heading.append(&t);
            let browse = action("Browse all apps");
            let s = self.clone();
            browse.connect_clicked(move |_| {
                *s.category.borrow_mut() = "All categories".into();
                s.limit.set(48);
                s.browse_all.set(true);
                s.render();
            });
            heading.append(&browse);
            self.content.append(&heading);
            if query.is_empty() && selected == "All categories" && !self.browse_all.get() {
                let art = row(12);
                art.set_homogeneous(true);
                for (title, cat, path) in [
                    ("Play something new", "Games", "orbital-frontier"),
                    ("Make something great", "Graphics", "aurora-fold"),
                    ("Get into your flow", "Work", "moss-circuit"),
                ] {
                    let b = Button::new();
                    b.add_css_class("outpost-store-feature");
                    let overlay = gtk::Overlay::new();
                    overlay.set_overflow(gtk::Overflow::Hidden);
                    let picture = crate::background_preview::picture(std::path::PathBuf::from(
                        format!("/usr/share/outpost/backgrounds/{path}.png"),
                    ));
                    picture.set_can_shrink(true);
                    picture.set_keep_aspect_ratio(false);
                    picture.set_size_request(200, 135);
                    overlay.set_child(Some(&picture));
                    let caption = column(4);
                    caption.add_css_class("outpost-store-feature-caption");
                    caption.set_valign(Align::End);
                    caption.append(&label(title, "outpost-section-title"));
                    caption.append(&label(cat, "outpost-card-detail"));
                    overlay.add_overlay(&caption);
                    b.set_child(Some(&overlay));
                    let s = self.clone();
                    b.connect_clicked(move |_| {
                        *s.category.borrow_mut() = cat.into();
                        s.render();
                    });
                    art.append(&b);
                }
                self.content.append(&art);
            }
            let categories = row(4);
            for cat in [
                "All categories",
                "Games",
                "Work",
                "Graphics",
                "Development",
                "Audio & video",
                "Internet",
                "Learning",
                "Utilities",
            ] {
                let b = action(cat);
                b.add_css_class("outpost-tab");
                if cat == selected {
                    b.add_css_class("active");
                }
                let s = self.clone();
                b.connect_clicked(move |_| {
                    *s.category.borrow_mut() = cat.into();
                    s.limit.set(48);
                    s.render();
                });
                categories.append(&b);
            }
            let sc = gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Automatic)
                .vscrollbar_policy(gtk::PolicyType::Never)
                .child(&categories)
                .build();
            self.content.append(&sc);
        } else {
            let heading = row(10);
            let l = label(
                &format!("{} updates available", filtered.len()),
                "outpost-section-title",
            );
            l.set_hexpand(true);
            heading.append(&l);
            let b = action("Update all");
            b.set_sensitive(!self.busy.get() && !filtered.is_empty());
            let s = self.clone();
            b.connect_clicked(move |_| {
                s.transact(vec!["update-all".into(), s.scope()], "Update applications")
            });
            heading.append(&b);
            self.content.append(&heading);
            self.content.append(&label(
                "Running apps stay open. Reopen them after updating to use the new version.",
                "outpost-card-detail",
            ));
        }
        self.add_results(
            &filtered,
            view == "discover"
                && query.is_empty()
                && selected == "All categories"
                && !self.browse_all.get(),
        );
    }
    fn add_results(self: &Rc<Self>, apps: &[App], collections: bool) {
        self.content.append(&label(
            &format!("{} applications · Alphabetical", apps.len()),
            "outpost-card-detail",
        ));
        if apps.is_empty() {
            self.content.append(&label("No matching applications. Try a shorter search or check Software settings for enabled sources.","outpost-card-detail"));
            return;
        }
        if collections {
            for cat in [
                "Games",
                "Work",
                "Graphics",
                "Development",
                "Audio & video",
                "Internet",
                "Learning",
                "Utilities",
            ] {
                let group: Vec<_> = apps.iter().filter(|a| a.category() == cat).collect();
                if group.is_empty() {
                    continue;
                }
                let h = row(8);
                let title = label(cat, "outpost-section-title");
                title.set_hexpand(true);
                h.append(&title);
                let see = action(&format!("See all {} →", group.len()));
                let s = self.clone();
                see.connect_clicked(move |_| {
                    *s.category.borrow_mut() = cat.into();
                    s.limit.set(48);
                    s.render();
                });
                h.append(&see);
                self.content.append(&h);
                let strip = row(12);
                for app in group.into_iter().take(8) {
                    let card = self.card(app);
                    card.set_width_request(260);
                    strip.append(&card);
                }
                let sc = gtk::ScrolledWindow::builder()
                    .hscrollbar_policy(gtk::PolicyType::Automatic)
                    .vscrollbar_policy(gtk::PolicyType::Never)
                    .child(&strip)
                    .build();
                for (icon, name, direction) in [
                    ("go-previous-symbolic", "Previous applications", -1.0),
                    ("go-next-symbolic", "More applications", 1.0),
                ] {
                    let arrow = Button::from_icon_name(icon);
                    arrow.set_tooltip_text(Some(name));
                    arrow.add_css_class("outpost-software-action");
                    let adjustment = sc.hadjustment();
                    arrow.connect_clicked(move |_| {
                        adjustment.set_value(
                            adjustment.value() + direction * adjustment.page_size() * 0.8,
                        )
                    });
                    h.append(&arrow);
                }
                self.content.append(&sc);
            }
        } else {
            let flow = gtk::FlowBox::new();
            flow.set_selection_mode(gtk::SelectionMode::None);
            flow.set_homogeneous(true);
            flow.set_min_children_per_line(1);
            flow.set_max_children_per_line(3);
            flow.set_column_spacing(12);
            flow.set_row_spacing(12);
            for a in apps.iter().take(self.limit.get()) {
                flow.insert(&self.card(a), -1);
            }
            self.content.append(&flow);
            if apps.len() > self.limit.get() {
                let b = action("Show more applications");
                let s = self.clone();
                b.connect_clicked(move |_| {
                    s.limit.set(s.limit.get() + 48);
                    crate::remove_box_children(&s.content);
                    s.render();
                });
                self.content.append(&b);
            }
        }
    }
    fn card(self: &Rc<Self>, app: &App) -> Box_ {
        let c = column(10);
        c.add_css_class("outpost-store-card");
        let b = Button::new();
        b.add_css_class("flat");
        let head = row(12);
        head.append(&image(app, 48));
        let text = column(4);
        text.set_hexpand(true);
        let name = label(&app.name, "outpost-card-title");
        name.set_ellipsize(gtk::pango::EllipsizeMode::End);
        name.set_max_width_chars(22);
        name.set_lines(1);
        text.append(&name);
        let desc = label(&app.summary, "outpost-card-detail");
        desc.set_max_width_chars(26);
        desc.set_ellipsize(gtk::pango::EllipsizeMode::End);
        desc.set_lines(2);
        text.append(&desc);
        head.append(&text);
        b.set_child(Some(&head));
        let s = self.clone();
        let a = app.clone();
        b.connect_clicked(move |_| s.details(&a));
        c.append(&b);
        let foot = row(8);
        let source = label(
            &format!(
                "{}{}",
                app.origin,
                if app.installed { " · Installed" } else { "" }
            ),
            "outpost-card-detail",
        );
        source.set_hexpand(true);
        foot.append(&source);
        foot.append(&self.app_action(app));
        c.append(&foot);
        c
    }
    fn app_action(self: &Rc<Self>, app: &App) -> Button {
        let verb = if app.installed {
            if self.view.borrow().as_str() == "updates" {
                "Update"
            } else {
                "Open"
            }
        } else {
            "Install"
        };
        let b = action(verb);
        b.add_css_class("suggested-action");
        b.set_sensitive(!self.busy.get() || verb == "Open");
        let a = app.clone();
        let s = self.clone();
        b.connect_clicked(move |button| {
            if verb == "Open" {
                match crate::send_command(&format!(
                    "v1 launch-flatpak {} {} {}\n",
                    s.workspace, a.scope, a.reference
                )) {
                    Ok(()) => crate::ui::dismiss_containing_panel(button),
                    Err(e) => s.load_error(&e),
                }
            } else {
                let mut args = vec![verb.to_lowercase(), a.scope.clone()];
                if verb == "Install" {
                    args.push(a.origin.clone());
                }
                args.push(a.reference.clone());
                s.transact(args, &format!("{verb} {}", a.name));
            }
        });
        b
    }
    fn details(self: &Rc<Self>, app: &App) {
        crate::remove_box_children(&self.content);
        let back = action("‹ Back to results");
        back.set_halign(Align::Start);
        let position = self.scroll.vadjustment().value();
        let s = self.clone();
        back.connect_clicked(move |_| {
            s.render();
            let scroll = s.scroll.clone();
            glib::idle_add_local_once(move || scroll.vadjustment().set_value(position));
        });
        self.scroll.vadjustment().set_value(0.);
        self.content.append(&back);
        let head = row(20);
        head.append(&image(app, 72));
        let text = column(6);
        text.set_hexpand(true);
        text.append(&label(&app.name, "outpost-panel-title"));
        text.append(&label(&app.summary, "outpost-card-detail"));
        text.append(&label(
            &format!(
                "{} · {}",
                app.origin,
                if app.scope == "user" {
                    "Your account"
                } else {
                    "System-wide"
                }
            ),
            "outpost-card-detail",
        ));
        head.append(&text);
        head.append(&self.app_action(app));
        self.content.append(&head);
        let screenshots: Vec<String> = app
            .screenshots
            .lines()
            .filter(|u| u.starts_with("https://"))
            .map(str::to_owned)
            .collect();
        if !screenshots.is_empty() {
            self.content.append(&screenshot_gallery(screenshots));
        }
        self.content.append(&label(
            if app.description.is_empty() {
                &app.summary
            } else {
                &app.description
            },
            "outpost-card-detail",
        ));
        self.content
            .append(&label("Installation and access", "outpost-section-title"));
        self.content.append(&label("Before installation, review the actual download and requested permissions. Apps open inside the selected Workspace. Isolated Workspaces retain their own app data.","outpost-card-detail"));
        if app.installed {
            let b = action("Uninstall…");
            let s = self.clone();
            let a = app.clone();
            b.connect_clicked(move |_| {
                s.transact(
                    vec!["remove".into(), a.scope.clone(), a.reference.clone()],
                    &format!("Uninstall {}", a.name),
                )
            });
            self.content.append(&b);
            self.content.append(&label("Uninstalling removes this installation across Workspaces that use it. Saved app data is kept.","outpost-card-detail"));
        }
    }
    fn transact(self: &Rc<Self>, args: Vec<String>, name: &str) {
        if self.busy.replace(true) {
            return;
        }
        *self.transaction_name.borrow_mut() = name.into();
        self.activity.set_visible(true);
        self.progress.set_visible(true);
        self.progress.set_fraction(0.);
        self.status.set_text(&format!("{name} · Preparing…"));
        self.cancel.set_visible(true);
        crate::remove_box_children(&self.consent);
        self.consent.set_visible(false);
        let (tx, rx) = worker(args);
        *self.transaction_control.borrow_mut() = Some(tx);
        let weak = Rc::downgrade(self);
        let mut failed = false;
        glib::timeout_add_local(Duration::from_millis(50), move || {
            let Some(s) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            for _ in 0..128 {
                match rx.try_recv() {
                    Ok(Event::Progress { percent, message }) => {
                        s.progress.set_fraction(f64::from(percent) / 100.);
                        s.status
                            .set_text(&format!("{} · {message}", s.transaction_name.borrow()));
                    }
                    Ok(Event::Consent(m)) => s.ask(&m),
                    Ok(Event::Error(e)) => {
                        failed = true;
                        s.status.set_text(&e);
                    }
                    Ok(Event::Done) => {
                        s.finish(failed);
                        return glib::ControlFlow::Break;
                    }
                    Ok(_) => {}
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        if !failed {
                            s.status.set_text(
                                "Operation interrupted. Refresh to check installed state.",
                            );
                        }
                        s.finish(true);
                        return glib::ControlFlow::Break;
                    }
                }
            }
            glib::ControlFlow::Continue
        });
    }
    fn finish(self: &Rc<Self>, failed: bool) {
        self.busy.set(false);
        self.transaction_control.borrow_mut().take();
        self.progress.set_visible(false);
        self.cancel.set_visible(false);
        self.consent.set_visible(false);
        crate::remove_box_children(&self.consent);
        self.generation.set(self.generation.get() + 1);
        if let Some(tx) = self.load_control.borrow_mut().take() {
            let _ = tx.send("cancel\n".into());
        }
        self.cache.borrow_mut().clear();
        if !failed {
            self.status
                .set_text(&format!("{} · Completed", self.transaction_name.borrow()));
        }
        if let Some(f) = self.refresh.borrow().as_ref() {
            f();
        }
        if self.view.borrow().as_str() != "launcher" {
            self.load();
        }
    }
    fn ask(self: &Rc<Self>, message: &str) {
        crate::remove_box_children(&self.consent);
        self.consent.set_visible(true);
        self.consent.add_css_class("outpost-store-consent");
        self.consent.append(&label(
            &self.transaction_name.borrow(),
            "outpost-section-title",
        ));
        let l = label(message, "outpost-card-detail");
        l.set_selectable(true);
        let scroll = gtk::ScrolledWindow::builder()
            .min_content_height(100)
            .max_content_height(200)
            .propagate_natural_height(true)
            .child(&l)
            .build();
        self.consent.append(&scroll);
        let buttons = row(10);
        for (name, reply) in [("Cancel", "reject\n"), ("Confirm", "accept\n")] {
            let b = action(name);
            let s = self.clone();
            b.connect_clicked(move |_| {
                if let Some(tx) = s.transaction_control.borrow().as_ref() {
                    let _ = tx.send(reply.into());
                }
                s.consent.set_visible(false);
            });
            buttons.append(&b);
        }
        self.consent.append(&buttons);
    }
    fn render_sources(self: &Rc<Self>, sources: &[(String, String, String)]) {
        crate::remove_box_children(&self.content);
        self.content
            .append(&label("Software settings", "outpost-section-title"));
        self.content
            .append(&label("Installation scope", "outpost-card-title"));
        if let Some(parent) = self.scope.parent().and_downcast::<Box_>() {
            parent.remove(&self.scope);
        }
        self.content.append(&self.scope);
        self.content.append(&label("System-wide changes use the operating system's authorization. Uninstalling keeps app data.","outpost-card-detail"));
        for (_, name, url) in sources {
            self.content.append(&label(name, "outpost-card-title"));
            self.content.append(&label(url, "outpost-card-detail"));
        }
        let actions = row(8);
        for (title, cmd) in [
            ("Refresh catalog", "refresh"),
            ("Enable Flathub", "enable-flathub"),
        ] {
            let b = action(title);
            let s = self.clone();
            b.connect_clicked(move |_| s.transact(vec![cmd.into(), s.scope()], title));
            actions.append(&b);
        }
        let add = action("Add source…");
        let s = self.clone();
        add.connect_clicked(move |b| {
            let parent = b.root().and_downcast::<gtk::Window>();
            let chooser = gtk::FileChooserNative::new(
                Some("Add software source"),
                parent.as_ref(),
                gtk::FileChooserAction::Open,
                Some("Add"),
                Some("Cancel"),
            );
            let filter = gtk::FileFilter::new();
            filter.add_pattern("*.flatpakrepo");
            chooser.add_filter(&filter);
            let st = s.clone();
            chooser.connect_response(move |c, response| {
                if response == gtk::ResponseType::Accept
                    && let Some(path) = c.file().and_then(|f| f.path())
                    && let (Some(name), Some(path)) =
                        (path.file_stem().and_then(|s| s.to_str()), path.to_str())
                {
                    st.transact(
                        vec!["add-source".into(), st.scope(), name.into(), path.into()],
                        "Add software source",
                    );
                }
                c.destroy();
            });
            chooser.show();
        });
        actions.append(&add);
        self.content.append(&actions);
    }
}

/// Fetch publisher screenshots only on an explicit detail-page visit. No shell interpolation.
fn screenshot_gallery(urls: Vec<String>) -> Box_ {
    let root = column(8);
    let picture = gtk::Picture::new();
    picture.set_can_shrink(true);
    picture.set_size_request(-1, 250);
    let caption = label("Loading publisher screenshot…", "outpost-card-detail");
    root.append(&picture);
    root.append(&caption);
    let index = Rc::new(Cell::new(0usize));
    let generation = Rc::new(Cell::new(0u64));
    let loading = Rc::new(Cell::new(false));
    let urls = Rc::new(urls);
    let load: Rc<dyn Fn()> = Rc::new({
        let picture = picture.clone();
        let caption = caption.clone();
        let index = index.clone();
        let urls = urls.clone();
        let generation = generation.clone();
        let loading = loading.clone();
        move || {
            if loading.replace(true) {
                return;
            }
            generation.set(generation.get() + 1);
            let g = generation.get();
            let url = urls[index.get()].clone();
            caption.set_text(&format!(
                "Screenshot {} of {} · Loading…",
                index.get() + 1,
                urls.len()
            ));
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let result = (|| -> std::io::Result<Vec<u8>> {
                    let mut child = Worker(
                        Command::new("curl")
                            .args([
                                "--fail",
                                "--silent",
                                "--show-error",
                                "--location",
                                "--max-redirs",
                                "3",
                                "--connect-timeout",
                                "5",
                                "--max-time",
                                "15",
                                "--max-filesize",
                                "8388608",
                                "--proto",
                                "=https",
                                "--proto-redir",
                                "=https",
                                "--",
                                &url,
                            ])
                            .stdout(Stdio::piped())
                            .stderr(Stdio::null())
                            .spawn()?,
                    );
                    let mut bytes = Vec::new();
                    child
                        .0
                        .stdout
                        .take()
                        .unwrap()
                        .take(8 * 1024 * 1024 + 1)
                        .read_to_end(&mut bytes)?;
                    if bytes.len() > 8 * 1024 * 1024 {
                        return Err(std::io::Error::other("Screenshot too large"));
                    }
                    if !child.0.wait()?.success() {
                        return Err(std::io::Error::other("Screenshot unavailable"));
                    }
                    Ok(bytes)
                })();
                let _ = tx.send(result);
            });
            let pic = picture.downgrade();
            let cap = caption.downgrade();
            let generation = generation.clone();
            let loading = loading.clone();
            let n = index.get() + 1;
            let total = urls.len();
            glib::timeout_add_local(Duration::from_millis(80), move || {
                if generation.get() != g {
                    return glib::ControlFlow::Break;
                }
                let (Some(p), Some(c)) = (pic.upgrade(), cap.upgrade()) else {
                    return glib::ControlFlow::Break;
                };
                match rx.try_recv() {
                    Ok(Ok(bytes)) => {
                        loading.set(false);
                        let stream = gtk::gio::MemoryInputStream::from_bytes(
                            &glib::Bytes::from_owned(bytes),
                        );
                        match gdk_pixbuf::Pixbuf::from_stream_at_scale(
                            &stream,
                            1000,
                            600,
                            true,
                            None::<&gtk::gio::Cancellable>,
                        ) {
                            Ok(pix) => {
                                p.set_paintable(Some(&gtk::gdk::Texture::for_pixbuf(&pix)));
                                c.set_text(&format!(
                                    "Screenshot {n} of {total} · Select image to enlarge"
                                ));
                            }
                            Err(_) => c.set_text("Screenshot format unavailable"),
                        };
                        glib::ControlFlow::Break
                    }
                    Ok(Err(_)) | Err(mpsc::TryRecvError::Disconnected) => {
                        loading.set(false);
                        c.set_text(
                            "Screenshot unavailable. Use the arrows to retry or view another.",
                        );
                        glib::ControlFlow::Break
                    }
                    Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                }
            });
        }
    });
    let controls = row(8);
    for (name, forward) in [("‹ Previous", false), ("Next ›", true)] {
        let b = action(name);
        let index = index.clone();
        let urls = urls.clone();
        let load = load.clone();
        let loading = loading.clone();
        b.connect_clicked(move |_| {
            if loading.get() {
                return;
            }
            index.set(if forward {
                (index.get() + 1) % urls.len()
            } else {
                (index.get() + urls.len() - 1) % urls.len()
            });
            load();
        });
        controls.append(&b);
    }
    root.append(&controls);
    let click = gtk::GestureClick::new();
    let pic = picture.clone();
    click.connect_released(move |_, _, _, _| {
        if let Some(paint) = pic.paintable() {
            let w = gtk::Window::builder()
                .title("Application screenshot")
                .default_width(1000)
                .default_height(700)
                .build();
            if let Some(parent) = pic.root().and_downcast::<gtk::Window>() {
                w.set_transient_for(Some(&parent));
            }
            w.set_child(Some(&gtk::Picture::for_paintable(&paint)));
            w.present();
        }
    });
    picture.add_controller(click);
    load();
    root
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires isolated native GTK display"]
    fn native_storefront_navigation_and_full_catalog_search() {
        gtk::init().unwrap();
        let search = gtk::SearchEntry::new();
        let manager = Manager::new(901, &search);
        let s = &manager.0;
        let apps: Vec<App> = (0..150)
            .map(|i| App {
                scope: "user".into(),
                reference: format!("app/org.example.App{i}/aarch64/stable"),
                origin: "Test catalog".into(),
                name: format!("Application {i:03}"),
                summary: "Fixture for native layout verification".into(),
                installed: false,
                categories: if i % 2 == 0 { "Game" } else { "Graphics" }.into(),
                icon: String::new(),
                description: "Description from catalog metadata".into(),
                screenshots: String::new(),
            })
            .collect();
        s.cache.borrow_mut().insert("discover:user".into(), apps);
        let panel = crate::ui::large_panel("Applications", "");
        panel.add_css_class("outpost-panel-surface");
        panel.append(&search);
        panel.append(manager.root());
        let provider = gtk::CssProvider::new();
        provider.load_from_data(
            &(outpost_tokens::gtk_theme_stylesheet()
                + &outpost_tokens::shell_stylesheet_for(outpost_tokens::Appearance::Dark)),
        );
        gtk::style_context_add_provider_for_display(
            &gtk::gdk::Display::default().unwrap(),
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        let window = gtk::Window::builder()
            .default_width(1120)
            .default_height(780)
            .child(&panel)
            .build();
        window.present();
        let before = s.generation.get();
        manager.discover();
        assert!(
            s.generation.get() > before,
            "cached navigation must invalidate older asynchronous replies"
        );
        settle();
        capture(&window, "discover");
        *s.category.borrow_mut() = "Games".into();
        search.set_text("App149");
        settle();
        let widgets = descendants(s.content.upcast_ref());
        assert!(widgets.iter().any(|w| {
            w.clone()
                .downcast::<Label>()
                .is_ok_and(|l| l.text() == "Application 149")
        }));
        assert!(!widgets.iter().any(|w| {
            w.clone()
                .downcast::<Label>()
                .is_ok_and(|l| l.text() == "Application 000")
        }));
        search.set_text("");
        let browse = descendants(s.content.upcast_ref())
            .into_iter()
            .find_map(|w| {
                w.downcast::<Button>()
                    .ok()
                    .filter(|b| b.label().as_deref() == Some("Browse all apps"))
            })
            .unwrap();
        browse.emit_clicked();
        settle();
        assert!(descendants(s.content.upcast_ref()).iter().any(|w| {
            w.clone()
                .downcast::<Button>()
                .is_ok_and(|b| b.label().as_deref() == Some("Show more applications"))
        }));
        let app = s.cache.borrow()["discover:user"][0].clone();
        s.details(&app);
        settle();
        assert!(descendants(s.content.upcast_ref()).iter().any(|w| {
            w.clone()
                .downcast::<Label>()
                .is_ok_and(|l| l.text() == "Description from catalog metadata")
        }));
        capture(&window, "details");
        manager.reset();
        assert!(manager.is_launcher());
        assert!(search.text().is_empty());
        window.close();
    }
    fn descendants(w: &gtk::Widget) -> Vec<gtk::Widget> {
        let mut all = vec![w.clone()];
        let mut child = w.first_child();
        while let Some(c) = child {
            all.extend(descendants(&c));
            child = c.next_sibling();
        }
        all
    }
    fn settle() {
        let end = std::time::Instant::now() + Duration::from_millis(400);
        while std::time::Instant::now() < end {
            while glib::MainContext::default().iteration(false) {}
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fn capture(window: &gtk::Window, name: &str) {
        if let Some(dir) = std::env::var_os("OUTPOST_UI_REVIEW_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            let snapshot = gtk::Snapshot::new();
            gtk::WidgetPaintable::new(Some(window)).snapshot(
                &snapshot,
                f64::from(window.width()),
                f64::from(window.height()),
            );
            window
                .renderer()
                .unwrap()
                .render_texture(snapshot.to_node().unwrap(), None)
                .save_to_png(std::path::PathBuf::from(dir).join(format!("native-{name}.png")))
                .unwrap();
        }
    }
    #[test]
    fn categories_use_metadata_not_names() {
        assert_eq!(category("Utility;Game;"), "Games");
        assert_eq!(category("Office;"), "Work");
        assert_eq!(category(""), "Utilities");
    }
}

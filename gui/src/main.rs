//! Unprivileged native frontend. All mutations go through the installed CLI.
mod appearance;
mod feedback;
mod plain;
mod selftest;
mod shots;
mod staged;
use adw::prelude::*;
use gtk::{gio, glib};
use serde_json::{json, Value};
use std::{
    cell::{Cell, RefCell},
    path::Path,
    rc::Rc,
    sync::mpsc,
    time::Duration,
};
use thinkpad_dashboard::firmware_update::{self, BiosPlan};

const APP_ID: &str = "io.github.thinkhub.ThinkHub";
// Native distro packages use /usr/bin; local developer installs use /usr/local/bin.
// This is fixed at build time, never selected by an untrusted runtime PATH.
const CLI: &str = match option_env!("THINKHUB_CLI_PATH") {
    Some(path) => path,
    None => "/usr/local/bin/thinkpad-dashboard",
};
const NAV_ICONS: [&str; 8] = [
    "computer-symbolic",
    "battery-full-symbolic",
    "power-profile-balanced-symbolic",
    "video-display-symbolic",
    "software-update-available-symbolic",
    "preferences-system-symbolic",
    "preferences-desktop-appearance-symbolic",
    "mail-send-symbolic",
];
const PAGES: [&str; 8] = [
    "Overview",
    "Batteries",
    "Power & thermals",
    "Display & input",
    "Firmware",
    "Preferences & diagnostics",
    "Customize",
    "Feedback",
];
type Binding = (gtk::Label, Box<dyn Fn(&Value) -> String>);
/// Work to run after a page or dialog decision, given the app state.
type Continuation = Rc<dyn Fn(&Rc<Ui>)>;

enum Event {
    Status(Result<Value, String>),
    Plan(Value, Result<Value, String>),
    Finished(String, Result<String, String>),
    BiosPlan(Result<BiosPlan, String>),
    BiosFinished(Result<String, String>),
    BatteryStep(Result<String, String>),
    BiosRead(Result<Value, String>),
    ReportReady(Result<String, String>),
}

struct Ui {
    css: gtk::CssProvider,
    appearance: RefCell<appearance::Appearance>,
    appearance_error: RefCell<Option<String>>,
    feedback: Rc<RefCell<feedback::Draft>>,
    window: adw::ApplicationWindow,
    content: gtk::Box,
    status: gtk::Label,
    data: RefCell<Value>,
    bindings: RefCell<Vec<Binding>>,
    page: Cell<usize>,
    loaded: Cell<bool>,
    healthy: Cell<bool>,
    scanning: Cell<bool>,
    busy: Cell<bool>,
    bios_installing: Cell<bool>,
    inhibit_cookie: Cell<u32>,
    bios_spinner: gtk::Spinner,
    tx: mpsc::Sender<Event>,
    nav: Vec<gtk::Button>,
    content_page: adw::NavigationPage,
    // Battery edits waiting for Apply, the commands still to run, and what to do after they succeed.
    pending: RefCell<staged::Pending>,
    battery_queue: RefCell<std::collections::VecDeque<Vec<String>>>,
    battery_after: RefCell<Option<Box<dyn Fn()>>>,
    apply_bar: gtk::ActionBar,
    apply_btn: gtk::Button,
    apply_hint: gtk::Label,
    // Set while the widgets are changed by code, so that does not count as a user edit.
    syncing: Cell<bool>,
    rerender_on_status: Cell<bool>,
    low_notified: Cell<bool>,
    full_notified: Cell<bool>,
    last_percent: Cell<Option<f64>>,
    // BIOS values read with administrator approval; None until the user asks.
    bios_values: RefCell<Option<Value>>,
}

fn main() -> glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(build);
    app.run()
}

/// Stylesheet for the saved appearance, using the desktop accent when so configured.
fn appearance_css(value: &appearance::Appearance) -> String {
    match value.accent_source {
        appearance::AccentSource::Custom => value.css(),
        appearance::AccentSource::System => {
            let c = adw::StyleManager::default().accent_color_rgba();
            let hex = format!(
                "#{:02x}{:02x}{:02x}",
                (c.red() * 255.).round() as u8,
                (c.green() * 255.).round() as u8,
                (c.blue() * 255.).round() as u8
            );
            value.css_with_system_accent(&hex)
        }
    }
}

fn configure_theme(theme: appearance::Theme) {
    let dark = theme == appearance::Theme::Dark;
    // Adwaita's style manager owns light/dark; ThinkHub's saved choice maps onto it.
    adw::StyleManager::default().set_color_scheme(if dark {
        adw::ColorScheme::ForceDark
    } else {
        adw::ColorScheme::ForceLight
    });
    // Also set GTK's own scheme so prefers-color-scheme rules follow the same choice.
    if let Some(settings) = gtk::Settings::default() {
        if let Some(property) = settings.find_property("gtk-interface-color-scheme") {
            if let Some(value) = glib::EnumClass::with_type(property.value_type())
                .and_then(|c| c.to_value_by_nick(if dark { "dark" } else { "light" }))
            {
                settings.set_property_from_value("gtk-interface-color-scheme", &value);
            }
        } else {
            settings.set_gtk_application_prefer_dark_theme(dark);
        }
    }
}

fn build(app: &adw::Application) {
    if let Some(window) = app.active_window() {
        window.present();
        return;
    }
    let loaded_appearance = appearance::path().and_then(|p| appearance::load(&p));
    let appearance_error = loaded_appearance.as_ref().err().cloned();
    let appearance = loaded_appearance.unwrap_or_default();
    configure_theme(appearance.theme);
    let css = gtk::CssProvider::new();
    css.load_from_data(&appearance_css(&appearance));
    gtk::style_context_add_provider_for_display(
        &gtk::gdk::Display::default().unwrap(),
        &css,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("ThinkHub")
        .default_width(1120)
        .default_height(780)
        .build();
    window.set_icon_name(Some(APP_ID));
    // GNOME Settings layout: a split view whose sidebar and content each own a header bar.
    let refresh = gtk::Button::from_icon_name("view-refresh-symbolic");
    refresh.set_tooltip_text(Some("Refresh live data (F5)"));
    let search_toggle = gtk::ToggleButton::new();
    search_toggle.set_icon_name("system-search-symbolic");
    search_toggle.set_tooltip_text(Some("Search (Ctrl+F)"));
    let app_menu = gio::Menu::new();
    let feedback_section = gio::Menu::new();
    feedback_section.append(Some("Send Feedback…"), Some("win.feedback"));
    feedback_section.append(Some("Report an Issue"), Some("win.report-issue"));
    app_menu.append_section(None, &feedback_section);
    let help_section = gio::Menu::new();
    help_section.append(Some("Keyboard Shortcuts"), Some("win.show-help-overlay"));
    help_section.append(Some("About ThinkHub"), Some("win.about"));
    app_menu.append_section(None, &help_section);
    let menu_button = gtk::MenuButton::new();
    menu_button.set_icon_name("open-menu-symbolic");
    menu_button.set_menu_model(Some(&app_menu));
    menu_button.set_tooltip_text(Some("Main menu"));
    let side_header = adw::HeaderBar::new();
    side_header.set_show_end_title_buttons(false);
    side_header.pack_start(&search_toggle);
    side_header.pack_end(&menu_button);
    side_header.set_title_widget(Some(&adw::WindowTitle::new("ThinkHub", "")));
    let search_entry = gtk::SearchEntry::new();
    search_entry.set_placeholder_text(Some("Search ThinkHub"));
    search_entry.set_hexpand(true);
    let search_bar = gtk::SearchBar::new();
    search_bar.set_child(Some(&search_entry));
    search_bar.connect_entry(&search_entry);
    search_toggle
        .bind_property("active", &search_bar, "search-mode-enabled")
        .bidirectional()
        .sync_create()
        .build();
    search_bar.set_key_capture_widget(Some(&window));
    // Typing must not reach the sidebar search while a dialog (About, Shortcuts…) is open.
    let capture_bar = search_bar.clone();
    window.connect_visible_dialog_notify(move |window| {
        if window.visible_dialog().is_some() {
            capture_bar.set_key_capture_widget(None::<&gtk::Widget>);
        } else {
            capture_bar.set_key_capture_widget(Some(window));
        }
    });
    // Like GNOME Settings: opening search puts the cursor straight into the entry.
    let focus_entry = search_entry.clone();
    search_toggle.connect_toggled(move |toggle| {
        if toggle.is_active() {
            focus_entry.grab_focus();
        }
    });
    let sidebar = gtk::Box::new(gtk::Orientation::Vertical, 8);
    sidebar.add_css_class("sidebar");
    let mut nav = vec![];
    for name in PAGES {
        let text = gtk::Label::new(Some(name));
        text.set_xalign(0.0);
        let item = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        item.append(&gtk::Image::from_icon_name(NAV_ICONS[nav.len()]));
        item.append(&text);
        let b = gtk::Button::new();
        b.set_child(Some(&item));
        b.add_css_class("flat");
        b.set_halign(gtk::Align::Fill);
        sidebar.append(&b);
        nav.push(b);
    }
    // Search filters the sidebar by page name and the topics each page covers.
    let search_nav = nav.clone();
    search_entry.connect_search_changed(move |entry| {
        let query = entry.text().to_lowercase();
        for (i, b) in search_nav.iter().enumerate() {
            if i == FEEDBACK_PAGE {
                continue;
            }
            let haystack = format!("{} {}", PAGES[i], PAGE_KEYWORDS[i]).to_lowercase();
            b.set_visible(query.split_whitespace().all(|word| haystack.contains(word)));
        }
    });
    let search_nav = nav.clone();
    search_entry.connect_activate(move |_| {
        if let Some(first) = search_nav.iter().find(|b| b.is_visible()) {
            first.emit_clicked();
        }
    });
    // Feedback lives in the primary menu as a dialog, not in the page list.
    nav[FEEDBACK_PAGE].set_visible(false);
    let spring = gtk::Box::new(gtk::Orientation::Vertical, 0);
    spring.set_vexpand(true);
    sidebar.append(&spring);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 18);
    content.add_css_class("page");
    content.set_hexpand(true);
    let clamp = adw::Clamp::builder()
        .maximum_size(600)
        .tightening_threshold(400)
        .child(&content)
        .build();
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .hexpand(true)
        .overlay_scrolling(true)
        .child(&clamp)
        .build();
    let status = label("Connecting to the local backend…", "status");
    let status_bar = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    status_bar.add_css_class("status");
    let bios_spinner = gtk::Spinner::new();
    bios_spinner.set_visible(false);
    status_bar.append(&bios_spinner);
    status_bar.append(&status);
    let sidebar_scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .overlay_scrolling(true)
        .child(&sidebar)
        .build();
    let side_toolbar = adw::ToolbarView::new();
    side_toolbar.add_css_class("sidebar-edge");
    side_toolbar.add_top_bar(&side_header);
    side_toolbar.add_top_bar(&search_bar);
    side_toolbar.set_content(Some(&sidebar_scroll));
    let content_header = adw::HeaderBar::new();
    content_header.pack_end(&refresh);
    let content_toolbar = adw::ToolbarView::new();
    content_toolbar.add_top_bar(&content_header);
    content_toolbar.set_content(Some(&scroll));
    // Battery edits are applied from here, bottom right, and only on the Batteries page.
    let apply_btn = gtk::Button::with_label("Apply");
    apply_btn.add_css_class("suggested-action");
    apply_btn.set_sensitive(false);
    let apply_hint = gtk::Label::new(None);
    apply_hint.add_css_class("dim-label");
    let apply_bar = gtk::ActionBar::new();
    apply_bar.pack_start(&apply_hint);
    apply_bar.pack_end(&apply_btn);
    apply_bar.set_visible(false);
    content_toolbar.add_bottom_bar(&apply_bar);
    content_toolbar.add_bottom_bar(&status_bar);
    let content_page = adw::NavigationPage::new(&content_toolbar, PAGES[0]);
    let sidebar_page = adw::NavigationPage::new(&side_toolbar, "ThinkHub");
    let split = adw::NavigationSplitView::new();
    split.set_sidebar(Some(&sidebar_page));
    split.set_content(Some(&content_page));
    split.set_min_sidebar_width(230.0);
    split.set_max_sidebar_width(270.0);
    window.set_content(Some(&split));
    // Compact layout like GNOME Settings: below 600sp show the page list or a page, not both.
    let compact = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        600.0,
        adw::LengthUnit::Sp,
    ));
    compact.add_setter(&split, "collapsed", Some(&true.to_value()));
    window.add_breakpoint(compact);
    window.set_width_request(360);
    // The divider belongs between the two panes; collapsed, the sidebar is the whole window.
    let edge = side_toolbar.clone();
    split.connect_collapsed_notify(move |split| {
        if split.is_collapsed() {
            edge.remove_css_class("sidebar-edge");
            split.add_css_class("compact");
        } else {
            edge.add_css_class("sidebar-edge");
            split.remove_css_class("compact");
        }
    });
    // While collapsed the sidebar page is the only header, so it carries the window buttons.
    split
        .bind_property("collapsed", &side_header, "show-end-title-buttons")
        .sync_create()
        .build();
    let (tx, rx) = mpsc::channel();
    let ui = Rc::new(Ui {
        css,
        appearance: RefCell::new(appearance),
        appearance_error: RefCell::new(appearance_error),
        feedback: Rc::new(RefCell::new(feedback::Draft::default())),
        window,
        content,
        status,
        data: RefCell::new(Value::Null),
        bindings: RefCell::new(vec![]),
        page: Cell::new(0),
        loaded: Cell::new(false),
        healthy: Cell::new(false),
        scanning: Cell::new(false),
        busy: Cell::new(false),
        bios_installing: Cell::new(false),
        inhibit_cookie: Cell::new(0),
        bios_spinner,
        tx,
        nav,
        content_page,
        pending: RefCell::new(Default::default()),
        battery_queue: RefCell::new(std::collections::VecDeque::new()),
        battery_after: RefCell::new(None),
        apply_bar: apply_bar.clone(),
        apply_btn: apply_btn.clone(),
        apply_hint: apply_hint.clone(),
        syncing: Cell::new(false),
        rerender_on_status: Cell::new(false),
        low_notified: Cell::new(false),
        full_notified: Cell::new(false),
        last_percent: Cell::new(None),
        bios_values: RefCell::new(None),
    });
    let weak = Rc::downgrade(&ui);
    ui.apply_btn.connect_clicked(move |_| {
        if let Some(ui) = weak.upgrade() {
            ui.apply_battery(None);
        }
    });
    let weak = Rc::downgrade(&ui);
    ui.window.connect_close_request(move |window| {
        if let Some(ui) = weak.upgrade() {
            if ui.bios_installing.get() {
                ui.dialog("BIOS preparation in progress", "Wait for fwupd to finish. Keep AC connected and do not power off or suspend the computer.", None);
                return glib::Propagation::Stop;
            }
            if ui.pending.borrow().is_dirty() {
                let window = window.downgrade();
                ui.ask_unapplied(Rc::new(move |_: &Rc<Ui>| {
                    if let Some(window) = window.upgrade() {
                        window.close();
                    }
                }));
                return glib::Propagation::Stop;
            }
        }
        glib::Propagation::Proceed
    });
    for (i, b) in ui.nav.iter().enumerate() {
        let weak = Rc::downgrade(&ui);
        let split = split.clone();
        let scroll = scroll.clone();
        b.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                let split = split.clone();
                let scroll = scroll.clone();
                let go: Continuation = Rc::new(move |ui: &Rc<Ui>| {
                    ui.page.set(i);
                    ui.render();
                    // A new page starts at the top, as in GNOME Settings.
                    scroll.vadjustment().set_value(0.0);
                    split.set_show_content(true);
                });
                ui.leave_battery_then(i, go);
            }
        });
    }
    // Window actions and their keyboard shortcuts.
    let about = gio::SimpleAction::new("about", None);
    let parent = ui.window.clone();
    about.connect_activate(move |_, _| show_about(&parent));
    let report_issue = gio::SimpleAction::new("report-issue", None);
    report_issue.connect_activate(|_, _| open_link(&format!("{REPO_URL}/issues")));
    ui.window.add_action(&report_issue);
    let feedback_action = gio::SimpleAction::new("feedback", None);
    let weak = Rc::downgrade(&ui);
    feedback_action.connect_activate(move |_, _| {
        if let Some(ui) = weak.upgrade() {
            show_feedback(&ui);
        }
    });
    ui.window.add_action(&feedback_action);
    ui.window.add_action(&about);
    let shortcuts = gio::SimpleAction::new("show-help-overlay", None);
    let parent = ui.window.clone();
    shortcuts.connect_activate(move |_, _| show_shortcuts(&parent));
    ui.window.add_action(&shortcuts);
    let search = gio::SimpleAction::new("search", None);
    let (toggle, entry) = (search_toggle.clone(), search_entry.clone());
    search.connect_activate(move |_, _| {
        toggle.set_active(true);
        entry.grab_focus();
    });
    ui.window.add_action(&search);
    let refresh_action = gio::SimpleAction::new("refresh", None);
    let button = refresh.clone();
    refresh_action.connect_activate(move |_, _| button.emit_clicked());
    ui.window.add_action(&refresh_action);
    for (i, b) in ui.nav.iter().enumerate().take(FEEDBACK_PAGE) {
        let action = gio::SimpleAction::new(&format!("page-{i}"), None);
        let button = b.clone();
        action.connect_activate(move |_, _| button.emit_clicked());
        ui.window.add_action(&action);
        app.set_accels_for_action(&format!("win.page-{i}"), &[&format!("<Alt>{}", i + 1)]);
    }
    app.set_accels_for_action("win.show-help-overlay", &["<Control>question"]);
    app.set_accels_for_action("win.search", &["<Control>f"]);
    app.set_accels_for_action("win.refresh", &["F5", "<Control>r"]);
    app.set_accels_for_action("window.close", &["<Control>w", "<Control>q"]);
    if let Some(directory) = std::env::var_os("THINKHUB_SHOTS") {
        shots::run(
            ui.clone(),
            selftest::Handles {
                app: app.clone(),
                search_toggle: search_toggle.clone(),
                search_entry: search_entry.clone(),
                search_bar: search_bar.clone(),
                split: split.clone(),
            },
            std::path::PathBuf::from(directory),
        );
    }
    if std::env::var_os("THINKHUB_SELFTEST").is_some() {
        selftest::run(
            ui.clone(),
            selftest::Handles {
                app: app.clone(),
                search_toggle: search_toggle.clone(),
                search_entry: search_entry.clone(),
                search_bar: search_bar.clone(),
                split: split.clone(),
            },
        );
    }
    // Follow the desktop accent live while "System accent" is selected.
    let weak = Rc::downgrade(&ui);
    adw::StyleManager::default().connect_accent_color_notify(move |_| {
        if let Some(ui) = weak.upgrade() {
            let value = ui.appearance.borrow();
            if value.accent_source == appearance::AccentSource::System {
                ui.css.load_from_data(&appearance_css(&value));
            }
        }
    });
    let weak = Rc::downgrade(&ui);
    refresh.connect_clicked(move |_| {
        if let Some(ui) = weak.upgrade() {
            ui.refresh();
        }
    });
    ui.render();
    ui.window.present();
    ui.refresh();
    if let Some(directory) = std::env::var_os("THINKHUB_FEEDBACK_TEST_DIR") {
        let ui = ui.clone();
        glib::timeout_add_local_once(Duration::from_millis(600), move || {
            feedback_smoke(ui, std::path::PathBuf::from(directory));
        });
    }
    if std::env::var_os("THINKHUB_CAPTURE_BIOS_REVIEW").is_some() {
        let weak = Rc::downgrade(&ui);
        let mut attempts = 0;
        glib::timeout_add_local(Duration::from_millis(500), move || {
            attempts += 1;
            let Some(ui) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if attempts > 60 {
                return glib::ControlFlow::Break;
            }
            if !ui.loaded.get() {
                return glib::ControlFlow::Continue;
            }
            ui.page.set(4);
            ui.render();
            ui.check_bios();
            glib::ControlFlow::Break
        });
    }
    if let Some(directory) = std::env::var_os("THINKPAD_DASHBOARD_CAPTURE_DIR") {
        // THINKHUB_CAPTURE_WIDTH renders the compact layout instead of a maximised window.
        match std::env::var("THINKHUB_CAPTURE_WIDTH")
            .ok()
            .and_then(|w| w.parse::<i32>().ok())
        {
            Some(width) => ui.window.set_default_size(width, 800),
            None => ui.window.maximize(),
        }
        if std::env::var_os("THINKHUB_CAPTURE_SIDEBAR").is_some() {
            // Read-only: show the page list of the compact layout and render our own window.
            let weak = Rc::downgrade(&ui);
            let split = split.clone();
            let paintable = gtk::WidgetPaintable::new(Some(&ui.window));
            let directory = std::path::PathBuf::from(&directory);
            glib::timeout_add_local_once(Duration::from_secs(25), move || {
                split.set_show_content(false);
                glib::timeout_add_local_once(Duration::from_millis(1500), move || {
                    let Some(ui) = weak.upgrade() else { return };
                    let snapshot = gtk::Snapshot::new();
                    paintable.snapshot(
                        &snapshot,
                        ui.window.width() as f64,
                        ui.window.height() as f64,
                    );
                    if let (Some(node), Some(renderer)) = (snapshot.to_node(), ui.window.renderer())
                    {
                        let _ = std::fs::create_dir_all(&directory);
                        let _ = renderer
                            .render_texture(&node, None)
                            .save_to_png(directory.join("sidebar-compact.png"));
                    }
                });
            });
        }
        let weak = Rc::downgrade(&ui);
        let paintable = gtk::WidgetPaintable::new(Some(&ui.window));
        let directory = std::path::PathBuf::from(directory);
        let mut step = 0usize;
        let mut attempts = 0;
        let test_appearance = std::env::var_os("THINKHUB_TEST_CUSTOMIZE").is_some();
        // Read-only visual smoke check: navigate our own pages and render our own window.
        // This never clicks a control, changes hardware or captures another application.
        glib::timeout_add_local(Duration::from_millis(900), move || {
            let Some(ui) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            attempts += 1;
            if attempts > 50 {
                eprintln!("Visual smoke check timed out");
                return glib::ControlFlow::Break;
            }
            if !ui.loaded.get() {
                return glib::ControlFlow::Continue;
            }
            if step > 0 {
                let snapshot = gtk::Snapshot::new();
                paintable.snapshot(
                    &snapshot,
                    ui.window.width() as f64,
                    ui.window.height() as f64,
                );
                if let (Some(node), Some(renderer)) = (snapshot.to_node(), ui.window.renderer()) {
                    let result = std::fs::create_dir_all(&directory)
                        .map_err(|e| e.to_string())
                        .and_then(|_| {
                            renderer
                                .render_texture(&node, None)
                                .save_to_png(directory.join(if step > PAGES.len() {
                                    "customize-light-blue.png".into()
                                } else {
                                    format!("page-{}.png", step - 1)
                                }))
                                .map_err(|e| e.to_string())
                        });
                    if let Err(e) = result {
                        eprintln!("Capture failed: {e}");
                        return glib::ControlFlow::Break;
                    }
                } else {
                    ui.window.queue_draw();
                    return glib::ControlFlow::Continue;
                }
            }
            if step == PAGES.len() && test_appearance {
                ui.nav[6].emit_clicked();
                // Opt-in appearance integration check: use an isolated XDG_CONFIG_HOME.
                // Exercise the same GTK signals users trigger, then capture the live update.
                for widget in descendants(ui.content.upcast_ref()) {
                    if let Some(button) = widget.downcast_ref::<gtk::ToggleButton>() {
                        if button.label().as_deref() == Some("Light") {
                            button.set_active(true);
                        }
                    }
                    if let Some(dropdown) = widget.downcast_ref::<gtk::DropDown>() {
                        dropdown.set_selected(1);
                    }
                }
                step += 1;
                return glib::ControlFlow::Continue;
            }
            if step >= PAGES.len() {
                ui.page.set(0);
                ui.render();
                if test_appearance {
                    eprintln!(
                        "Appearance signal check completed: live light theme and blue accent saved"
                    );
                } else {
                    eprintln!(
                        "Read-only visual smoke check completed: {} pages",
                        PAGES.len()
                    );
                }
                return glib::ControlFlow::Break;
            }
            ui.nav[step].emit_clicked();
            step += 1;
            glib::ControlFlow::Continue
        });
    }
    let weak = Rc::downgrade(&ui);
    glib::timeout_add_local(Duration::from_secs(5), move || {
        if let Some(ui) = weak.upgrade() {
            ui.refresh();
            glib::ControlFlow::Continue
        } else {
            glib::ControlFlow::Break
        }
    });
    // The receiver owns Ui only while its window is open. No GTK objects cross threads.
    glib::timeout_add_local(Duration::from_millis(100), move || {
        if !ui.window.is_visible() {
            return glib::ControlFlow::Break;
        }
        while let Ok(event) = rx.try_recv() {
            ui.handle(event);
        }
        glib::ControlFlow::Continue
    });
}

/// Inline field captions such as "Start %" must stay on one line.
#[allow(dead_code)]
fn short_label(text: &str) -> gtk::Label {
    let l = label(text, "muted");
    l.set_wrap(false);
    l
}

const FEEDBACK_PAGE: usize = 7;
const PAGE_KEYWORDS: [&str; 8] = [
    "system processor memory kernel graphics disk live status",
    "battery charge health cycles capacity threshold charging",
    "power profile fan temperature cooling thermal sensors",
    "display brightness backlight keyboard thinklight trackpoint input devices",
    "bios uefi fwupd lvfs update firmware",
    "save preferences diagnostics capabilities blockers",
    "appearance theme dark light accent colour color",
    "bug report email feedback",
];

const REPO_URL: &str = "https://github.com/marioyordanov20039-debug/ThinkHub";
const AUTHOR_URL: &str = "https://github.com/marioyordanov20039-debug";

fn open_link(uri: &str) {
    let _ = gio::AppInfo::launch_default_for_uri(uri, None::<&gio::AppLaunchContext>);
}

fn about_row(title: &str, subtitle: &str, icon: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .activatable(true)
        .build();
    if !subtitle.is_empty() {
        row.set_subtitle(subtitle);
    }
    row.add_suffix(&gtk::Image::from_icon_name(icon));
    row
}

fn show_about(parent: &adw::ApplicationWindow) {
    let dialog = adw::Dialog::new();
    dialog.set_title("About ThinkHub");
    dialog.set_content_width(400);
    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    header.add_css_class("flat");
    header.set_show_title(false);
    toolbar.add_top_bar(&header);
    let page = gtk::Box::new(gtk::Orientation::Vertical, 8);
    page.set_margin_start(24);
    page.set_margin_end(24);
    page.set_margin_bottom(24);
    let icon = gtk::Image::from_icon_name(APP_ID);
    icon.set_pixel_size(128);
    page.append(&icon);
    let name = gtk::Label::new(Some("ThinkHub"));
    name.add_css_class("title-1");
    page.append(&name);
    let tagline = gtk::Label::new(Some(
        "Your ThinkPad, at a glance: battery health, temperatures, fans and supported controls.",
    ));
    tagline.set_wrap(true);
    tagline.set_justify(gtk::Justification::Center);
    page.append(&tagline);
    let version = gtk::Label::new(Some(&format!("Version {}", env!("CARGO_PKG_VERSION"))));
    version.add_css_class("dim-label");
    version.add_css_class("caption");
    version.set_margin_bottom(12);
    page.append(&version);
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    let author = about_row(
        "Author",
        "marioyordanov20039-debug",
        "adw-external-link-symbolic",
    );
    author.connect_activated(|_| open_link(AUTHOR_URL));
    list.append(&author);
    let license = about_row("License", "MIT", "adw-external-link-symbolic");
    license.connect_activated(|_| open_link(&format!("{REPO_URL}/blob/main/LICENSE")));
    list.append(&license);
    page.append(&list);
    toolbar.set_content(Some(&page));
    dialog.set_child(Some(&toolbar));
    dialog.present(Some(parent));
}

fn show_feedback(ui: &Rc<Ui>) {
    let dialog = adw::Dialog::new();
    dialog.set_title("Send Feedback");
    dialog.set_content_width(560);
    dialog.set_content_height(680);
    let form = feedback::page(&ui.window, ui.feedback.clone(), ui.data.borrow().clone());
    form.set_margin_top(12);
    form.set_margin_bottom(24);
    form.set_margin_start(24);
    form.set_margin_end(24);
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&form)
        .build();
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&scroll));
    dialog.set_child(Some(&toolbar));
    dialog.present(Some(&ui.window));
}

fn show_shortcuts(parent: &adw::ApplicationWindow) {
    let dialog = adw::ShortcutsDialog::new();
    let general = adw::ShortcutsSection::new(Some("General"));
    for (title, accel) in [
        ("Search", "<Control>f"),
        ("Refresh live data", "F5"),
        ("Keyboard Shortcuts", "<Control>question"),
        ("Close window", "<Control>w"),
    ] {
        general.add(adw::ShortcutsItem::new(title, accel));
    }
    dialog.add(general);
    let pages = adw::ShortcutsSection::new(Some("Pages"));
    for (i, name) in PAGES.iter().enumerate().take(FEEDBACK_PAGE) {
        pages.add(adw::ShortcutsItem::new(name, &format!("<Alt>{}", i + 1)));
    }
    dialog.add(pages);
    dialog.present(Some(parent));
}

/// Maps ThinkHub's semantic label names onto Adwaita's type scale and colour classes.
pub(crate) fn adwaita_class(class: &str) -> &str {
    match class {
        "muted" | "subtitle" => "dim-label",
        "title" => "title-2",
        "card-title" | "field" => "heading",
        "status" => "caption",
        "notice" => "warning",
        other => other,
    }
}

fn label(text: &str, class: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.set_xalign(0.0);
    l.set_wrap(true);
    if !class.is_empty() {
        let class = adwaita_class(class);
        l.add_css_class(class);
    }
    l
}
fn descendants(widget: &gtk::Widget) -> Vec<gtk::Widget> {
    let mut result = vec![];
    let mut child = widget.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        result.extend(descendants(&widget));
        result.push(widget);
    }
    result
}

// Explicit developer-only check of the real form/review signals. Never presses Send
// in another application. Opening an email draft requires a separate opt-in flag.
fn feedback_smoke(ui: Rc<Ui>, directory: std::path::PathBuf) {
    ui.window.maximize();
    std::fs::create_dir_all(&directory).expect("Create feedback test directory");
    let id = format!(
        "THINKHUB-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
    );
    let subject = format!("Feedback delivery test {id}");
    let message = format!("This is a test of ThinkHub's new Feedback option.\nTest ID: {id}\nPlease confirm this message arrived. No hardware details or logs are attached.");
    ui.nav[7].emit_clicked();
    for widget in descendants(ui.content.upcast_ref()) {
        if let Some(entry) = widget.downcast_ref::<gtk::Entry>() {
            entry.set_text(&subject);
        }
        if let Some(view) = widget.downcast_ref::<gtk::TextView>() {
            view.buffer().set_text(&message);
        }
    }
    assert_eq!(ui.feedback.borrow().subject, subject);
    assert_eq!(ui.feedback.borrow().message, message);
    ui.nav[6].emit_clicked();
    ui.nav[7].emit_clicked();
    assert!(descendants(ui.content.upcast_ref()).iter().any(|w| w
        .downcast_ref::<gtk::Entry>()
        .is_some_and(|e| e.text() == subject)));
    let prepared = feedback::prepare(&ui.feedback.borrow(), &ui.data.borrow()).unwrap();
    std::fs::write(directory.join("test-email.txt"), prepared.copy_text()).unwrap();
    std::fs::write(directory.join("test-mailto.txt"), &prepared.uri).unwrap();
    for widget in descendants(ui.content.upcast_ref()) {
        if let Some(button) = widget.downcast_ref::<gtk::Button>() {
            if button.label().as_deref() == Some("Review feedback") {
                button.emit_clicked();
            }
        }
    }
    glib::timeout_add_local_once(Duration::from_millis(600), move || {
        let review = gtk::Window::list_toplevels()
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Window>().ok())
            .find(|w| w.title().as_deref() == Some("Review feedback"))
            .expect("Review window opened");
        for (name, window) in [
            ("feedback-form.png", ui.window.upcast_ref::<gtk::Window>()),
            ("feedback-review.png", &review),
        ] {
            let paintable = gtk::WidgetPaintable::new(Some(window));
            let snapshot = gtk::Snapshot::new();
            paintable.snapshot(&snapshot, window.width() as f64, window.height() as f64);
            let node = snapshot.to_node().expect("Feedback window painted");
            window
                .renderer()
                .expect("Feedback renderer")
                .render_texture(&node, None)
                .save_to_png(directory.join(name))
                .expect("Save feedback capture");
        }
        eprintln!("Feedback form/review check passed: draft survives navigation; recipient and message preserved; no email sent. Test ID: {id}");
        if std::env::var_os("THINKHUB_FEEDBACK_TEST_OPEN_MAIL").is_some() {
            for widget in descendants(review.upcast_ref()) {
                if let Some(button) = widget.downcast_ref::<gtk::Button>() {
                    if button.label().as_deref() == Some("Open email app") {
                        button.emit_clicked();
                    }
                }
            }
            eprintln!("Requested email draft handoff only; delivery still requires Send in the email app.");
        }
    });
}
fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "Unavailable".into(),
        _ => v.to_string(),
    }
}
fn field(v: &Value, key: &str) -> String {
    text(&v[key])
}
fn list<'a>(v: &'a Value, path: &str) -> &'a [Value] {
    v.pointer(path)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}
fn number(v: &Value, suffix: &str) -> String {
    v.as_f64()
        .map(|n| format!("{n:.1}{suffix}"))
        .unwrap_or_else(|| "Unavailable".into())
}
fn bytes(v: &Value) -> String {
    v.as_f64()
        .map(|n| format!("{:.1} GiB", n / 1_073_741_824.0))
        .unwrap_or_else(|| "Unavailable".into())
}

fn command(args: &[String], authorize: bool) -> Result<String, String> {
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    // Authentication has no arbitrary timeout: the user may need time for polkit.
    let output = if authorize {
        std::process::Command::new(CLI)
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| e.to_string())?
    } else {
        thinkpad_dashboard::process::run(Path::new(CLI), &refs, Duration::from_secs(45), 2_000_000)
            .map_err(|e| format!("{e:#}"))?
    };
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if error.is_empty() {
            format!("Backend exited with {}", output.status)
        } else {
            error
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn controllers(v: &Value) -> Vec<thinkpad_dashboard::controllers::Controller> {
    list(v, "/controllers")
        .iter()
        .filter_map(|c| {
            Some(thinkpad_dashboard::controllers::Controller {
                unit: c["unit"].as_str()?.into(),
                state: c["state"].as_str().unwrap_or("unknown").into(),
            })
        })
        .collect()
}
fn blockers(v: &Value, request: &Value) -> Vec<String> {
    match serde_json::from_value(request.clone()) {
        Ok(request) => thinkpad_dashboard::controllers::blockers(&request, &controllers(v)),
        Err(e) => vec![format!("Invalid request: {e}")],
    }
}
fn plan_allowed(v: &Value) -> bool {
    v.pointer("/plan/changes")
        .and_then(Value::as_array)
        .is_some_and(|changes| {
            changes.iter().all(|c| {
                ["attribute", "before", "after"]
                    .iter()
                    .all(|k| c[*k].is_string())
            })
        })
        && v.get("blockers")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty)
}

fn plan_summary(v: &Value) -> String {
    let mut lines = vec!["Review the proposed hardware change. Administrator authorization is requested only after you press Apply.".to_owned()];
    let changes = list(v, "/plan/changes");
    if changes.is_empty() {
        lines.push("\nThe requested setting already matches the current value.".into());
    }
    for c in changes {
        lines.push(format!(
            "\n{}\n    {} → {}",
            field(c, "attribute"),
            field(c, "before"),
            field(c, "after")
        ));
    }
    for note in list(v, "/plan/notes") {
        lines.push(format!("\n{}", text(note)));
    }
    for reason in list(v, "/blockers") {
        lines.push(format!("\nBlocked: {}", text(reason)));
    }
    lines.join("\n")
}

fn result_summary(title: &str, output: &str) -> String {
    let Ok(v) = serde_json::from_str::<Value>(output) else {
        return output.to_owned();
    };
    if title == "Firmware information" {
        let mut lines = vec!["Cached firmware information · metadata freshness unknown".to_owned()];
        for d in list(&v, "/devices") {
            lines.push(format!(
                "\n{} · installed {}",
                field(d, "name"),
                field(d, "version")
            ));
        }
        lines.push(format!(
            "\nComponents with cached updates: {}",
            v["cached_updates"]
                .as_array()
                .map(|a| a.len().to_string())
                .unwrap_or_else(|| "Unavailable".into())
        ));
        for u in list(&v, "/cached_updates") {
            lines.push(format!(
                "{}: {} → {}",
                field(u, "component"),
                field(u, "installed_version"),
                field(u, "available_versions")
            ));
        }
        for e in list(&v, "/errors") {
            lines.push(format!("\n{}", text(e)));
        }
        lines.push("\nThis check does not confirm that firmware is up to date.".into());
        return lines.join("\n");
    }
    if title == "BIOS information" {
        return list(&v, "/settings")
            .iter()
            .map(|s| format!("{}: {}", field(s, "name"), field(s, "value")))
            .collect::<Vec<_>>()
            .join("\n");
    }
    if let Some(active) = v["active"].as_str() {
        return format!("Active power profile: {active}");
    }
    if v.get("verified") == Some(&Value::Bool(true)) {
        return "The change was applied and verified by the hardware backend.".into();
    }
    if title == "Preferences saved" {
        return "Preferences were saved. Hardware settings were not changed.".into();
    }
    output.to_owned()
}

impl Ui {
    fn refresh(&self) {
        if self.scanning.replace(true) {
            return;
        }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = command(&["status".into()], false)
                .and_then(|s| serde_json::from_str(&s).map_err(|e| e.to_string()));
            let _ = tx.send(Event::Status(result));
        });
    }
    fn handle(self: &Rc<Self>, event: Event) {
        match event {
            Event::Status(Ok(v)) => {
                if v["schema_version"] != 1 || v["app_version"] != env!("CARGO_PKG_VERSION") {
                    self.healthy.set(false);
                    self.scanning.set(false);
                    self.status.set_text("Backend version is incompatible. Reinstall the matching backend before using controls.");
                    return;
                }
                let topology_changed = topology(&self.data.borrow()) != topology(&v);
                *self.data.borrow_mut() = v;
                self.healthy.set(true);
                self.scanning.set(false);
                self.notify_battery(&self.data.borrow());
                if !self.loaded.replace(true)
                    || topology_changed
                    || self.rerender_on_status.replace(false)
                {
                    self.render();
                }
                let data = self.data.borrow();
                for (label, format) in self.bindings.borrow().iter() {
                    label.set_text(&format(&data));
                }
                if !self.busy.get() {
                    self.set_status("Live local data · refreshes every 5 seconds · changes require an explicit action", false);
                }
            }
            Event::Status(Err(e)) => {
                self.healthy.set(false);
                self.scanning.set(false);
                self.set_status(
                    &format!("Live data unavailable; displayed values may be stale. {e}"),
                    true,
                );
            }
            Event::BatteryStep(result) => {
                self.busy.set(false);
                match result {
                    Ok(_) => self.run_next_battery(),
                    Err(e) => {
                        // Keep the staged edits so the user can fix the cause and press Apply again.
                        self.battery_queue.borrow_mut().clear();
                        self.battery_after.replace(None);
                        self.set_status(&plain::friendly_error(&e), true);
                        self.update_apply_bar();
                    }
                }
            }
            Event::BiosRead(result) => {
                self.busy.set(false);
                match result {
                    Ok(values) => {
                        self.bios_values.replace(Some(values));
                        self.set_status(
                            "BIOS values read. They show until you close the app.",
                            false,
                        );
                        if self.page.get() == 4 {
                            self.render();
                        }
                    }
                    Err(e) => self.set_status(&plain::friendly_error(&e), true),
                }
            }
            Event::ReportReady(result) => {
                self.busy.set(false);
                match result {
                    Ok(json) => self.save_report(json),
                    Err(e) => self.set_status(&plain::friendly_error(&e), true),
                }
            }
            Event::Plan(request, result) => {
                self.busy.set(false);
                match result {
                    Ok(plan) => {
                        let allowed = plan_allowed(&plan);
                        let description = plan_summary(&plan);
                        self.dialog(
                            if allowed {
                                "Review hardware change"
                            } else {
                                "Change blocked"
                            },
                            &description,
                            allowed.then_some(vec!["apply".into(), request.to_string()]),
                        );
                    }
                    Err(e) => self.dialog("Cannot prepare this change", &e, None),
                }
            }
            Event::Finished(title, result) => {
                self.busy.set(false);
                match result {
                    Ok(s) => {
                        let message = if s.is_empty() {
                            "Completed successfully.".to_owned()
                        } else {
                            result_summary(&title, &s)
                        };
                        self.dialog(&title, &message, None);
                    }
                    Err(e) => {
                        self.dialog("Action did not complete", &plain::friendly_error(&e), None)
                    }
                }
                self.refresh();
            }
            Event::BiosPlan(result) => {
                self.busy.set(false);
                match result {
                    Ok(plan) => self.review_bios(plan),
                    Err(e) => self.dialog("BIOS update check unavailable", &e, None),
                }
            }
            Event::BiosFinished(result) => {
                self.bios_spinner.stop();
                self.bios_spinner.set_visible(false);
                self.bios_installing.set(false);
                self.busy.set(false);
                if let Some(app) = self.window.application() {
                    let cookie = self.inhibit_cookie.replace(0);
                    if cookie != 0 {
                        app.uninhibit(cookie);
                    }
                }
                match result {
                    Ok(message) => self.dialog("BIOS preparation completed", &message, None),
                    Err(e) => self.dialog("BIOS preparation did not complete", &e, None),
                }
                self.refresh();
            }
        }
    }
    fn render(self: &Rc<Self>) {
        // Move focus out of the page before removing editors or selectable labels.
        self.nav[self.page.get()].grab_focus();
        while let Some(w) = self.content.first_child() {
            self.content.remove(&w);
        }
        self.bindings.borrow_mut().clear();
        for (i, b) in self.nav.iter().enumerate() {
            if i == self.page.get() {
                b.add_css_class("selected");
            } else {
                b.remove_css_class("selected");
            }
        }
        self.content_page.set_title(PAGES[self.page.get()]);
        self.content.append(&label(
            match self.page.get() {
                0 => "Your ThinkPad, at a glance.",
                1 => "Charge, health and the controls your hardware exposes.",
                2 => "Power profiles and live cooling information.",
                3 => "Display brightness, keyboard lighting and TrackPoint controls.",
                4 => "Check and prepare supported BIOS updates through fwupd.",
                6 => "Make ThinkHub feel like yours.",
                7 => "Share a bug report, feature idea or feedback by email.",
                _ => "Save preferences and inspect detected capabilities.",
            },
            "subtitle",
        ));
        if self.page.get() == 6 {
            self.customize();
            return;
        }
        if self.page.get() == 7 {
            self.content.append(&feedback::page(
                &self.window,
                self.feedback.clone(),
                self.data.borrow().clone(),
            ));
            return;
        }
        if !self.loaded.get() {
            self.content
                .append(&label("Waiting for the installed backend…", "muted"));
            return;
        }
        let v = self.data.borrow().clone();
        match self.page.get() {
            0 => self.overview(&v),
            1 => self.batteries(&v),
            2 => self.power(&v),
            3 => self.devices(&v),
            4 => self.firmware(&v),
            _ => self.preferences(&v),
        }
        self.update_apply_bar();
    }
    fn set_status(&self, text: &str, error: bool) {
        self.status.set_text(text);
        if error {
            self.status.add_css_class("error");
        } else {
            self.status.remove_css_class("error");
        }
    }
    fn update_apply_bar(&self) {
        let dirty = self.pending.borrow().is_dirty();
        self.apply_bar.set_visible(self.page.get() == 1);
        self.apply_btn.set_sensitive(dirty && !self.busy.get());
        self.apply_hint
            .set_text(if dirty { "Changes not applied yet" } else { "" });
    }
    /// Runs `go` now, or first asks what to do with unapplied battery edits when leaving that page.
    fn leave_battery_then(self: &Rc<Self>, target: usize, go: Continuation) {
        if self.page.get() == 1 && target != 1 && self.pending.borrow().is_dirty() {
            self.ask_unapplied(go);
        } else {
            go(self);
        }
    }
    /// The "Apply Settings" question: apply, discard, or cancel. `then` runs once the choice is done.
    fn ask_unapplied(self: &Rc<Self>, then: Continuation) {
        let dialog = adw::AlertDialog::new(
            Some("Apply Settings"),
            Some("The current page has unsaved changes. Apply the changes or discard them?"),
        );
        dialog.add_responses(&[
            ("cancel", "Cancel"),
            ("discard", "Discard"),
            ("apply", "Apply"),
        ]);
        dialog.set_response_appearance("discard", adw::ResponseAppearance::Destructive);
        dialog.set_response_appearance("apply", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("apply"));
        dialog.set_close_response("cancel");
        let weak = Rc::downgrade(self);
        dialog.connect_response(None, move |_, response| {
            let Some(ui) = weak.upgrade() else { return };
            match response {
                "apply" => {
                    let weak_then = Rc::downgrade(&ui);
                    let then = then.clone();
                    ui.apply_battery(Some(Box::new(move || {
                        if let Some(ui) = weak_then.upgrade() {
                            then(&ui);
                        }
                    })));
                }
                "discard" => {
                    ui.pending.replace(Default::default());
                    ui.update_apply_bar();
                    then(&ui);
                }
                _ => {}
            }
        });
        dialog.present(Some(&self.window));
    }
    /// Confirms the staged battery commands, then runs them one by one. `after` runs on success.
    fn apply_battery(self: &Rc<Self>, after: Option<Box<dyn Fn()>>) {
        let steps = staged::plan(&self.pending.borrow());
        if steps.is_empty() {
            if let Some(after) = after {
                after();
            }
            return;
        }
        let body = format!(
            "{}\n\nYour system will ask for administrator approval for each change.",
            steps
                .iter()
                .map(|s| s.summary.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        );
        let dialog = adw::AlertDialog::new(Some("Apply battery settings?"), Some(&body));
        dialog.add_responses(&[("cancel", "Cancel"), ("apply", "Apply")]);
        dialog.set_response_appearance("apply", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("apply"));
        dialog.set_close_response("cancel");
        self.battery_after.replace(after);
        let weak = Rc::downgrade(self);
        dialog.connect_response(None, move |_, response| {
            let Some(ui) = weak.upgrade() else { return };
            if response == "apply" {
                ui.battery_queue
                    .replace(steps.iter().map(|s| s.args.clone()).collect());
                ui.run_next_battery();
            } else {
                ui.battery_after.replace(None);
            }
        });
        dialog.present(Some(&self.window));
    }
    fn run_next_battery(self: &Rc<Self>) {
        let next = self.battery_queue.borrow_mut().pop_front();
        let Some(args) = next else {
            self.pending.replace(Default::default());
            // The new values arrive with the next reading; redraw the editors then.
            self.rerender_on_status.set(true);
            self.set_status("Done. The battery page shows the new values.", false);
            self.update_apply_bar();
            self.refresh();
            let after = self.battery_after.take();
            if let Some(after) = after {
                after();
            }
            return;
        };
        if self.busy.replace(true) {
            return;
        }
        self.set_status("Working…", false);
        self.update_apply_bar();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Event::BatteryStep(command(&args, true)));
        });
    }
    fn limit_handler(
        self: &Rc<Self>,
        id: &str,
        from: (u8, u8),
        start: &gtk::Scale,
        end: &gtk::Scale,
        summary: &gtk::Label,
    ) -> impl Fn(&gtk::Scale) + 'static {
        let weak = Rc::downgrade(self);
        let id = id.to_owned();
        let (start, end, summary) = (start.clone(), end.clone(), summary.clone());
        move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.limits_changed(&id, from, &start, &end, &summary);
            }
        }
    }
    /// Snaps both handles to 5% steps, keeps the 5% gap, and stages the result.
    fn limits_changed(
        &self,
        id: &str,
        from: (u8, u8),
        start: &gtk::Scale,
        end: &gtk::Scale,
        summary: &gtk::Label,
    ) {
        if self.syncing.get() {
            return;
        }
        let snap = |value: f64| ((value / 5.0).round() * 5.0).clamp(0.0, 100.0) as u8;
        let (s, e) = staged::clamp(snap(start.value()), snap(end.value()));
        self.syncing.set(true);
        start.set_value(f64::from(s));
        end.set_value(f64::from(e));
        self.syncing.set(false);
        summary.set_text(&limit_text(s, e));
        staged::stage_range(&mut self.pending.borrow_mut(), id, from, s, e);
        self.update_apply_bar();
    }
    fn charge_limit_editor(
        self: &Rc<Self>,
        card: &gtk::Box,
        id: &str,
        from: (u8, u8),
        staged_range: Option<&staged::Range>,
    ) {
        let (start, end) = staged_range.map_or(from, |r| (r.start, r.end));
        let summary = label(&limit_text(start, end), "dim-label");
        let start_scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 100.0, 5.0);
        let end_scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 100.0, 5.0);
        for scale in [&start_scale, &end_scale] {
            scale.set_digits(0);
            // The numbers are in the sentence above the handles; the marks show the scale.
            scale.set_draw_value(false);
            scale.set_hexpand(true);
            // A mark every 10%, as on the Qt bar.
            for mark in (0..=100).step_by(10) {
                scale.add_mark(
                    f64::from(mark),
                    gtk::PositionType::Bottom,
                    Some(&mark.to_string()),
                );
            }
        }
        self.syncing.set(true);
        start_scale.set_value(f64::from(start));
        end_scale.set_value(f64::from(end));
        self.syncing.set(false);
        start_scale.connect_value_changed(self.limit_handler(
            id,
            from,
            &start_scale,
            &end_scale,
            &summary,
        ));
        end_scale.connect_value_changed(self.limit_handler(
            id,
            from,
            &start_scale,
            &end_scale,
            &summary,
        ));
        let editor = gtk::Box::new(gtk::Orientation::Vertical, 6);
        editor.append(&label("Charge limit", "muted"));
        editor.append(&label("Start charging below", "dim-label"));
        editor.append(&start_scale);
        editor.append(&label("Stop charging at", "dim-label"));
        editor.append(&end_scale);
        editor.append(&summary);
        editor.append(&label(
            "Lower values reduce wear. Drag the handles, then press Apply.",
            "muted",
        ));
        card.append(&editor);
    }
    fn charging_mode_editor(
        self: &Rc<Self>,
        card: &gtk::Box,
        id: &str,
        current: &str,
        staged_mode: Option<&staged::Mode>,
    ) {
        let options = ["auto", "inhibit-charge"];
        let labels: Vec<String> = options
            .iter()
            .map(|m| plain::charge_mode_label(m))
            .collect();
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let dropdown = gtk::DropDown::from_strings(&refs);
        let shown = staged_mode.map_or(current, |m| m.value.as_str());
        dropdown.set_selected(options.iter().position(|o| *o == shown).unwrap_or(0) as u32);
        let row = gtk::Box::new(gtk::Orientation::Vertical, 6);
        row.append(&label("Charging mode", "muted"));
        row.append(&dropdown);
        row.append(&label(
            "Normal charges as usual. Paused stops charging while the charger is connected.",
            "muted",
        ));
        card.append(&row);
        let weak = Rc::downgrade(self);
        let id = id.to_owned();
        let current = current.to_owned();
        dropdown.connect_selected_notify(move |d| {
            let Some(ui) = weak.upgrade() else { return };
            if ui.syncing.get() {
                return;
            }
            let value = options[d.selected() as usize];
            staged::stage_mode(&mut ui.pending.borrow_mut(), &id, &current, value);
            ui.update_apply_bar();
        });
    }
    fn notify_battery(&self, v: &Value) {
        let Some(percent) = v["hardware"]["battery_overview"]["percent"].as_f64() else {
            return;
        };
        let external = list(v, "/hardware/power_sources")
            .iter()
            .any(|p| p["online"] == true);
        let last = self.last_percent.replace(Some(percent));
        if !external && percent <= 15.0 && !self.low_notified.get() {
            self.low_notified.set(true);
            self.send_notification(
                "Battery low",
                &format!("Battery is at {}%. Connect the charger.", percent.round()),
            );
        }
        if external || percent > 20.0 {
            self.low_notified.set(false);
        }
        if external
            && percent >= 100.0
            && last.is_some_and(|l| l < 100.0)
            && !self.full_notified.get()
        {
            self.full_notified.set(true);
            self.send_notification("Battery fully charged", "You can unplug the charger.");
        }
        if !external || percent < 100.0 {
            self.full_notified.set(false);
        }
    }
    fn send_notification(&self, title: &str, body: &str) {
        if let Some(app) = self.window.application() {
            let notification = gio::Notification::new(title);
            notification.set_body(Some(body));
            app.send_notification(Some("thinkhub-battery"), &notification);
        }
    }
    fn read_bios(self: &Rc<Self>) {
        if self.busy.replace(true) {
            return;
        }
        self.set_status("Waiting for administrator approval…", false);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = command(
                &["firmware".into(), "bios".into(), "--authorized".into()],
                true,
            )
            .and_then(|s| serde_json::from_str::<Value>(&s).map_err(|e| e.to_string()));
            let _ = tx.send(Event::BiosRead(result));
        });
    }
    fn request_report(self: &Rc<Self>) {
        if self.busy.replace(true) {
            return;
        }
        self.set_status("Creating the report…", false);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Event::ReportReady(command(&["report".into()], false)));
        });
    }
    fn save_report(self: &Rc<Self>, json: String) {
        let dialog = gtk::FileDialog::new();
        dialog.set_title("Save diagnostic report");
        dialog.set_initial_name(Some("thinkhub-report.json"));
        let weak = Rc::downgrade(self);
        dialog.save(Some(&self.window), gio::Cancellable::NONE, move |result| {
            let Some(ui) = weak.upgrade() else { return };
            match result.ok().and_then(|file| file.path()) {
                Some(path) => match write_private(&path, json.as_bytes()) {
                    Ok(()) => ui.set_status("Report saved. Review it before you share it.", false),
                    Err(e) => ui.set_status(&format!("Could not save the report: {e}"), true),
                },
                None => ui.set_status("Report not saved.", false),
            }
        });
    }
    fn card(&self, title: &str) -> gtk::Box {
        // GNOME-settings pattern: a small heading above a boxed group of rows.
        let section = gtk::Box::new(gtk::Orientation::Vertical, 8);
        section.append(&label(title, "heading"));
        let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
        b.add_css_class("card");
        section.append(&b);
        self.content.append(&section);
        b
    }
    fn note(&self, parent: &gtk::Box, text: &str) {
        parent.append(&label(text, "muted"));
    }
    fn make_row(&self, parent: &gtk::Box, name: &str, value: &str) -> gtk::Label {
        if parent.last_child().is_some_and(|w| w.has_css_class("row")) {
            parent.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 20);
        row.add_css_class("row");
        let key = label(name, "");
        key.set_wrap(false);
        key.set_valign(gtk::Align::Center);
        // The value takes the remaining width, right-aligned, and wraps only when it must.
        let val = label(value, "dim-label");
        val.set_selectable(true);
        val.set_hexpand(true);
        val.set_xalign(1.0);
        val.set_justify(gtk::Justification::Right);
        val.set_valign(gtk::Align::Center);
        row.append(&key);
        row.append(&val);
        parent.append(&row);
        val
    }
    fn row(&self, parent: &gtk::Box, name: &str, value: &str) {
        self.make_row(parent, name, value);
    }
    fn bound(&self, parent: &gtk::Box, name: &str, format: impl Fn(&Value) -> String + 'static) {
        let val = self.make_row(parent, name, &format(&self.data.borrow()));
        self.bindings.borrow_mut().push((val, Box::new(format)));
    }
    fn path(&self, parent: &gtk::Box, name: &str, pointer: &str) {
        let p = pointer.to_owned();
        self.bound(parent, name, move |v| {
            text(v.pointer(&p).unwrap_or(&Value::Null))
        });
    }
    fn request(self: &Rc<Self>, request: Value) {
        if !self.healthy.get() {
            self.dialog(
                "Live backend unavailable",
                "Refresh live data successfully before preparing a change.",
                None,
            );
            return;
        }
        if self.busy.replace(true) {
            return;
        }
        self.status.set_text("Preparing a fresh change preview…");
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = command(&["plan".into(), request.to_string()], false)
                .and_then(|s| serde_json::from_str(&s).map_err(|e| e.to_string()));
            let _ = tx.send(Event::Plan(request, result));
        });
    }
    fn run(self: &Rc<Self>, title: &str, args: Vec<String>) {
        if !self.healthy.get() {
            self.dialog(
                "Live backend unavailable",
                "Refresh live data successfully before running an action.",
                None,
            );
            return;
        }
        if self.busy.replace(true) {
            return;
        }
        self.status.set_text(
            "Action in progress · respond to the system authorization dialog if one appears",
        );
        let tx = self.tx.clone();
        let title = title.to_owned();
        std::thread::spawn(move || {
            let result = command(&args, true);
            let _ = tx.send(Event::Finished(title, result));
        });
    }
    fn dialog(self: &Rc<Self>, title: &str, details: &str, action: Option<Vec<String>>) {
        let window = gtk::Window::builder()
            .title(title)
            .transient_for(&self.window)
            .modal(true)
            .default_width(680)
            .default_height(420)
            .build();
        let body = gtk::Box::new(gtk::Orientation::Vertical, 14);
        body.add_css_class("page");
        body.append(&label(title, "card-title"));
        let view = gtk::TextView::builder()
            .editable(false)
            .cursor_visible(false)
            .monospace(true)
            .wrap_mode(gtk::WrapMode::WordChar)
            .build();
        // Plain text only: system values never become markup or shell code.
        view.buffer().set_text(details);
        let scroll = gtk::ScrolledWindow::builder()
            .vexpand(true)
            .child(&view)
            .build();
        body.append(&scroll);
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        buttons.set_halign(gtk::Align::End);
        let close = gtk::Button::with_label(if action.is_some() { "Cancel" } else { "Close" });
        let w = window.downgrade();
        close.connect_clicked(move |_| {
            if let Some(w) = w.upgrade() {
                w.close();
            }
        });
        buttons.append(&close);
        if let Some(args) = action {
            let apply = gtk::Button::with_label("Apply change");
            apply.add_css_class("suggested-action");
            let weak = Rc::downgrade(self);
            let w = window.downgrade();
            let once = Cell::new(false);
            apply.connect_clicked(move |_| {
                if once.replace(true) {
                    return;
                }
                if let Some(ui) = weak.upgrade() {
                    ui.run("Action completed", args.clone());
                }
                if let Some(w) = w.upgrade() {
                    w.close();
                }
            });
            buttons.append(&apply);
        }
        body.append(&buttons);
        window.set_child(Some(&body));
        window.present();
    }
    fn preview_button(
        self: &Rc<Self>,
        parent: &gtk::Box,
        v: &Value,
        sample: &Value,
        make: impl Fn() -> Value + 'static,
    ) {
        let reasons = blockers(v, sample);
        let button = gtk::Button::with_label("Review change…");
        button.set_halign(gtk::Align::Start);
        button.add_css_class("suggested-action");
        if !reasons.is_empty() {
            button.set_sensitive(false);
            self.note(parent, &reasons.join("\n"));
        }
        let weak = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.request(make());
            }
        });
        parent.append(&button);
    }
    fn overview(&self, v: &Value) {
        if let Some(banner) = plain::summary(v) {
            let class = match banner.level {
                plain::Level::Positive => "success",
                plain::Level::Warning => "warning",
                plain::Level::Error => "error",
            };
            self.content.append(&label(&banner.text, class));
        }
        let card = self.card(&field(&v["hardware"]["system"], "model"));
        self.path(&card, "System", "/overview/os_name");
        self.path(&card, "Processor", "/overview/cpu_model");
        self.bound(&card, "Memory available", |v| {
            format!(
                "{} of {}",
                bytes(&v["overview"]["memory_available_bytes"]),
                bytes(&v["overview"]["memory_total_bytes"])
            )
        });
        self.path(&card, "Kernel", "/overview/kernel");
        let card = self.card("Live status");
        self.bound(&card, "Battery charge", |v| {
            number(&v["hardware"]["battery_overview"]["percent"], "%")
        });
        self.bound(&card, "Power source", |v| {
            if list(v, "/hardware/power_sources")
                .iter()
                .any(|p| p["online"] == true)
            {
                "External power".into()
            } else {
                "No external power reported".into()
            }
        });
        self.path(&card, "Power profile", "/power/state/active");
        self.bound(&card, "CPU temperature", |v| {
            list(v, "/hardware/sensors")
                .iter()
                .find(|s| {
                    s["driver"] == "coretemp"
                        && s["label"]
                            .as_str()
                            .is_some_and(|l| l.starts_with("Package"))
                })
                .or_else(|| {
                    list(v, "/hardware/sensors")
                        .iter()
                        .find(|s| s["label"] == "CPU")
                })
                .map(|s| number(&s["value"], " °C"))
                .unwrap_or_else(|| "Unavailable".into())
        });
        self.bound(&card, "Fan speed", |v| {
            list(v, "/hardware/sensors")
                .iter()
                .filter(|s| s["unit"] == "RPM")
                .map(|s| number(&s["value"], " RPM"))
                .collect::<Vec<_>>()
                .join(" · ")
        });
        let card = self.card("Hardware");
        for gpu in list(v, "/overview/graphics") {
            self.row(
                &card,
                "Graphics",
                &format!("{} · {}", field(gpu, "vendor"), field(gpu, "driver")),
            );
        }
        for drive in list(v, "/overview/drives")
            .iter()
            .filter(|d| d["size_bytes"].as_u64().unwrap_or(0) > 0)
        {
            self.row(
                &card,
                &field(drive, "id"),
                &format!(
                    "{} · {}",
                    field(drive, "model"),
                    bytes(&drive["size_bytes"])
                ),
            );
        }
        self.note(&card,"Only capabilities detected on this machine are exposed. Support varies with model, firmware and kernel.");
    }
    fn batteries(self: &Rc<Self>, v: &Value) {
        let found = list(v, "/hardware/batteries");
        if found.is_empty() {
            self.note(
                &self.card("Battery"),
                "No battery was detected on this laptop.",
            );
            return;
        }
        let staged_now = self.pending.borrow().clone();
        for (i, b) in found.iter().enumerate() {
            let id = field(b, "id");
            let title = if found.len() > 1 {
                format!("Battery {}", i + 1)
            } else {
                "Battery".to_owned()
            };
            let card = self.card(&title);
            if b["present"] != true {
                self.note(&card, "This battery is not inserted.");
                continue;
            }
            self.bound(&card, "Charge", move |v| {
                let b = &v["hardware"]["batteries"][i];
                format!(
                    "{} · {}",
                    number(&b["percent"], "%"),
                    plain::charging_state(&field(b, "status"))
                )
            });
            self.bound(&card, "Health", move |v| {
                number(
                    &v["hardware"]["batteries"][i]["health_percent"],
                    "% of original",
                )
            });
            self.bound(&card, "Capacity", move |v| {
                let b = &v["hardware"]["batteries"][i];
                format!(
                    "{} now, {} when new",
                    number(&b["energy_full_wh"], " Wh"),
                    number(&b["energy_design_wh"], " Wh")
                )
            });
            self.bound(&card, "Charge cycles", move |v| {
                text(&v["hardware"]["batteries"][i]["cycles"])
            });
            match (
                b["charge_start_percent"].as_u64(),
                b["charge_end_percent"].as_u64(),
            ) {
                (Some(start), Some(end)) => {
                    let staged = staged_now.range.as_ref().filter(|r| r.battery == id);
                    self.charge_limit_editor(&card, &id, (start as u8, end as u8), staged);
                }
                _ => self.note(&card, &format!("Charge limit: {}", plain::NOT_DETECTED)),
            }
            let modes: Vec<String> = list(b, "/charge_modes/available")
                .iter()
                .filter_map(|m| m.as_str().map(str::to_owned))
                .collect();
            if modes.iter().any(|m| m == "auto") && modes.iter().any(|m| m == "inhibit-charge") {
                let active = text(&b["charge_modes"]["active"]);
                let staged = staged_now.mode.as_ref().filter(|m| m.battery == id);
                self.charging_mode_editor(&card, &id, &active, staged);
            }
        }
    }
    fn power(self: &Rc<Self>, v: &Value) {
        let profiles: Vec<String> = list(v, "/power/state/profiles")
            .iter()
            .filter_map(|p| p["id"].as_str().map(str::to_owned))
            .collect();
        let card = self.card("Performance mode");
        self.note(
            &card,
            "Controls how hard the processor works. Balanced suits everyday use.",
        );
        self.bound(&card, "Current mode", |v| {
            plain::mode_name(&text(&v["power"]["state"]["active"]))
        });
        if profiles.is_empty() {
            self.note(
                &card,
                "The power profile service is not running, so modes cannot be changed.",
            );
        }
        let group = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        group.add_css_class("linked");
        group.set_halign(gtk::Align::Start);
        for profile in profiles {
            let b = gtk::Button::with_label(&plain::mode_name(&profile));
            let weak = Rc::downgrade(self);
            b.connect_clicked(move |_| {
                if let Some(ui) = weak.upgrade() {
                    ui.dialog(
                        "Change performance mode",
                        &format!(
                            "Switch to {}? The power service will check for active holds and policy restrictions.",
                            plain::mode_name(&profile)
                        ),
                        Some(vec!["power".into(), "set".into(), profile.clone()]),
                    );
                }
            });
            group.append(&b);
        }
        if !group.first_child().is_none() {
            card.append(&group);
        }
        let holds = list(v, "/power/state/holds");
        let mode_changes = if holds.is_empty() {
            "Allowed".to_owned()
        } else {
            let who: Vec<&str> = holds
                .iter()
                .map(|h| {
                    h["reason"]
                        .as_str()
                        .or(h["app_id"].as_str())
                        .or(h["application"].as_str())
                        .unwrap_or("a program")
                })
                .collect();
            format!("Blocked by {}", who.join(", "))
        };
        self.row(&card, "Mode changes", &mode_changes);

        let card = self.card("Temperatures and fan");
        self.note(
            &card,
            "Readings from sensors inside your ThinkPad. ThinkHub only monitors these; manual fan control is not offered yet.",
        );
        for (i, s) in list(v, "/hardware/sensors").iter().enumerate() {
            let driver = field(s, "driver");
            let label_text = field(s, "label");
            let unit = field(s, "unit");
            if driver == "thinkpad"
                && label_text.starts_with("temp")
                && s["value"].as_f64() == Some(0.)
            {
                continue;
            }
            let (name, suffix) = if unit == "RPM" {
                ("Cooling fan".to_owned(), " RPM".to_owned())
            } else {
                (plain::sensor_name(&driver, &label_text), format!(" {unit}"))
            };
            self.bound(&card, &name, move |v| {
                number(&v["hardware"]["sensors"][i]["value"], &suffix)
            });
        }

        let card = self.card("Other power tools");
        self.note(
            &card,
            "Tools such as TLP can also change power settings. Running several at once can cause conflicts. If a tool is running, ThinkHub avoids changing the settings that tool manages.",
        );
        for c in list(v, "/controllers") {
            let unit = field(c, "unit");
            let name = plain::tool_name(&unit).map_or(unit.clone(), str::to_owned);
            self.row(&card, &name, plain::tool_state(&field(c, "state")));
        }
    }
    fn devices(self: &Rc<Self>, v: &Value) {
        let card = self.card("Connected displays");
        for d in list(v, "/devices/displays")
            .iter()
            .filter(|d| d["connected"] == true)
        {
            self.row(
                &card,
                &field(d, "connector"),
                &format!(
                    "Advertised modes: {}",
                    d["supported_resolutions"]
                        .as_array()
                        .map(|a| a.iter().map(text).collect::<Vec<_>>().join(", "))
                        .unwrap_or_else(|| "Unavailable".into())
                ),
            );
        }
        for d in list(v, "/desktop/outputs") {
            self.row(
                &card,
                &field(d, "name"),
                &format!(
                    "{} × {} · {} Hz · scale {}",
                    field(d, "width"),
                    field(d, "height"),
                    field(d, "refresh_hz"),
                    field(d, "scale")
                ),
            );
        }
        for (i, b) in list(v, "/hardware/brightness").iter().enumerate() {
            let Some(max) = b["maximum"].as_u64().filter(|m| *m > 0) else {
                continue;
            };
            let id = field(b, "id");
            let display = b["kind"] == "display";
            let card = self.card(if display {
                "Display brightness"
            } else if id.contains("thinklight") {
                "ThinkLight"
            } else {
                "Keyboard backlight"
            });
            self.note(&card, &id);
            self.bound(&card, "Current level", move |v| {
                if display {
                    number(
                        &json!(
                            v["hardware"]["brightness"][i]["current"]
                                .as_f64()
                                .unwrap_or(0.)
                                / max as f64
                                * 100.
                        ),
                        "%",
                    )
                } else {
                    format!(
                        "{} / {max}",
                        field(&v["hardware"]["brightness"][i], "current")
                    )
                }
            });
            let spin = gtk::SpinButton::with_range(0., if display { 100. } else { max as f64 }, 1.);
            let current = b["current"].as_f64().unwrap_or(0.);
            spin.set_value(if display {
                current / max as f64 * 100.
            } else {
                current
            });
            card.append(&spin);
            let sample = json!({"kind":"brightness","device":id,"value":0});
            self.preview_button(
                &card,
                v,
                &sample,
                move || json!({"kind":"brightness","device":id,"value":if display { (spin.value() / 100. * max as f64).round() as u64 } else {spin.value() as u64}}),
            );
        }
        for (i, t) in list(v, "/devices/trackpoints").iter().enumerate() {
            let card = self.card(&field(t, "name"));
            let controller = field(t, "controller");
            for setting in ["sensitivity", "speed"] {
                if let Some(current) = t[setting].as_u64() {
                    self.path(
                        &card,
                        &format!("Current {setting}"),
                        &format!("/devices/trackpoints/{i}/{setting}"),
                    );
                    let spin = gtk::SpinButton::with_range(1., 255., 1.);
                    spin.set_value(current as f64);
                    card.append(&spin);
                    let id = controller.clone();
                    let sample = json!({"kind":"track_point","controller":id,"setting":setting,"value":current});
                    self.preview_button(&card,v,&sample,move||json!({"kind":"track_point","controller":id,"setting":setting,"value":spin.value_as_int()}));
                }
            }
        }
        let card = self.card("Input devices");
        for input in list(v, "/devices/inputs")
            .iter()
            .filter(|i| i["kind"] != "other")
        {
            self.row(&card, &field(input, "kind"), &field(input, "name"));
        }
        self.note(&card,"Desktop acceleration, tap-to-click and display-mode changes are not implemented. No keyboard or pointer events are recorded.");
    }
    fn check_bios(&self) {
        if self.busy.replace(true) {
            return;
        }
        self.status
            .set_text("Checking BIOS releases and update readiness…");
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = firmware_update::inspect().map_err(|e| format!("{e:#}"));
            let _ = tx.send(Event::BiosPlan(result));
        });
    }
    fn review_bios(self: &Rc<Self>, plan: BiosPlan) {
        let window = gtk::Window::builder()
            .title("BIOS update warning")
            .transient_for(&self.window)
            .modal(true)
            .default_width(640)
            .default_height(680)
            .build();
        let body = gtk::Box::new(gtk::Orientation::Vertical, 16);
        body.add_css_class("page");
        body.append(&label("BIOS update warning", "title"));
        body.append(&label(
            &format!("{} · installed {}", plan.component, plan.installed_version),
            "",
        ));
        if let Some(release) = &plan.release {
            body.append(&label(
                &format!("Available BIOS: {} · stable LVFS catalog", release.version),
                "accent",
            ));
        }
        let warning = gtk::Box::new(gtk::Orientation::Vertical, 10);
        warning.add_css_class("bios-warning");
        warning.append(&label(
            "An interrupted BIOS update can prevent this PC from starting.",
            "bios-warning-title",
        ));
        warning.append(&label("Save your work and connect AC power. Do not power off, disconnect power, suspend, or close the lid while the firmware updater is running. A restart is normally required to apply the BIOS update. If disk encryption uses the TPM, have your recovery key available.",""));
        body.append(&warning);
        body.append(&label("After you confirm, the system will request your administrator password. ThinkHub never sees or stores that password. Cancelling the warning or the authorization dialog stops the update before staging. ThinkHub will not restart your PC automatically.","muted"));
        for reason in &plan.blockers {
            body.append(&label(reason, "notice"));
        }
        let acknowledge = gtk::CheckButton::with_label(
            "I understand the risks and want to prepare this BIOS update.",
        );
        acknowledge.set_tooltip_text(Some(
            "The next step requires system administrator authorization.",
        ));
        acknowledge.set_sensitive(plan.ready());
        body.append(&acknowledge);
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        buttons.set_halign(gtk::Align::End);
        let cancel = gtk::Button::with_label("Close");
        let weak = window.downgrade();
        cancel.connect_clicked(move |_| {
            if let Some(w) = weak.upgrade() {
                w.close();
            }
        });
        buttons.append(&cancel);
        let prepare = gtk::Button::with_label("Authenticate & prepare BIOS update…");
        prepare.add_css_class("suggested-action");
        prepare.set_sensitive(false);
        let weak = prepare.downgrade();
        acknowledge.connect_toggled(move |b| {
            if let Some(prepare) = weak.upgrade() {
                prepare.set_sensitive(b.is_active());
            }
        });
        let weak = Rc::downgrade(self);
        let dialog = window.downgrade();
        let once = Cell::new(false);
        prepare.connect_clicked(move |_| {
            if once.replace(true) {
                return;
            }
            if let Some(ui) = weak.upgrade() {
                ui.prepare_bios(plan.clone());
            }
            if let Some(w) = dialog.upgrade() {
                w.close();
            }
        });
        buttons.append(&prepare);
        body.append(&buttons);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&body)
            .build();
        window.set_child(Some(&scroll));
        window.present();
        // Explicit development capture opens only the read-only review; never acknowledges it.
        if let Some(path) = std::env::var_os("THINKHUB_CAPTURE_BIOS_REVIEW") {
            let paintable = gtk::WidgetPaintable::new(Some(&window));
            let weak = window.downgrade();
            let mut attempts = 0;
            glib::timeout_add_local(Duration::from_millis(700), move || {
                attempts += 1;
                let Some(window) = weak.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                if attempts > 10 {
                    return glib::ControlFlow::Break;
                }
                let snapshot = gtk::Snapshot::new();
                paintable.snapshot(&snapshot, window.width() as f64, window.height() as f64);
                if let (Some(node), Some(renderer)) = (snapshot.to_node(), window.renderer()) {
                    match renderer.render_texture(&node, None).save_to_png(&path) {
                        Ok(()) => eprintln!("Read-only BIOS warning capture completed"),
                        Err(e) => eprintln!("BIOS warning capture failed: {e}"),
                    }
                    return glib::ControlFlow::Break;
                }
                window.queue_draw();
                glib::ControlFlow::Continue
            });
        }
    }
    fn prepare_bios(&self, plan: BiosPlan) {
        if !plan.ready() || self.busy.replace(true) {
            return;
        }
        self.bios_installing.set(true);
        self.bios_spinner.set_visible(true);
        self.bios_spinner.start();
        if let Some(app) = self.window.application() {
            self.inhibit_cookie.set(app.inhibit(
                Some(&self.window),
                gtk::ApplicationInhibitFlags::LOGOUT | gtk::ApplicationInhibitFlags::SUSPEND,
                Some("Preparing BIOS update with fwupd"),
            ));
        }
        self.status.set_text("Authorizing / preparing BIOS with fwupd · keep AC connected · do not power off or suspend");
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = firmware_update::install_reviewed(&mut firmware_update::System, &plan)
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(Event::BiosFinished(result));
        });
    }
    fn firmware(self: &Rc<Self>, v: &Value) {
        let card = self.card("BIOS updates");
        self.note(&card,"Supported UEFI BIOS updates are provided by fwupd and the stable LVFS catalog. Checking uses the local catalog; refresh it to look for newly published releases. Only an explicit, confirmed Prepare action can stage firmware.");
        let check = gtk::Button::with_label("Check BIOS updates…");
        check.set_halign(gtk::Align::Start);
        check.set_sensitive(v["firmware"]["client_installed"] == true);
        let weak = Rc::downgrade(self);
        check.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.check_bios();
            }
        });
        card.append(&check);
        let refresh = gtk::Button::with_label("Refresh update catalog");
        refresh.set_halign(gtk::Align::Start);
        refresh.set_sensitive(v["firmware"]["client_installed"] == true);
        let weak = Rc::downgrade(self);
        refresh.connect_clicked(move |_|if let Some(ui)=weak.upgrade(){if ui.busy.replace(true){return;}ui.status.set_text("Downloading firmware metadata from enabled remotes; no BIOS installation requested…");let tx=ui.tx.clone();std::thread::spawn(move ||{let result=firmware_update::refresh().map_err(|e|format!("{e:#}"));let _=tx.send(Event::Finished("Update catalog refreshed".into(),result));});});
        card.append(&refresh);
        self.note(&card,"Keep AC connected and laptop batteries at 30% or above. fwupd enforces additional model-specific requirements. ThinkHub never restarts the computer automatically.");
        let card = self.card("System firmware");
        self.path(&card, "BIOS version", "/hardware/system/bios_version");
        self.path(&card, "BIOS date", "/hardware/system/bios_date");
        self.bound(&card, "Restart needed", |v| {
            match v["firmware"]["bios"]["pending_reboot"].as_bool() {
                Some(true) => "Yes".to_owned(),
                Some(false) => "No".to_owned(),
                None => plain::NOT_DETECTED.to_owned(),
            }
        });
        self.bound(&card, "BIOS password", |v| {
            match v["firmware"]["bios"]["password_set"].as_bool() {
                Some(true) => "Set".to_owned(),
                Some(false) => "Not set".to_owned(),
                None => plain::NOT_DETECTED.to_owned(),
            }
        });
        self.note(&card,"ThinkHub does not handle BIOS passwords. Options are hidden or refused while one is set.");
        self.note(&card,"Read cached fwupd device and update information. Metadata freshness is unknown. This does not refresh metadata, download, flash firmware or reboot.");
        let b = gtk::Button::with_label("Read firmware update information");
        b.set_sensitive(v["firmware"]["client_installed"] == true);
        let weak = Rc::downgrade(self);
        b.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.run(
                    "Firmware information",
                    vec!["firmware".into(), "scan".into()],
                );
            }
        });
        card.append(&b);

        let card = self.card("BIOS options");
        self.note(&card, "Options stored in the BIOS, such as Fn key behaviour and USB charging. Reading the current values asks for your administrator password.");
        let read = gtk::Button::with_label("Read current values…");
        read.set_halign(gtk::Align::Start);
        read.set_sensitive(v["firmware"]["bios"]["interface_present"] == true);
        let weak = Rc::downgrade(self);
        read.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.read_bios();
            }
        });
        card.append(&read);
        let read_values = self.bios_values.borrow().clone();
        let settings: Vec<Value> = match &read_values {
            Some(values) => list(values, "/settings").to_vec(),
            None => list(v, "/firmware/bios/settings").to_vec(),
        };
        if settings.is_empty() {
            self.note(&card, "No BIOS options were reported.");
        }
        for setting in &settings {
            let raw = field(setting, "name");
            let name = raw
                .chars()
                .enumerate()
                .flat_map(|(i, c)| {
                    if i > 0
                        && c.is_uppercase()
                        && raw.chars().nth(i - 1).is_some_and(|p| p.is_lowercase())
                    {
                        vec![' ', c]
                    } else {
                        vec![c]
                    }
                })
                .collect::<String>();
            let value = if read_values.is_none() {
                "Not read yet".to_owned()
            } else if setting["readable"] == true {
                text(&setting["value"])
            } else {
                "Needs administrator access to read".to_owned()
            };
            self.row(&card, &name, &value);
        }
        self.note(&card, "Options that can be changed are applied with the command line: thinkpad-dashboard apply. Changes take effect after a restart.");
    }
    fn set_appearance(&self, value: appearance::Appearance, feedback: &gtk::Label) {
        configure_theme(value.theme);
        self.css.load_from_data(&appearance_css(&value));
        *self.appearance.borrow_mut() = value.clone();
        match appearance::path().and_then(|p| appearance::save(&p, &value)) {
            Ok(()) => {
                *self.appearance_error.borrow_mut() = None;
                feedback.set_text("Saved. Your appearance will be remembered next time.");
            }
            Err(e) => {
                feedback.set_text(&format!("Preview applied, but could not save: {e}"));
                *self.appearance_error.borrow_mut() = Some(e);
            }
        }
    }
    #[allow(deprecated)]
    fn customize(self: &Rc<Self>) {
        let current = self.appearance.borrow().clone();
        let feedback = label(
            &self
                .appearance_error
                .borrow()
                .as_ref()
                .map(|e| format!("Using a preview; settings could not be loaded or saved: {e}"))
                .unwrap_or_else(|| "Changes apply immediately and are saved automatically.".into()),
            "muted",
        );
        let card = self.card("Theme");
        let choices = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let dark = gtk::ToggleButton::with_label("Dark");
        let light = gtk::ToggleButton::with_label("Light");
        light.set_group(Some(&dark));
        dark.set_active(current.theme == appearance::Theme::Dark);
        light.set_active(current.theme == appearance::Theme::Light);
        for (button, theme) in [
            (&dark, appearance::Theme::Dark),
            (&light, appearance::Theme::Light),
        ] {
            button.add_css_class("theme-choice");
            choices.append(button);
            let weak = Rc::downgrade(self);
            let feedback = feedback.clone();
            button.connect_toggled(move |button| {
                if !button.is_active() {
                    return;
                }
                if let Some(ui) = weak.upgrade() {
                    let mut value = ui.appearance.borrow().clone();
                    value.theme = theme;
                    ui.set_appearance(value, &feedback);
                }
            });
        }
        card.append(&choices);
        self.note(
            &card,
            "Choose the appearance for ThinkHub. Your desktop theme stays as it is.",
        );
        let card = self.card("Accent color");
        self.note(&card,"Follow your desktop's accent color, or choose your own. Buttons and highlights update together.");
        let source_row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        source_row.add_css_class("linked");
        source_row.set_halign(gtk::Align::Start);
        let system_accent = gtk::ToggleButton::with_label("System accent");
        let custom_accent = gtk::ToggleButton::with_label("Custom accent");
        custom_accent.set_group(Some(&system_accent));
        system_accent.set_active(current.accent_source == appearance::AccentSource::System);
        custom_accent.set_active(current.accent_source == appearance::AccentSource::Custom);
        source_row.append(&system_accent);
        source_row.append(&custom_accent);
        card.append(&source_row);
        let names: Vec<&str> = appearance::PRESETS
            .iter()
            .map(|(name, _)| *name)
            .chain(["Custom color"])
            .collect();
        let presets = gtk::DropDown::from_strings(&names);
        presets.set_selected(
            appearance::PRESETS
                .iter()
                .position(|(_, hex)| hex.eq_ignore_ascii_case(&current.accent))
                .unwrap_or(8) as u32,
        );
        card.append(&presets);
        let picker = gtk::ColorButton::with_rgba(&gtk::gdk::RGBA::parse(&current.accent).unwrap());
        picker.set_use_alpha(false);
        picker.set_title("Choose ThinkHub's accent color");
        let custom = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let custom_label = label("Custom color", "muted");
        custom_label.set_wrap(false);
        custom.append(&custom_label);
        custom.append(&picker);
        let color = label(&current.accent, "accent");
        custom.append(&color);
        card.append(&custom);
        let custom_enabled = current.accent_source == appearance::AccentSource::Custom;
        presets.set_sensitive(custom_enabled);
        custom.set_sensitive(custom_enabled);
        for (button, source) in [
            (&system_accent, appearance::AccentSource::System),
            (&custom_accent, appearance::AccentSource::Custom),
        ] {
            let weak = Rc::downgrade(self);
            let feedback_copy = feedback.clone();
            let (presets, custom) = (presets.clone(), custom.clone());
            button.connect_toggled(move |button| {
                if !button.is_active() {
                    return;
                }
                if let Some(ui) = weak.upgrade() {
                    let mut value = ui.appearance.borrow().clone();
                    value.accent_source = source;
                    let custom_on = source == appearance::AccentSource::Custom;
                    presets.set_sensitive(custom_on);
                    custom.set_sensitive(custom_on);
                    ui.set_appearance(value, &feedback_copy);
                }
            });
        }
        let weak = Rc::downgrade(self);
        let feedback_copy = feedback.clone();
        let picker_copy = picker.downgrade();
        let color_copy = color.clone();
        presets.connect_selected_notify(move |dropdown| {
            if let (Some(ui), Some((_, hex))) = (
                weak.upgrade(),
                appearance::PRESETS.get(dropdown.selected() as usize),
            ) {
                let mut value = ui.appearance.borrow().clone();
                value.accent = hex.to_string();
                if let Some(picker) = picker_copy.upgrade() {
                    picker.set_rgba(&gtk::gdk::RGBA::parse(*hex).unwrap());
                }
                color_copy.set_text(hex);
                ui.set_appearance(value, &feedback_copy);
            }
        });
        let weak = Rc::downgrade(self);
        let feedback_copy = feedback.clone();
        let presets_copy = presets.downgrade();
        picker.connect_color_set(move |picker| {
            if let Some(ui) = weak.upgrade() {
                let rgba = picker.rgba();
                let hex = format!(
                    "#{:02x}{:02x}{:02x}",
                    (rgba.red() * 255.).round() as u8,
                    (rgba.green() * 255.).round() as u8,
                    (rgba.blue() * 255.).round() as u8
                );
                let mut value = ui.appearance.borrow().clone();
                value.accent = hex.clone();
                if let Some(presets) = presets_copy.upgrade() {
                    presets.set_selected(8);
                }
                color.set_text(&hex);
                ui.set_appearance(value, &feedback_copy);
            }
        });
        let card = self.card("Preview");
        let preview = gtk::Button::with_label("Your accent color");
        preview.add_css_class("suggested-action");
        preview.set_halign(gtk::Align::Start);
        card.append(&preview);
        card.append(&label("Readable colors in light and dark themes", "accent"));
        self.note(&card,"Text tones adapt for contrast. Your chosen accent is preserved for buttons and highlights.");
        self.content.append(&feedback);
        let reset = gtk::Button::with_label("Restore default appearance");
        reset.set_halign(gtk::Align::Start);
        let weak = Rc::downgrade(self);
        reset.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.set_appearance(appearance::Appearance::default(), &feedback);
                ui.render();
            }
        });
        self.content.append(&reset);
    }
    fn preferences(self: &Rc<Self>, v: &Value) {
        let card = self.card("Features");
        self.note(&card, "What ThinkHub found on this ThinkPad.");
        let mut seen = std::collections::BTreeSet::new();
        for c in list(v, "/hardware/capabilities") {
            let id = field(c, "id");
            let key = id.split(':').next().unwrap_or("").to_owned();
            if !seen.insert(key) {
                continue;
            }
            let (name, help) = plain::feature(&id);
            let name = if name.is_empty() {
                id.clone()
            } else {
                name.to_owned()
            };
            self.row(
                &card,
                &name,
                if c["status"] == "detected" {
                    "Available"
                } else {
                    "Not available"
                },
            );
            if !help.is_empty() {
                self.note(&card, help);
            }
        }

        let card = self.card("Notices");
        self.note(
            &card,
            "Things ThinkHub could not read. Most of them are harmless.",
        );
        let notices = list(v, "/hardware/diagnostics");
        if notices.is_empty() {
            self.note(&card, "Everything ThinkHub checked could be read.");
        }
        for (i, d) in notices.iter().enumerate() {
            let t = text(d);
            match t.strip_prefix("Cannot read sensor ") {
                Some(sensor) => self.row(&card, "Sensor not readable", sensor),
                None => self.row(&card, &format!("Notice {}", i + 1), &t),
            }
        }

        let card = self.card("Your saved settings");
        self.note(
            &card,
            "Preferences you saved in ThinkHub. They are not applied to the laptop automatically.",
        );
        if let Some(error) = v["preferences_error"].as_str() {
            self.note(
                &card,
                &format!("Your saved settings could not be read: {error}"),
            );
        } else {
            let limit = v["preferences"]["battery_thresholds"]
                .as_object()
                .and_then(|m| m.iter().next())
                .map(|(id, t)| {
                    format!(
                        "{id}: start {}%, stop {}%",
                        t["start"].as_u64().unwrap_or(0),
                        t["end"].as_u64().unwrap_or(0)
                    )
                })
                .unwrap_or_else(|| "Not set".to_owned());
            self.row(&card, "Battery charge limit", &limit);
            let profile = match v["preferences"]["power_profile"].as_str() {
                Some(p) => plain::mode_name(p),
                None => "Not set".to_owned(),
            };
            self.row(&card, "Preferred performance mode", &profile);
        }

        let card = self.card("Share with support");
        self.note(&card, "Save a report to review before sending. It includes your model, software versions and sensor readings. Names of programs that hold power modes are removed.");
        let b = gtk::Button::with_label("Save report…");
        b.set_halign(gtk::Align::Start);
        let weak = Rc::downgrade(self);
        b.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.request_report();
            }
        });
        card.append(&b);
    }
}

/// "Start charging below X%, stop at Y%", the same sentence the Qt app shows.
fn limit_text(start: u8, end: u8) -> String {
    format!("Start charging below {start}%, stop at {end}%")
}

/// Writes a file that only the owner can read, for reports that describe the machine.
fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(bytes)
}

fn topology(v: &Value) -> Value {
    // Rebuild editors only when hardware identities or control ownership changes.
    json!({"batteries":list(v,"/hardware/batteries").iter().map(|b|json!([b["id"],b["present"],b["model"],b["charge_modes"]])).collect::<Vec<_>>(),"brightness":list(v,"/hardware/brightness").iter().map(|b|json!([b["id"],b["maximum"]])).collect::<Vec<_>>(),"trackpoints":list(v,"/devices/trackpoints").iter().map(|b|json!([b["controller"],b["name"]])).collect::<Vec<_>>(),"sensors":list(v,"/hardware/sensors").iter().map(|s|json!([s["id"],s["label"],s["unit"]])).collect::<Vec<_>>(),"controllers":v["controllers"],"displays":v["devices"]["displays"],"inputs":v["devices"]["inputs"],"profiles":v["power"]["state"]["profiles"]})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_or_malformed_plan_never_enables_apply() {
        for v in [
            json!({}),
            json!({"plan":{},"blockers":null}),
            json!({"plan":{},"blockers":["Owned by Vantage"]}),
            json!({"plan":null,"blockers":[]}),
        ] {
            assert!(!plan_allowed(&v));
        }
        assert!(plan_allowed(&json!({"plan":{"changes":[]},"blockers":[]})));
    }
    #[test]
    fn unknown_controller_state_blocks_battery_changes() {
        let request = json!({"kind":"battery_thresholds","battery":"BAT0","start":40,"end":80});
        assert!(!blockers(&json!({}), &request).is_empty());
        assert!(blockers(
            &json!({}),
            &json!({"kind":"brightness","device":"panel","value":10})
        )
        .is_empty());
    }
    #[test]
    fn firmware_results_use_actual_cached_schema_and_distinguish_failure() {
        let output=result_summary("Firmware information",&json!({"devices":[],"cached_updates":[{"component":"BIOS","installed_version":"1","available_versions":["2"]}],"errors":[]}).to_string());
        assert!(output.contains("cached updates: 1"));
        assert!(output.contains("BIOS: 1 →"));
        let missing = result_summary(
            "Firmware information",
            &json!({"cached_updates":null,"errors":["service unavailable"]}).to_string(),
        );
        assert!(missing.contains("cached updates: Unavailable"));
        assert!(missing.contains("service unavailable"));
    }
    #[test]
    fn polling_does_not_reset_drafts_but_new_hardware_does() {
        let mut v = json!({"hardware":{"batteries":[{"id":"BAT0","present":true,"model":"battery","percent":50}]}});
        let before = topology(&v);
        v["hardware"]["batteries"][0]["percent"] = json!(51);
        assert_eq!(topology(&v), before);
        v["hardware"]["batteries"][0]["id"] = json!("BAT1");
        assert_ne!(topology(&v), before);
    }
}
